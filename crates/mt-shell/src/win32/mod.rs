//! Windows Win32 shell backend (`HWND`, DXGI flip-model swap chain, IMM32, clipboard,
//! and adaptive message loop).

use std::cell::RefCell;

pub mod clipboard;
pub mod keys;
pub mod notify;
pub mod panes;
pub mod settings_window;
pub mod swapchain;
pub mod window;
pub mod workspace;

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};

use mt_gpu::{Cadence, GpuContext};
use windows::Win32::Foundation::{HMODULE, HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DwmExtendFrameIntoClientArea,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, ValidateRect,
};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetSystemMetrics, HICON, IDC_IBEAM, IDI_APPLICATION, IMAGE_ICON,
    LR_DEFAULTCOLOR, LoadCursorW, LoadIconW, LoadImageW, MB_ICONERROR, MB_OK, MSG,
    MWMO_INPUTAVAILABLE, MessageBoxW, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW,
    PostMessageW, QS_ALLINPUT, RegisterClassExW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    SW_SHOW, SW_SHOWMAXIMIZED, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage, WM_QUIT,
    WNDCLASSEXW,
};
use windows_core::{BOOL, HSTRING, PCWSTR};

static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static WAKE_PENDING: AtomicBool = AtomicBool::new(false);
static PENDING_CALLBACKS: OnceLock<Mutex<VecDeque<Box<dyn FnOnce() + Send + 'static>>>> =
    OnceLock::new();

struct AppRuntime {
    hinstance: HMODULE,
    class_name: HSTRING,
    ctx: Rc<GpuContext>,
    windows: Vec<HWND>,
}

thread_local! {
    static APP_RUNTIME: RefCell<Option<AppRuntime>> = const { RefCell::new(None) };
}

fn configure_window_frame(hwnd: HWND) {
    let dark: BOOL = true.into();
    let corner_round: u32 = 2; // DWMWCP_ROUND
    let margins = MARGINS {
        cxLeftWidth: 0,
        cxRightWidth: 0,
        cyTopHeight: 1,
        cyBottomHeight: 0,
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&corner_round as *const u32).cast(),
            size_of::<u32>() as u32,
        );
        let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
        let _ = SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

fn runtime_credentials() -> Result<(HMODULE, HSTRING, Rc<GpuContext>), String> {
    APP_RUNTIME.with(|slot| {
        let borrow = slot.borrow();
        let rt = borrow
            .as_ref()
            .ok_or_else(|| "Windows runtime not initialized".to_owned())?;
        Ok((rt.hinstance, rt.class_name.clone(), Rc::clone(&rt.ctx)))
    })
}

fn finish_spawned_window(hwnd: HWND, maximized: bool) -> HWND {
    APP_RUNTIME.with(|slot| {
        if let Some(rt) = slot.borrow_mut().as_mut() {
            rt.windows.push(hwnd);
        }
    });
    if MAIN_HWND.load(Ordering::Acquire) == 0 {
        MAIN_HWND.store(hwnd.0 as isize, Ordering::Release);
    }
    drain_main_callbacks();

    configure_window_frame(hwnd);
    let _ = window::tick_hwnd(hwnd, true);
    unsafe {
        let _ = ValidateRect(Some(hwnd), None);
        let _ = ShowWindow(hwnd, if maximized { SW_SHOWMAXIMIZED } else { SW_SHOW });
        let _ = SetForegroundWindow(hwnd);
    }
    hwnd
}

fn spawn_window_result(
    initial_tab: Option<panes::WinTab>,
    pos: Option<(i32, i32)>,
    shell: Option<&str>,
) -> Result<HWND, String> {
    let (hinstance, class_name, ctx) = runtime_credentials()?;
    let (hwnd, maximized) = window::create_main_window(
        hinstance,
        PCWSTR(class_name.as_ptr()),
        ctx,
        initial_tab,
        pos,
        shell,
    )?;
    Ok(finish_spawned_window(hwnd, maximized))
}

fn spawn_restored_window(saved: workspace::SavedWindow) -> Result<HWND, String> {
    let (hinstance, class_name, ctx) = runtime_credentials()?;
    let (hwnd, maximized) = window::create_restored_window(
        hinstance,
        PCWSTR(class_name.as_ptr()),
        ctx,
        saved,
    )?;
    Ok(finish_spawned_window(hwnd, maximized))
}

pub(crate) fn spawn_window(
    initial_tab: Option<panes::WinTab>,
    pos: Option<(i32, i32)>,
    shell: Option<&str>,
) -> Option<HWND> {
    match spawn_window_result(initial_tab, pos, shell) {
        Ok(hwnd) => Some(hwnd),
        Err(err) => {
            eprintln!("metalterm: spawn_window failed: {err}");
            None
        }
    }
}

pub(crate) fn window_count() -> usize {
    APP_RUNTIME.with(|slot| {
        slot.borrow()
            .as_ref()
            .map_or(0, |rt| rt.windows.len())
    })
}

fn all_windows_snapshot() -> Vec<HWND> {
    APP_RUNTIME.with(|slot| {
        slot.borrow()
            .as_ref()
            .map_or_else(Vec::new, |rt| rt.windows.clone())
    })
}

pub(crate) fn find_tab_drop_target(source_hwnd: HWND, screen_pt: POINT) -> Option<HWND> {
    all_windows_snapshot()
        .into_iter()
        .rev()
        .find(|&hwnd| hwnd != source_hwnd && window::is_point_in_tab_bar(hwnd, screen_pt))
}

pub(crate) fn dock_tab_into_window_at(
    source_hwnd: HWND,
    screen_pt: POINT,
    tab: panes::WinTab,
) -> Result<(), panes::WinTab> {
    let Some(target) = find_tab_drop_target(source_hwnd, screen_pt) else {
        return Err(tab);
    };
    window::accept_dropped_tab(target, screen_pt, tab)?;
    unsafe {
        let _ = SetForegroundWindow(target);
    }
    Ok(())
}

pub(crate) fn save_all_windows_workspace() {
    if !workspace::restore_enabled() {
        workspace::clear_saved_workspace();
        return;
    }
    let windows: Vec<workspace::SavedWindow> = all_windows_snapshot()
        .into_iter()
        .filter_map(window::snapshot_window)
        .collect();
    if !windows.is_empty() {
        workspace::save_workspace(&workspace::SavedWorkspace { windows });
    }
}

pub(crate) fn unregister_window(hwnd: HWND) -> usize {
    let (remaining, next_main) = APP_RUNTIME.with(|slot| {
        let mut borrow = slot.borrow_mut();
        if let Some(rt) = borrow.as_mut() {
            rt.windows.retain(|&w| w != hwnd);
            let next = rt.windows.first().map_or(0, |w| w.0 as isize);
            (rt.windows.len(), next)
        } else {
            (0, 0)
        }
    });
    MAIN_HWND.store(next_main, Ordering::Release);
    remaining
}

pub(crate) fn broadcast_settings_changed() {
    let windows: Vec<HWND> = APP_RUNTIME.with(|slot| {
        slot.borrow()
            .as_ref()
            .map_or_else(Vec::new, |rt| rt.windows.clone())
    });
    for hwnd in windows {
        let _ = unsafe { PostMessageW(Some(hwnd), window::WM_APP_SETTINGS_CHANGED, WPARAM(0), LPARAM(0)) };
    }
}

pub(crate) fn wake_main_loop() {
    if WAKE_PENDING
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        let raw = MAIN_HWND.load(Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut std::ffi::c_void);
            let _ = unsafe { PostMessageW(Some(hwnd), window::WM_APP_WAKE, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub(crate) fn clear_wake_pending() {
    WAKE_PENDING.store(false, Ordering::Release);
}

fn callback_queue() -> &'static Mutex<VecDeque<Box<dyn FnOnce() + Send + 'static>>> {
    PENDING_CALLBACKS.get_or_init(|| Mutex::new(VecDeque::new()))
}

fn dispatch_to_main(callback: Box<dyn FnOnce() + Send + 'static>) {
    callback_queue()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push_back(callback);
    let raw = MAIN_HWND.load(Ordering::Acquire);
    if raw != 0 {
        let hwnd = HWND(raw as *mut std::ffi::c_void);
        let _ = unsafe { PostMessageW(Some(hwnd), window::WM_APP_DISPATCH, WPARAM(0), LPARAM(0)) };
    }
}

pub(crate) fn drain_main_callbacks() {
    loop {
        let next = callback_queue()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .pop_front();
        let Some(cb) = next else { break };
        cb();
    }
}

/// Monotonic timestamp in seconds via `QueryPerformanceCounter`.
#[must_use]
pub fn current_time() -> f64 {
    static FREQ: OnceLock<f64> = OnceLock::new();
    let freq = *FREQ.get_or_init(|| {
        let mut f = 0i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut f);
        }
        (f.max(1)) as f64
    });
    let mut now = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
    }
    now as f64 / freq
}

fn display_frame_interval() -> f64 {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut mode) }.as_bool()
        && (30..=240).contains(&mode.dmDisplayFrequency)
    {
        return 1.0 / f64::from(mode.dmDisplayFrequency);
    }
    1.0 / 60.0
}

pub(super) fn load_app_icon(hinstance: HMODULE, small: bool) -> HICON {
    let (cx, cy) = unsafe {
        if small {
            (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON))
        } else {
            (GetSystemMetrics(SM_CXICON), GetSystemMetrics(SM_CYICON))
        }
    };
    let handle = unsafe {
        LoadImageW(
            Some(hinstance.into()),
            PCWSTR(1 as *const u16),
            IMAGE_ICON,
            cx,
            cy,
            LR_DEFAULTCOLOR,
        )
    };
    match handle {
        Ok(h) if !h.is_invalid() => HICON(h.0),
        _ => unsafe { LoadIconW(None, IDI_APPLICATION) }.unwrap_or_default(),
    }
}

fn show_fatal(title: &str, message: &str) {
    let log_path = std::env::temp_dir().join("metalterm-error.log");
    let _ = std::fs::write(&log_path, format!("{title}\n{message}\n"));
    eprintln!("{title}\n{message}");
    let wide_title = HSTRING::from(title);
    let wide_msg = HSTRING::from(message);
    unsafe {
        MessageBoxW(None, &wide_msg, &wide_title, MB_OK | MB_ICONERROR);
    }
}

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let payload = info
            .payload()
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
            .unwrap_or("unknown panic payload");
        let loc = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "<unknown location>".to_owned());
        let msg = format!("Metalterm panicked at {loc}:\n{payload}");
        let log_path = std::env::temp_dir().join("metalterm-panic.log");
        let _ = std::fs::write(&log_path, format!("{msg}\n"));
        show_fatal(
            "Metalterm — Panic",
            &format!("{msg}\n\nLog: {}", log_path.display()),
        );
    }));
}

pub fn run() {
    install_panic_hook();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        timeBeginPeriod(1);
    }
    mt_gpu::set_main_thread_dispatcher(dispatch_to_main);
    mt_core::session::set_output_wake_hook(wake_main_loop);

    let ctx = match GpuContext::new(mt_gpu::DRAWABLE_FORMAT) {
        Ok(ctx) => ctx,
        Err(err) => {
            let report = mt_gpu::device_report();
            show_fatal(
                "Metalterm — Graphics Startup Error",
                &format!("Failed during {}:\n{err}\n\n{report}", err.stage()),
            );
            unsafe { CoUninitialize() };
            return;
        }
    };

    let Ok(hinstance) = (unsafe { GetModuleHandleW(None) }) else {
        show_fatal("Metalterm — Startup Error", "GetModuleHandleW failed.");
        unsafe { CoUninitialize() };
        return;
    };

    let class_name = HSTRING::from("MetaltermWindowClass");
    let cursor = unsafe { LoadCursorW(None, IDC_IBEAM) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: Default::default(),
        lpfnWndProc: Some(window::wnd_proc),
        hInstance: hinstance.into(),
        hIcon: load_app_icon(hinstance, false),
        hIconSm: load_app_icon(hinstance, true),
        hCursor: cursor,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        show_fatal("Metalterm — Startup Error", "RegisterClassExW failed.");
        unsafe { CoUninitialize() };
        return;
    }

    APP_RUNTIME.with(|slot| {
        *slot.borrow_mut() = Some(AppRuntime {
            hinstance,
            class_name,
            ctx,
            windows: Vec::new(),
        });
    });

    let restored_ok = if workspace::restore_enabled()
        && let Some(saved) = workspace::load_workspace()
    {
        let mut count = 0usize;
        for win in saved.windows {
            if spawn_restored_window(win).is_ok() {
                count += 1;
            }
        }
        count > 0
    } else {
        false
    };

    if !restored_ok
        && let Err(err) = spawn_window_result(None, None, None)
    {
        APP_RUNTIME.with(|slot| *slot.borrow_mut() = None);
        show_fatal("Metalterm — Window Creation Error", &err);
        unsafe { CoUninitialize() };
        return;
    }

    let frame_interval = display_frame_interval();
    let mut next_present_at = 0.0f64;
    let mut msg = MSG::default();
    'main_loop: loop {
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            if msg.message == WM_QUIT {
                break 'main_loop;
            }
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }

        drain_main_callbacks();
        clear_wake_pending();
        let now = current_time();
        let timeout = if now >= next_present_at {
            let hwnds: Vec<HWND> = APP_RUNTIME.with(|slot| {
                slot.borrow()
                    .as_ref()
                    .map_or_else(Vec::new, |rt| rt.windows.clone())
            });
            let mut any_presented = false;
            let mut any_active = false;
            for w in hwnds {
                let (cadence, presented) = window::tick_hwnd(w, !any_presented);
                any_presented |= presented;
                any_active |= cadence == Cadence::Active;
            }
            let settings_presented = settings_window::tick_if_dirty(!any_presented);
            if any_presented || settings_presented {
                next_present_at = now + frame_interval;
                let after = current_time();
                ((next_present_at - after) * 1000.0).ceil().clamp(1.0, 16.0) as u32
            } else if any_active {
                4
            } else {
                33
            }
        } else {
            ((next_present_at - now) * 1000.0).ceil().clamp(1.0, 16.0) as u32
        };
        unsafe {
            MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    APP_RUNTIME.with(|slot| *slot.borrow_mut() = None);
    MAIN_HWND.store(0, Ordering::Release);
    unsafe {
        timeEndPeriod(1);
        CoUninitialize();
    }
}
