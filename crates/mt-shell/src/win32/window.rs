//! Win32 window procedure, input/IME routing, mouse/selection, and frame rendering.

use std::rc::Rc;

use mt_core::{Button, MouseEvent, MouseModifiers, settings::BellMode};
use mt_gpu::{
    Cadence, GpuContext, OverlayKind, Present, Renderer, SecondaryClickAction, ShellAction,
    TabActivity, WinCaptionButton, WinConfirmResult, WinPopupItem, WinRenameResult,
    WinSwitcherResult, WinTabHit, WinTabItem,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect, MonitorFromWindow,
    ScreenToClient, ValidateRect,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_RESULTSTR,
    IME_COMPOSITION_STRING, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{
    ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, ABM_GETSTATE, ABS_AUTOHIDE,
    APPBARDATA, DragAcceptFiles, DragFinish, DragQueryFileW, HDROP, ITaskbarList3, SHAppBarMessage,
    ShellExecuteW, TBPF_ERROR, TBPF_INDETERMINATE, TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED,
    TaskbarList,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, EnableMenuItem, FLASHW_TIMERNOFG,
    FLASHW_TRAY, FLASHWINFO, FlashWindowEx, GWL_EXSTYLE, GWLP_USERDATA, GetClientRect, GetSystemMenu,
    GetWindowLongPtrW, GetWindowLongW, GetWindowPlacement, HTCAPTION, HTCLIENT, HTCLOSE,
    HTMAXBUTTON, HTMINBUTTON, HTTOP, HTTOPLEFT, HTTOPRIGHT, IDC_ARROW, IDC_HAND, IDC_IBEAM,
    IsZoomed, KillTimer, LWA_ALPHA, LoadCursorW, MF_BYCOMMAND, MF_ENABLED, MF_GRAYED,
    NCCALCSIZE_PARAMS, PostMessageW, PostQuitMessage, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE,
    SC_RESTORE, SC_SIZE, SM_CXPADDEDBORDER, SM_CYSIZEFRAME, SW_MAXIMIZE, SW_MINIMIZE, SW_RESTORE,
    SW_SHOW, SW_SHOWMAXIMIZED, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor, SetLayeredWindowAttributes,
    SetTimer, SetWindowLongPtrW, SetWindowLongW, SetWindowPos, SetWindowTextW, ShowWindow,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WHEEL_DELTA, WINDOWPLACEMENT, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES,
    WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCACTIVATE, WM_NCCALCSIZE,
    WM_NCCREATE, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_NCMOUSEMOVE, WM_NCRBUTTONUP,
    WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SIZE, WM_SYSCOMMAND,
    WM_SYSKEYDOWN, WM_TIMER, WS_EX_LAYERED,
};
use windows_core::{HSTRING, PCWSTR};

use super::keys::{
    self, AppShortcut, current_modifiers, encode_win_key, is_text_deletion_vk, overlay_key_from_vk,
    overlay_mods,
};
use super::{clipboard, current_time, drain_main_callbacks, swapchain::SwapChainSurface};

pub const WM_APP_DISPATCH: u32 = WM_APP + 1;
pub const WM_APP_WAKE: u32 = WM_APP + 2;
pub const WM_APP_SETTINGS_CHANGED: u32 = WM_APP + 3;
const SIZEMOVE_TIMER_ID: usize = 1;
const PLUS_HOLD_TIMER_ID: usize = 2;
const PLUS_LONG_PRESS_MS: u32 = 320;
const WM_NCMOUSELEAVE_MSG: u32 = 0x02A2;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const AUTOHIDE_TASKBAR_SIZE: i32 = 2;

const AUTOSCROLL_MIN_LINES: f64 = 3.0;
const AUTOSCROLL_MAX_LINES: f64 = 90.0;
const AUTOSCROLL_FULL_TILT_POINTS: f64 = 120.0;

const CMD_COPY: u32 = 1;
const CMD_PASTE: u32 = 2;
const CMD_NEW_TAB: u32 = 3;
const CMD_CLEAR: u32 = 4;
const CMD_FIND: u32 = 5;
const CMD_PALETTE: u32 = 6;
const CMD_SETTINGS: u32 = 7;
const CMD_TOGGLE_DOCK: u32 = 8;
const CMD_TAB_DUPLICATE: u32 = 20;
const CMD_TAB_CLOSE: u32 = 21;
const CMD_TAB_CLOSE_OTHERS: u32 = 22;
const CMD_TAB_CLOSE_RIGHT: u32 = 23;
const CMD_TAB_RENAME: u32 = 24;
const CMD_SHELL_BASE: u32 = 100;

fn autoscroll_lines_per_second(overshoot: f64) -> f64 {
    if overshoot == 0.0 {
        return 0.0;
    }
    let ramp = (overshoot.abs() / AUTOSCROLL_FULL_TILT_POINTS).min(1.0);
    let rate = AUTOSCROLL_MIN_LINES + (AUTOSCROLL_MAX_LINES - AUTOSCROLL_MIN_LINES) * ramp * ramp;
    if overshoot < 0.0 { rate } else { -rate }
}

fn quote_shell_path(path: &str) -> String {
    if !path.is_empty()
        && !path
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'))
    {
        return path.to_owned();
    }
    let mut out = String::with_capacity(path.len() + 2);
    out.push('"');
    for ch in path.chars() {
        if ch == '"' {
            out.push_str("\\\"");
        } else {
            out.push(ch);
        }
    }
    out.push('"');
    out
}

#[derive(Clone, Copy, Debug)]
struct WinTabDragState {
    tab_idx: usize,
    start_x: f64,
    grab_offset_x: f64,
    dragging: bool,
}

#[derive(Clone, Copy, Debug)]
enum PendingWinClose {
    Tab(usize),
    OtherTabs(usize),
    TabsToRight(usize),
    Window,
}

#[derive(Clone, Copy, Debug)]
struct WindowPlacementState {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    maximized: bool,
}

fn window_state_path() -> Option<std::path::PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .map(|u| std::path::PathBuf::from(u).join("AppData").join("Local"))
        })?;
    Some(base.join("metalterm").join("window.state"))
}

fn save_window_placement(hwnd: HWND) {
    let Some(path) = window_state_path() else {
        return;
    };
    let mut wp = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    if unsafe { GetWindowPlacement(hwnd, &mut wp) }.is_err() {
        return;
    }
    let r = wp.rcNormalPosition;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if w < 320 || h < 200 {
        return;
    }
    let maximized = wp.showCmd == SW_SHOWMAXIMIZED.0 as u32;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = format!(
        "x={}\ny={}\nw={w}\nh={h}\nmaximized={maximized}\n",
        r.left, r.top
    );
    let _ = std::fs::write(path, body);
}

fn load_window_placement() -> Option<WindowPlacementState> {
    let path = window_state_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let mut x = None;
    let mut y = None;
    let mut w = None;
    let mut h = None;
    let mut maximized = false;
    for line in raw.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim();
        match k.trim() {
            "x" => x = v.parse::<i32>().ok(),
            "y" => y = v.parse::<i32>().ok(),
            "w" => w = v.parse::<i32>().ok(),
            "h" => h = v.parse::<i32>().ok(),
            "maximized" => maximized = v == "true",
            _ => {}
        }
    }
    let (mut x, mut y, mut w, mut h) = (x?, y?, w?, h?);
    if w < 320 || h < 200 {
        return None;
    }
    let rc = RECT {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    };
    let mon = unsafe { MonitorFromRect(&rc, MONITOR_DEFAULTTONEAREST) };
    if !mon.is_invalid() {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(mon, &mut info) }.as_bool() {
            let work = info.rcWork;
            let work_w = (work.right - work.left).max(320);
            let work_h = (work.bottom - work.top).max(200);
            w = w.min(work_w);
            h = h.min(work_h);
            x = x.clamp(work.left, work.right - w);
            y = y.clamp(work.top, work.bottom - h);
        }
    }
    Some(WindowPlacementState {
        x,
        y,
        w,
        h,
        maximized,
    })
}

struct TaskbarProgress {
    inner: Option<ITaskbarList3>,
    last_state: Option<TabActivity>,
}

impl TaskbarProgress {
    fn new() -> Self {
        let inner = unsafe {
            CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                .ok()
                .and_then(|tb| tb.HrInit().ok().map(|()| tb))
        };
        Self {
            inner,
            last_state: None,
        }
    }

    fn update(&mut self, hwnd: HWND, activity: TabActivity) {
        if self.last_state == Some(activity) {
            return;
        }
        self.last_state = Some(activity);
        let Some(tb) = &self.inner else {
            return;
        };
        unsafe {
            match activity {
                TabActivity::Progress(rep) => match rep.state {
                    mt_core::ProgressState::Indeterminate => {
                        let _ = tb.SetProgressState(hwnd, TBPF_INDETERMINATE);
                    }
                    mt_core::ProgressState::Set => {
                        let _ = tb.SetProgressState(hwnd, TBPF_NORMAL);
                        let _ = tb.SetProgressValue(
                            hwnd,
                            u64::from(rep.progress.unwrap_or(0).min(100)),
                            100,
                        );
                    }
                    mt_core::ProgressState::Error => {
                        let _ = tb.SetProgressState(hwnd, TBPF_ERROR);
                        let _ = tb.SetProgressValue(
                            hwnd,
                            u64::from(rep.progress.unwrap_or(100).min(100)),
                            100,
                        );
                    }
                    mt_core::ProgressState::Pause => {
                        let _ = tb.SetProgressState(hwnd, TBPF_PAUSED);
                        let _ = tb.SetProgressValue(
                            hwnd,
                            u64::from(rep.progress.unwrap_or(50).min(100)),
                            100,
                        );
                    }
                },
                _ => {
                    let _ = tb.SetProgressState(hwnd, TBPF_NOPROGRESS);
                }
            }
        }
    }
}

fn flash_taskbar_if_inactive(hwnd: HWND, window_active: bool) {
    if window_active {
        return;
    }
    let info = FLASHWINFO {
        cbSize: size_of::<FLASHWINFO>() as u32,
        hwnd,
        dwFlags: FLASHW_TRAY | FLASHW_TIMERNOFG,
        uCount: 3,
        dwTimeout: 0,
    };
    unsafe {
        let _ = FlashWindowEx(&info);
    }
}

fn apply_window_appearance(hwnd: HWND, opacity: f64, transparent_bars: bool) {
    let backdrop: u32 = if opacity < 0.96 {
        3 // DWMSBT_TRANSIENTWINDOW (Acrylic)
    } else if transparent_bars {
        2 // DWMSBT_MAINWINDOW (Mica)
    } else {
        1 // DWMSBT_NONE
    };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(38),
            (&raw const backdrop).cast(),
            size_of::<u32>() as u32,
        );
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
        let layered_flag = WS_EX_LAYERED.0 as i32;
        if opacity < 0.995 {
            if (ex & layered_flag) == 0 {
                SetWindowLongW(hwnd, GWL_EXSTYLE, ex | layered_flag);
            }
            let alpha = (opacity.clamp(0.35, 1.0) * 255.0).round() as u8;
            let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);
        } else if (ex & layered_flag) != 0 {
            SetWindowLongW(hwnd, GWL_EXSTYLE, ex & !layered_flag);
        }
    }
}

pub struct WindowState {
    hwnd: HWND,
    ctx: Rc<GpuContext>,
    surface: SwapChainSurface,
    tabs: Vec<Renderer>,
    active: usize,
    scale: f64,
    width: u32,
    height: u32,
    last_title: String,
    last_frame: f64,
    suppress_next_char: bool,
    pending_surrogate: Option<u16>,
    selecting: bool,
    autoscroll_pos: Option<[f64; 2]>,
    click_count: u8,
    last_click_time: f64,
    last_click_pos: (i32, i32),
    last_tab_click_time: f64,
    last_tab_click_pos: (i32, i32),
    last_tab_click_idx: Option<usize>,
    hovered_link: bool,
    hovered_settings_button: bool,
    hovered_tab: Option<WinTabHit>,
    hovered_caption: Option<WinCaptionButton>,
    pressed_caption: Option<WinCaptionButton>,
    hovered_popup_item: bool,
    hovered_confirm_btn: bool,
    hovered_switcher_row: bool,
    hovered_rename_btn: bool,
    tracking_mouse: bool,
    tracking_nc_mouse: bool,
    window_active: bool,
    taskbar: TaskbarProgress,
    tab_labels: Vec<String>,
    tab_ids: Vec<u64>,
    tab_shells: Vec<Option<String>>,
    tab_custom_titles: Vec<Option<String>>,
    next_tab_id: u64,
    plus_press_start: Option<f64>,
    plus_menu_opened: bool,
    tab_drag: Option<WinTabDragState>,
    middle_close_tab: Option<usize>,
    popup_tab_index: Option<usize>,
    pending_close: Option<PendingWinClose>,
    popup_shells: Vec<String>,
    wheel_accum: i32,
    in_size_move: bool,
}

fn shell_display_label(shell: Option<&str>) -> String {
    let target = shell
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            mt_gpu::settings_store::shared()
                .borrow()
                .get(mt_core::Field::ShellCommand)
                .as_text()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| mt_core::pty::default_shell().to_string_lossy().into_owned())
        });
    if let Some(prof) = mt_core::available_windows_shells()
        .into_iter()
        .find(|p| p.command.eq_ignore_ascii_case(&target))
    {
        return prof.label;
    }
    let first_tok = target.split_whitespace().next().unwrap_or(&target);
    let leaf = first_tok.rsplit(['/', '\\']).next().unwrap_or(first_tok);
    let stem = leaf
        .strip_suffix(".exe")
        .or_else(|| leaf.strip_suffix(".EXE"))
        .unwrap_or(leaf);
    if stem.eq_ignore_ascii_case("pwsh") {
        "PowerShell 7".to_owned()
    } else if stem.eq_ignore_ascii_case("powershell") {
        "Windows PowerShell".to_owned()
    } else if stem.eq_ignore_ascii_case("cmd") {
        "Command Prompt".to_owned()
    } else if stem.eq_ignore_ascii_case("wsl") {
        if let Some((_, distro)) = target.split_once("-d ") {
            let d = distro.trim().trim_matches('"');
            if !d.is_empty() {
                return format!("WSL: {d}");
            }
        }
        "WSL".to_owned()
    } else if stem.is_empty() {
        "Terminal".to_owned()
    } else {
        stem.to_owned()
    }
}

impl WindowState {
    fn new(hwnd: HWND, ctx: Rc<GpuContext>) -> Result<Self, String> {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let width = (rect.right - rect.left).max(1) as u32;
        let height = (rect.bottom - rect.top).max(1) as u32;
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };

        let surface = SwapChainSurface::new(&ctx.gpu, hwnd, width, height)?;
        let mut renderer =
            Renderer::new(Rc::clone(&ctx), scale).map_err(|e| format!("renderer init: {e}"))?;
        let now = current_time();
        renderer.resize(f64::from(width), f64::from(height), scale);
        renderer.start_clock(now);
        renderer.start_session();
        renderer.pacer.wake_once(now);

        let mut state = Self {
            hwnd,
            ctx,
            surface,
            tabs: vec![renderer],
            active: 0,
            scale,
            width,
            height,
            last_title: String::new(),
            last_frame: now,
            suppress_next_char: false,
            pending_surrogate: None,
            selecting: false,
            autoscroll_pos: None,
            click_count: 0,
            last_click_time: 0.0,
            last_click_pos: (0, 0),
            last_tab_click_time: 0.0,
            last_tab_click_pos: (0, 0),
            last_tab_click_idx: None,
            hovered_link: false,
            hovered_settings_button: false,
            hovered_tab: None,
            hovered_caption: None,
            pressed_caption: None,
            hovered_popup_item: false,
            hovered_confirm_btn: false,
            hovered_switcher_row: false,
            hovered_rename_btn: false,
            tracking_mouse: false,
            tracking_nc_mouse: false,
            window_active: true,
            taskbar: TaskbarProgress::new(),
            tab_labels: vec![shell_display_label(None)],
            tab_ids: vec![1],
            tab_shells: vec![None],
            tab_custom_titles: vec![None],
            next_tab_id: 2,
            plus_press_start: None,
            plus_menu_opened: false,
            tab_drag: None,
            middle_close_tab: None,
            popup_tab_index: None,
            pending_close: None,
            popup_shells: Vec::new(),
            wheel_accum: 0,
            in_size_move: false,
        };
        apply_window_appearance(
            state.hwnd,
            state.active().window_opacity(),
            state.active().transparent_bars(),
        );
        state.sync_title();
        state.sync_tabs_chrome(now);
        Ok(state)
    }

    #[inline]
    fn active(&self) -> &Renderer {
        &self.tabs[self.active]
    }

    #[inline]
    fn active_mut(&mut self) -> &mut Renderer {
        &mut self.tabs[self.active]
    }

    pub fn cadence(&self, now: f64) -> Cadence {
        self.active().pacer.cadence(now)
    }

    pub fn tick(&mut self) -> bool {
        let now = current_time();
        let dt = (now - self.last_frame).clamp(0.0, 0.1);
        self.last_frame = now;

        if self.selecting
            && let Some([px, py]) = self.autoscroll_pos
        {
            let overshoot = self.active().grid_overshoot(py);
            if overshoot != 0.0 {
                let rate = autoscroll_lines_per_second(overshoot);
                self.active_mut().autoscroll_selection(rate * dt, px, now);
            }
        }

        self.active_mut().poll_session(now);
        for (idx, tab) in self.tabs.iter_mut().enumerate() {
            if idx != self.active {
                tab.poll_session(now);
            }
        }
        if let Some(link) = self.active_mut().take_link_cursor_update() {
            self.hovered_link = link;
        }

        // Close any exited tabs whose policy closes on exit.
        let mut idx = 0;
        while idx < self.tabs.len() {
            if self.tabs[idx].child_exited() && self.tabs[idx].close_on_exit() {
                let closed_title = self.tab_title_at(idx);
                let was_active = idx == self.active;
                self.tabs[idx].close_session();
                if self.tabs.len() == 1 {
                    save_window_placement(self.hwnd);
                    let _ = unsafe { DestroyWindow(self.hwnd) };
                    return false;
                }
                self.tabs.remove(idx);
                if idx < self.tab_labels.len() {
                    self.tab_labels.remove(idx);
                }
                if idx < self.tab_ids.len() {
                    self.tab_ids.remove(idx);
                }
                if idx < self.tab_shells.len() {
                    self.tab_shells.remove(idx);
                }
                if idx < self.tab_custom_titles.len() {
                    self.tab_custom_titles.remove(idx);
                }
                if self.active >= self.tabs.len() {
                    self.active = self.tabs.len() - 1;
                } else if idx < self.active {
                    self.active -= 1;
                }
                self.cancel_tab_drag(now, false);
                self.middle_close_tab = None;
                self.active_mut()
                    .animate_win_tab_close(idx, closed_title, was_active, now);
            } else {
                idx += 1;
            }
        }

        if let Some(osc52) = self.active_mut().take_clipboard_request() {
            clipboard::write_text(self.hwnd, &osc52);
        }
        let window_active = self.window_active;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if let Some(bell) = tab.take_bell() {
                match bell {
                    BellMode::Audible if i == self.active => {
                        let _ = unsafe { MessageBeep(windows::Win32::UI::WindowsAndMessaging::MB_OK) };
                    }
                    BellMode::Attention => flash_taskbar_if_inactive(self.hwnd, window_active),
                    _ => {}
                }
            }
            if tab.take_notification().is_some() {
                flash_taskbar_if_inactive(self.hwnd, window_active);
            }
        }
        if self.active_mut().took_setting_change() {
            for i in 0..self.tabs.len() {
                if i != self.active {
                    self.tabs[i].adopt_all_settings();
                }
            }
            apply_window_appearance(
                self.hwnd,
                self.active().window_opacity(),
                self.active().transparent_bars(),
            );
        }
        self.sync_title();
        self.sync_tabs_chrome(now);
        let activity = self.active().tab_activity().activity;
        self.taskbar.update(self.hwnd, activity);

        if self.width == 0 || self.height == 0 {
            return false;
        }
        let Some(cpu_start) = self.active_mut().prepare_frame(now, dt) else {
            return false;
        };
        if let Some(drawable) = self.surface.drawable(true) {
            self.active_mut()
                .encode_frame(now, cpu_start, &drawable, Present::OnCommandBuffer);
            return true;
        }
        false
    }

    fn sync_title(&mut self) {
        let r = self.active();
        let base = r.title().or_else(|| r.tab_title()).unwrap_or("Metalterm");
        let full = if self.tabs.len() > 1 {
            format!("[{}/{}] {base} — Metalterm", self.active + 1, self.tabs.len())
        } else if base == "Metalterm" {
            "Metalterm".to_owned()
        } else {
            format!("{base} — Metalterm")
        };
        if full != self.last_title {
            self.last_title = full.clone();
            let wide = HSTRING::from(full.as_str());
            let _ = unsafe { SetWindowTextW(self.hwnd, &wide) };
        }
    }

    fn tab_title_at(&self, i: usize) -> String {
        if let Some(custom) = self
            .tab_custom_titles
            .get(i)
            .and_then(|t| t.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return custom.to_owned();
        }
        let fallback = self
            .tab_labels
            .get(i)
            .map(String::as_str)
            .unwrap_or("Terminal");
        self.tabs
            .get(i)
            .and_then(|tab| tab.title().or_else(|| tab.tab_title()))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
            .to_owned()
    }

    fn sync_tabs_chrome(&mut self, now: f64) {
        let always_show = mt_gpu::settings_store::shared()
            .borrow()
            .get(mt_core::Field::WindowAlwaysShowTabs)
            .as_bool()
            .unwrap_or(true);
        let visible = self.tabs.len() >= 2 || always_show;
        let items: Vec<WinTabItem> = self
            .tabs
            .iter()
            .enumerate()
            .map(|(i, tab)| WinTabItem {
                id: self.tab_ids.get(i).copied().unwrap_or(i as u64 + 1),
                title: self.tab_title_at(i),
                active: i == self.active,
                activity: tab.tab_activity().activity,
            })
            .collect();
        self.active_mut().set_win_tabs(items, visible, now);
    }

    fn switch_to_tab(&mut self, target: usize, now: f64) {
        if target >= self.tabs.len() || target == self.active {
            return;
        }
        let maximized = unsafe { IsZoomed(self.hwnd) }.as_bool();
        self.hovered_popup_item = false;
        self.active_mut().close_win_popup(now);
        let from_rect = self.active().win_tab_rect(self.active);
        self.active = target;
        self.hovered_tab = None;
        self.hovered_caption = None;
        self.pressed_caption = None;
        let window_active = self.window_active;
        self.active_mut().set_win_tab_hover(None, now);
        self.active_mut().set_win_caption_hover(None, now);
        self.active_mut().set_win_caption_pressed(None, now);
        self.active_mut().set_win_window_active(window_active, now);
        self.active_mut().set_win_maximized(maximized, now);
        self.sync_title();
        self.sync_tabs_chrome(now);
        self.active_mut().animate_win_tab_switch(from_rect, now);
    }

    fn cancel_plus_press(&mut self, now: f64) {
        if self.plus_press_start.take().is_some() {
            let _ = unsafe { KillTimer(Some(self.hwnd), PLUS_HOLD_TIMER_ID) };
            let _ = unsafe { ReleaseCapture() };
            self.active_mut().set_win_plus_press(None, now);
        }
    }

    fn cancel_tab_drag(&mut self, now: f64, release_capture: bool) {
        if self.tab_drag.take().is_some() {
            if release_capture {
                let _ = unsafe { ReleaseCapture() };
            }
            for tab in &mut self.tabs {
                tab.set_win_tab_drag(None, now);
            }
        }
    }

    fn move_tab(&mut self, from: usize, to: usize, now: f64) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let tab = self.tabs.remove(from);
        let label = self.tab_labels.remove(from);
        let id = self.tab_ids.remove(from);
        let shell = self.tab_shells.remove(from);
        let custom = self.tab_custom_titles.remove(from);
        self.tabs.insert(to, tab);
        self.tab_labels.insert(to, label);
        self.tab_ids.insert(to, id);
        self.tab_shells.insert(to, shell);
        self.tab_custom_titles.insert(to, custom);
        self.active = to;
        self.sync_title();
        self.sync_tabs_chrome(now);
    }

    fn new_tab(&mut self, now: f64) {
        self.new_tab_with_shell(None, now);
    }

    fn new_tab_with_shell(&mut self, shell: Option<&str>, now: f64) {
        self.new_tab_with_shell_at(shell, self.tabs.len(), now);
    }

    fn new_tab_with_shell_at(&mut self, shell: Option<&str>, insert_idx: usize, now: f64) {
        let Ok(mut renderer) = Renderer::new(Rc::clone(&self.ctx), self.scale) else {
            return;
        };
        self.cancel_tab_drag(now, true);
        let from_rect = self.active().win_tab_rect(self.active);
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        renderer.resize(f64::from(self.width), f64::from(self.height), self.scale);
        renderer.set_win_maximized(unsafe { IsZoomed(self.hwnd) }.as_bool(), now);
        renderer.set_win_window_active(self.window_active, now);
        renderer.start_clock(now);
        renderer.start_session_with_shell(shell);
        renderer.pacer.wake_once(now);
        let pos = insert_idx.min(self.tabs.len());
        self.tabs.insert(pos, renderer);
        self.tab_labels.insert(pos, shell_display_label(shell));
        self.tab_ids.insert(pos, id);
        self.tab_shells.insert(pos, shell.map(str::to_owned));
        self.tab_custom_titles.insert(pos, None);
        self.active = pos;
        self.sync_title();
        self.sync_tabs_chrome(now);
        self.active_mut().animate_win_tab_open(id, now);
        self.active_mut().animate_win_tab_switch(from_rect, now);
    }

    fn toggle_input_dock(&mut self, now: f64) {
        let next = !self.active().local_dock_enabled();
        let changed = mt_gpu::settings_store::shared()
            .borrow_mut()
            .set(mt_core::Field::InputDock, &mt_core::Value::Bool(next));
        for tab in &mut self.tabs {
            tab.set_local_dock_enabled(next, now);
        }
        if changed {
            super::settings_window::mark_dirty_if_open();
        }
    }

    fn force_close_window(&mut self) {
        save_window_placement(self.hwnd);
        for tab in &mut self.tabs {
            tab.close_session();
        }
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }

    fn close_confirm_prompt(&self, action: PendingWinClose) -> Option<(String, String, String)> {
        use mt_core::CloseRisk;
        use mt_core::settings::ConfirmCloseMode;

        let indices: Vec<usize> = match action {
            PendingWinClose::Tab(idx) => {
                if idx >= self.tabs.len() {
                    return None;
                }
                vec![idx]
            }
            PendingWinClose::OtherTabs(keep) => (0..self.tabs.len()).filter(|&i| i != keep).collect(),
            PendingWinClose::TabsToRight(keep) => (keep + 1..self.tabs.len()).collect(),
            PendingWinClose::Window => (0..self.tabs.len()).collect(),
        };
        if indices.is_empty() {
            return None;
        }

        let is_single_tab_window =
            matches!(action, PendingWinClose::Tab(_)) && self.tabs.len() == 1;
        let (title, button, verb) = match action {
            PendingWinClose::Tab(_) if !is_single_tab_window => {
                ("Close Tab?", "Close Tab", "Closing the tab")
            }
            PendingWinClose::OtherTabs(_) => (
                "Close Other Tabs?",
                "Close Other Tabs",
                "Closing the other tabs",
            ),
            PendingWinClose::TabsToRight(_) => (
                "Close Tabs to the Right?",
                "Close Tabs to the Right",
                "Closing those tabs",
            ),
            PendingWinClose::Tab(_) | PendingWinClose::Window => {
                ("Close Window?", "Close Window", "Closing the window")
            }
        };

        let mut any_always = false;
        let mut first_risk: Option<CloseRisk> = None;
        for &i in &indices {
            let tab = &self.tabs[i];
            match tab.confirm_close_mode() {
                ConfirmCloseMode::Never => continue,
                ConfirmCloseMode::Always => {
                    any_always = true;
                }
                ConfirmCloseMode::Running => {
                    let risk = tab.close_risk();
                    if risk != CloseRisk::Safe && first_risk.is_none() {
                        first_risk = Some(risk);
                    }
                }
            }
        }

        if let Some(risk) = first_risk {
            let detail = match risk {
                CloseRisk::Running(Some(name)) => {
                    format!("{name} is still running. {verb} will terminate it.")
                }
                CloseRisk::Running(None) => {
                    format!("A process is still running. {verb} will terminate it.")
                }
                CloseRisk::UnknownAlive => format!(
                    "Metalterm could not verify that the terminal is idle. {verb} may terminate a running process."
                ),
                CloseRisk::Safe => unreachable!(),
            };
            return Some((title.to_owned(), detail, button.to_owned()));
        }

        let any_running_policy = indices
            .iter()
            .any(|&i| self.tabs[i].confirm_close_mode() == ConfirmCloseMode::Running);
        if indices.len() > 1 && any_running_policy {
            let detail = format!(
                "This action will close {} open tabs and terminate their terminal sessions.",
                indices.len()
            );
            return Some((title.to_owned(), detail, button.to_owned()));
        }

        if any_always {
            let detail = if indices.len() == 1 {
                format!("{verb} will terminate its terminal session.")
            } else {
                format!("{verb} will terminate all terminal sessions in them.")
            };
            return Some((title.to_owned(), detail, button.to_owned()));
        }

        None
    }

    fn request_close(&mut self, action: PendingWinClose, now: f64) {
        if let Some((title, detail, btn)) = self.close_confirm_prompt(action) {
            self.cancel_tab_drag(now, true);
            self.cancel_plus_press(now);
            self.middle_close_tab = None;
            self.hovered_popup_item = false;
            self.hovered_confirm_btn = false;
            self.pending_close = Some(action);
            self.active_mut().open_win_confirm(title, detail, btn, now);
        } else {
            self.perform_close_action(action, now);
        }
    }

    fn perform_close_action(&mut self, action: PendingWinClose, now: f64) {
        match action {
            PendingWinClose::Tab(idx) => self.close_tab_at(idx, now),
            PendingWinClose::OtherTabs(keep) => self.close_other_tabs(keep, now),
            PendingWinClose::TabsToRight(keep) => self.close_tabs_to_right(keep, now),
            PendingWinClose::Window => self.force_close_window(),
        }
    }

    fn execute_pending_close(&mut self, now: f64) {
        self.hovered_confirm_btn = false;
        if let Some(action) = self.pending_close.take() {
            self.perform_close_action(action, now);
        }
    }

    fn close_tab_at(&mut self, idx: usize, now: f64) {
        if idx >= self.tabs.len() {
            return;
        }
        self.cancel_tab_drag(now, true);
        self.middle_close_tab = None;
        self.hovered_popup_item = false;
        self.active_mut().close_win_popup(now);
        let closed_title = self.tab_title_at(idx);
        let was_active = idx == self.active;
        if self.tabs.len() == 1 {
            self.force_close_window();
            return;
        }
        self.tabs[idx].close_session();
        self.tabs.remove(idx);
        if idx < self.tab_labels.len() {
            self.tab_labels.remove(idx);
        }
        if idx < self.tab_ids.len() {
            self.tab_ids.remove(idx);
        }
        if idx < self.tab_shells.len() {
            self.tab_shells.remove(idx);
        }
        if idx < self.tab_custom_titles.len() {
            self.tab_custom_titles.remove(idx);
        }
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        } else if idx < self.active {
            self.active -= 1;
        }
        self.hovered_tab = None;
        self.active_mut().set_win_tab_hover(None, now);
        self.active_mut().pacer.wake_once(now);
        self.sync_title();
        self.sync_tabs_chrome(now);
        self.active_mut()
            .animate_win_tab_close(idx, closed_title, was_active, now);
    }

    fn close_other_tabs(&mut self, keep_idx: usize, now: f64) {
        if keep_idx >= self.tabs.len() || self.tabs.len() <= 1 {
            return;
        }
        self.cancel_tab_drag(now, true);
        self.middle_close_tab = None;
        self.hovered_popup_item = false;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            tab.close_win_popup(now);
            if i != keep_idx {
                tab.close_session();
            }
        }
        let kept_tab = self.tabs.swap_remove(keep_idx);
        let kept_label = self.tab_labels.swap_remove(keep_idx);
        let kept_id = self.tab_ids.swap_remove(keep_idx);
        let kept_shell = self.tab_shells.swap_remove(keep_idx);
        let kept_custom = self.tab_custom_titles.swap_remove(keep_idx);
        self.tabs.clear();
        self.tabs.push(kept_tab);
        self.tab_labels.clear();
        self.tab_labels.push(kept_label);
        self.tab_ids.clear();
        self.tab_ids.push(kept_id);
        self.tab_shells.clear();
        self.tab_shells.push(kept_shell);
        self.tab_custom_titles.clear();
        self.tab_custom_titles.push(kept_custom);
        self.active = 0;
        self.hovered_tab = None;
        self.active_mut().set_win_tab_hover(None, now);
        self.active_mut().pacer.wake_once(now);
        self.sync_title();
        self.sync_tabs_chrome(now);
    }

    fn close_tabs_to_right(&mut self, keep_idx: usize, now: f64) {
        if keep_idx + 1 >= self.tabs.len() {
            return;
        }
        self.cancel_tab_drag(now, true);
        self.middle_close_tab = None;
        self.hovered_popup_item = false;
        self.active_mut().close_win_popup(now);
        for tab in &mut self.tabs[keep_idx + 1..] {
            tab.close_session();
        }
        let target_len = keep_idx + 1;
        self.tabs.truncate(target_len);
        self.tab_labels.truncate(target_len);
        self.tab_ids.truncate(target_len);
        self.tab_shells.truncate(target_len);
        self.tab_custom_titles.truncate(target_len);
        if self.active >= self.tabs.len() {
            self.active = self.tabs.len() - 1;
        }
        self.hovered_tab = None;
        self.active_mut().set_win_tab_hover(None, now);
        self.active_mut().pacer.wake_once(now);
        self.sync_title();
        self.sync_tabs_chrome(now);
    }

    fn close_active_tab(&mut self, now: f64) {
        self.request_close(PendingWinClose::Tab(self.active), now);
    }

    fn open_tab_switcher(&mut self, now: f64) {
        self.cancel_tab_drag(now, true);
        self.cancel_plus_press(now);
        self.hovered_popup_item = false;
        self.active_mut().close_win_popup(now);
        self.hovered_switcher_row = false;
        let active = self.active;
        self.active_mut().open_win_switcher(active, now);
    }

    fn open_tab_rename(&mut self, idx: usize, now: f64) {
        if idx >= self.tabs.len() {
            return;
        }
        self.cancel_tab_drag(now, true);
        self.cancel_plus_press(now);
        self.hovered_popup_item = false;
        self.active_mut().close_win_popup(now);
        self.hovered_rename_btn = false;
        let current = self
            .tab_custom_titles
            .get(idx)
            .and_then(|t| t.clone())
            .unwrap_or_else(|| self.tab_title_at(idx));
        self.active_mut().open_win_rename(idx, current, now);
    }

    fn commit_tab_rename(&mut self, tab_idx: usize, title: String, now: f64) {
        self.hovered_rename_btn = false;
        if tab_idx < self.tab_custom_titles.len() {
            let trimmed = title.trim();
            self.tab_custom_titles[tab_idx] = (!trimmed.is_empty()).then(|| trimmed.to_owned());
        }
        self.sync_title();
        self.sync_tabs_chrome(now);
    }

    fn clear_chrome_hover(&mut self, now: f64) {
        if self.hovered_caption.is_some() {
            self.hovered_caption = None;
            self.active_mut().set_win_caption_hover(None, now);
        }
        if self.hovered_settings_button {
            self.hovered_settings_button = false;
            self.active_mut().set_settings_button_hovered(false, now);
        }
        if self.hovered_tab.is_some() {
            self.hovered_tab = None;
            self.active_mut().set_win_tab_hover(None, now);
        }
    }

    fn handle_popup_command(&mut self, id: u32, now: f64) {
        let popup_tab = self.popup_tab_index.take();
        match id {
            CMD_COPY => self.copy_selection(now),
            CMD_PASTE => self.paste_clipboard(now),
            CMD_NEW_TAB => self.new_tab(now),
            CMD_TOGGLE_DOCK => self.toggle_input_dock(now),
            CMD_CLEAR => self.active_mut().clear_screen(now),
            CMD_FIND => self.active_mut().toggle_overlay(OverlayKind::Find, now),
            CMD_PALETTE => self.active_mut().toggle_overlay(OverlayKind::Palette, now),
            CMD_SETTINGS => self.open_settings_window(),
            CMD_TAB_DUPLICATE => {
                let idx = popup_tab.unwrap_or(self.active).min(self.tabs.len().saturating_sub(1));
                let shell = self.tab_shells.get(idx).cloned().flatten();
                self.new_tab_with_shell_at(shell.as_deref(), (idx + 1).min(self.tabs.len()), now);
            }
            CMD_TAB_RENAME => {
                let idx = popup_tab.unwrap_or(self.active);
                self.open_tab_rename(idx, now);
            }
            CMD_TAB_CLOSE => {
                let idx = popup_tab.unwrap_or(self.active);
                self.request_close(PendingWinClose::Tab(idx), now);
            }
            CMD_TAB_CLOSE_OTHERS => {
                let idx = popup_tab.unwrap_or(self.active);
                self.request_close(PendingWinClose::OtherTabs(idx), now);
            }
            CMD_TAB_CLOSE_RIGHT => {
                let idx = popup_tab.unwrap_or(self.active);
                self.request_close(PendingWinClose::TabsToRight(idx), now);
            }
            id if id >= CMD_SHELL_BASE => {
                if let Some(cmd) = self.popup_shells.get((id - CMD_SHELL_BASE) as usize).cloned() {
                    self.new_tab_with_shell(Some(&cmd), now);
                }
            }
            _ => {}
        }
    }

    fn show_shell_picker_menu(&mut self, now: f64) {
        self.cancel_plus_press(now);
        self.popup_tab_index = None;
        let shells = mt_core::available_windows_shells();
        let default_label = shell_display_label(None);
        self.popup_shells = shells.iter().map(|p| p.command.clone()).collect();
        let items: Vec<WinPopupItem> = shells
            .iter()
            .enumerate()
            .map(|(idx, prof)| WinPopupItem {
                id: CMD_SHELL_BASE + idx as u32,
                label: prof.label.to_owned(),
                shortcut: (prof.label == default_label).then(|| "Default".to_owned()),
                enabled: true,
                separator_before: false,
                accent_dot: true,
            })
            .collect();
        let anchor = if let Some([x, y, _, h]) = self.active().win_plus_button_rect() {
            [x, y + h + 6.0 * self.scale]
        } else {
            [12.0 * self.scale, 36.0 * self.scale]
        };
        self.hovered_popup_item = false;
        self.active_mut().open_win_popup(
            anchor,
            Some("NEW TERMINAL".to_owned()),
            items,
            now,
        );
    }

    fn show_tab_context_menu(&mut self, idx: usize, click_pt: [f64; 2], now: f64) {
        if idx >= self.tabs.len() {
            return;
        }
        self.popup_tab_index = Some(idx);
        let items = vec![
            WinPopupItem {
                id: CMD_TAB_DUPLICATE,
                label: "Duplicate Tab".to_owned(),
                shortcut: None,
                enabled: true,
                separator_before: false,
                accent_dot: false,
            },
            WinPopupItem {
                id: CMD_TAB_RENAME,
                label: "Rename Tab".to_owned(),
                shortcut: None,
                enabled: true,
                separator_before: false,
                accent_dot: false,
            },
            WinPopupItem {
                id: CMD_TAB_CLOSE,
                label: "Close Tab".to_owned(),
                shortcut: Some("Ctrl+Shift+W".to_owned()),
                enabled: true,
                separator_before: true,
                accent_dot: false,
            },
            WinPopupItem {
                id: CMD_TAB_CLOSE_OTHERS,
                label: "Close Other Tabs".to_owned(),
                shortcut: None,
                enabled: self.tabs.len() > 1,
                separator_before: false,
                accent_dot: false,
            },
            WinPopupItem {
                id: CMD_TAB_CLOSE_RIGHT,
                label: "Close Tabs to the Right".to_owned(),
                shortcut: None,
                enabled: idx + 1 < self.tabs.len(),
                separator_before: false,
                accent_dot: false,
            },
        ];
        let anchor = if let Some([x, y, _, h]) = self.active().win_tab_rect(idx) {
            [x, y + h + 4.0 * self.scale]
        } else {
            click_pt
        };
        self.hovered_popup_item = false;
        self.active_mut()
            .open_win_popup(anchor, Some("TAB".to_owned()), items, now);
    }

    fn copy_selection(&mut self, now: f64) {
        if let Some(text) = self.active().selected_text() {
            clipboard::write_text(self.hwnd, &text);
            self.active_mut().clear_selection(now);
        }
    }

    fn paste_clipboard(&mut self, now: f64) {
        let Some(text) = clipboard::read_text(self.hwnd) else {
            return;
        };
        if self.active().overlay_has_focus() {
            self.active_mut().overlay_paste(&text, now);
            return;
        }
        if self.active().local_dock_active() && !text.contains(['\r', '\n']) {
            self.active_mut().local_dock_insert(&text, now);
            return;
        }
        let bracketed = self.active().bracketed_paste();
        let bytes = clipboard::encode_paste(&text, bracketed);
        self.active_mut().send_input(&bytes, now, false);
    }

    fn open_settings_window(&self) {
        super::settings_window::open_or_focus(self.hwnd, Rc::clone(&self.ctx));
    }

    fn handle_shell_action(&mut self, action: ShellAction, now: f64) {
        match action {
            ShellAction::NewTab | ShellAction::SplitPane => self.new_tab(now),
            ShellAction::NextTab => {
                if self.tabs.len() > 1 {
                    let target = (self.active + 1) % self.tabs.len();
                    self.switch_to_tab(target, now);
                }
            }
            ShellAction::PreviousTab => {
                if self.tabs.len() > 1 {
                    let target = (self.active + self.tabs.len() - 1) % self.tabs.len();
                    self.switch_to_tab(target, now);
                }
            }
            ShellAction::ShowFind => self.active_mut().toggle_overlay(OverlayKind::Find, now),
            ShellAction::Copy => self.copy_selection(now),
            ShellAction::Paste => self.paste_clipboard(now),
            ShellAction::OpenSettings => self.open_settings_window(),
            ShellAction::ShowAllTabs => self.open_tab_switcher(now),
        }
    }

    fn handle_shortcut(&mut self, shortcut: AppShortcut, now: f64) {
        match shortcut {
            AppShortcut::Copy => self.copy_selection(now),
            AppShortcut::Paste => self.paste_clipboard(now),
            AppShortcut::Palette => self.active_mut().toggle_overlay(OverlayKind::Palette, now),
            AppShortcut::Find => self.active_mut().toggle_overlay(OverlayKind::Find, now),
            AppShortcut::Settings => self.open_settings_window(),
            AppShortcut::ZoomIn => self.active_mut().grow_font_size(),
            AppShortcut::ZoomOut => self.active_mut().shrink_font_size(),
            AppShortcut::ZoomReset => self.active_mut().reset_font_size(),
            AppShortcut::NewTab => self.new_tab(now),
            AppShortcut::CloseTab => self.close_active_tab(now),
            AppShortcut::NextTab => self.handle_shell_action(ShellAction::NextTab, now),
            AppShortcut::PrevTab => self.handle_shell_action(ShellAction::PreviousTab, now),
            AppShortcut::ShowAllTabs => self.open_tab_switcher(now),
            AppShortcut::SelectTab(idx) => {
                let target = if idx >= 8 {
                    self.tabs.len().saturating_sub(1)
                } else {
                    idx
                };
                self.switch_to_tab(target, now);
            }
            AppShortcut::ClearScreen => self.active_mut().clear_screen(now),
            AppShortcut::ToggleInputDock => self.toggle_input_dock(now),
        }
    }

    fn show_context_menu(&mut self, anchor: [f64; 2], now: f64) {
        let has_selection = self.active().selected_text().is_some();
        let shells = mt_core::available_windows_shells();
        self.popup_shells = shells.iter().map(|p| p.command.clone()).collect();

        let item = |id: u32,
                    label: String,
                    shortcut: Option<&str>,
                    enabled: bool,
                    separator_before: bool,
                    accent_dot: bool| WinPopupItem {
            id,
            label,
            shortcut: shortcut.map(str::to_owned),
            enabled,
            separator_before,
            accent_dot,
        };

        let mut items = Vec::with_capacity(9 + shells.len());
        items.push(item(
            CMD_COPY,
            "Copy".to_owned(),
            Some("Ctrl+Shift+C"),
            has_selection,
            false,
            false,
        ));
        items.push(item(
            CMD_PASTE,
            "Paste".to_owned(),
            Some("Ctrl+Shift+V"),
            true,
            false,
            false,
        ));
        items.push(item(
            CMD_NEW_TAB,
            "New Tab".to_owned(),
            Some("Ctrl+Shift+T"),
            true,
            true,
            false,
        ));
        for (idx, prof) in shells.iter().enumerate() {
            items.push(item(
                CMD_SHELL_BASE + idx as u32,
                format!("New {}", prof.label),
                None,
                true,
                false,
                true,
            ));
        }
        let dock_label = if self.active().local_dock_enabled() {
            "Switch to Normal Prompt"
        } else {
            "Switch to Input Field"
        };
        items.push(item(
            CMD_TOGGLE_DOCK,
            dock_label.to_owned(),
            Some("Ctrl+Shift+I"),
            true,
            true,
            false,
        ));
        items.push(item(
            CMD_CLEAR,
            "Clear Screen".to_owned(),
            Some("Ctrl+Shift+K"),
            true,
            false,
            false,
        ));
        items.push(item(
            CMD_FIND,
            "Find...".to_owned(),
            Some("Ctrl+Shift+F"),
            true,
            false,
            false,
        ));
        items.push(item(
            CMD_PALETTE,
            "Command Palette...".to_owned(),
            Some("Ctrl+Shift+P"),
            true,
            false,
            false,
        ));
        items.push(item(
            CMD_SETTINGS,
            "Settings".to_owned(),
            Some("Ctrl+,"),
            true,
            true,
            false,
        ));

        self.hovered_popup_item = false;
        self.active_mut().open_win_popup(anchor, None, items, now);
    }

    fn resize_all(&mut self, width: u32, height: u32) {
        self.width = width;
        self.height = height;
        if width == 0 || height == 0 {
            return;
        }
        let _ = self.surface.resize(&self.ctx.gpu, width, height);
        for tab in &mut self.tabs {
            tab.resize(f64::from(width), f64::from(height), self.scale);
        }
    }

    fn update_ime_window(&self) {
        let [x, y, _w, h] = self.active().input_method_rect();
        let px_x = x.round() as i32;
        let px_y = y.round() as i32;
        let line_h = h.ceil() as i32;
        unsafe {
            let himc = ImmGetContext(self.hwnd);
            if !himc.is_invalid() {
                let comp = COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: POINT {
                        x: px_x,
                        y: px_y,
                    },
                    rcArea: RECT::default(),
                };
                let _ = ImmSetCompositionWindow(himc, &comp);
                let cand = CANDIDATEFORM {
                    dwIndex: 0,
                    dwStyle: CFS_CANDIDATEPOS,
                    ptCurrentPos: POINT {
                        x: px_x,
                        y: px_y + line_h,
                    },
                    rcArea: RECT::default(),
                };
                let _ = ImmSetCandidateWindow(himc, &cand);
                let _ = ImmReleaseContext(self.hwnd, himc);
            }
        }
    }

    fn read_ime_string(
        himc: windows::Win32::UI::Input::Ime::HIMC,
        kind: IME_COMPOSITION_STRING,
    ) -> Option<String> {
        let byte_len = unsafe { ImmGetCompositionStringW(himc, kind, None, 0) };
        if byte_len < 0 {
            return None;
        }
        if byte_len == 0 {
            return Some(String::new());
        }
        let units = (byte_len as usize) / size_of::<u16>();
        let mut buf = vec![0u16; units];
        let written = unsafe {
            ImmGetCompositionStringW(himc, kind, Some(buf.as_mut_ptr().cast()), byte_len as u32)
        };
        if written < 0 {
            return None;
        }
        let actual_units = (written as usize) / size_of::<u16>();
        Some(String::from_utf16_lossy(&buf[..actual_units.min(buf.len())]))
    }

    fn win_mouse_mods(wparam: WPARAM) -> MouseModifiers {
        let flags = wparam.0 as u32;
        MouseModifiers {
            shift: (flags & 0x0004) != 0,   // MK_SHIFT
            control: (flags & 0x0008) != 0, // MK_CONTROL
            alt: unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(VK_MENU.0)) < 0 },
        }
    }

    fn point_from_lparam(lparam: LPARAM) -> (i32, i32) {
        let raw = lparam.0 as isize;
        let x = (raw as i16) as i32;
        let y = ((raw >> 16) as i16) as i32;
        (x, y)
    }

    fn handle_mouse_button(
        &mut self,
        button: Button,
        pressed: bool,
        wparam: WPARAM,
        lparam: LPARAM,
    ) {
        let now = current_time();
        let (x, y) = Self::point_from_lparam(lparam);

        if self.active().win_confirm_open() {
            if pressed && button == Button::Left {
                match self
                    .active_mut()
                    .win_confirm_click([f64::from(x), f64::from(y)], now)
                {
                    Some(WinConfirmResult::Confirm) => self.execute_pending_close(now),
                    Some(WinConfirmResult::Cancel) => {
                        self.pending_close = None;
                        self.hovered_confirm_btn = false;
                    }
                    None => {}
                }
            }
            return;
        }

        if self.active().win_rename_open() {
            if pressed && button == Button::Left {
                match self
                    .active_mut()
                    .win_rename_click([f64::from(x), f64::from(y)], now)
                {
                    Some(WinRenameResult::Commit { tab_idx, title }) => {
                        self.commit_tab_rename(tab_idx, title, now);
                    }
                    Some(WinRenameResult::Cancel) => {
                        self.hovered_rename_btn = false;
                    }
                    None => {}
                }
            }
            return;
        }

        if self.active().win_switcher_open() {
            if pressed && button == Button::Left {
                match self
                    .active_mut()
                    .win_switcher_click([f64::from(x), f64::from(y)], now)
                {
                    Some(WinSwitcherResult::Select(idx)) => {
                        self.hovered_switcher_row = false;
                        self.switch_to_tab(idx, now);
                    }
                    Some(WinSwitcherResult::Cancel) => {
                        self.hovered_switcher_row = false;
                    }
                    None => {}
                }
            }
            return;
        }

        if !pressed && button == Button::Left && self.plus_menu_opened {
            self.plus_menu_opened = false;
            if self.active().win_popup_open()
                && let Some(id) = self.active().win_popup_hit_item([f64::from(x), f64::from(y)])
            {
                self.hovered_popup_item = false;
                self.active_mut().close_win_popup(now);
                self.handle_popup_command(id, now);
            }
            return;
        }

        if self.active().win_popup_open() {
            if pressed && button == Button::Left {
                match self
                    .active_mut()
                    .win_popup_click([f64::from(x), f64::from(y)], now)
                {
                    Some(Some(id)) => {
                        self.hovered_popup_item = false;
                        self.handle_popup_command(id, now);
                    }
                    Some(None) => {}
                    None => self.hovered_popup_item = false,
                }
                return;
            }
            if pressed && button == Button::Right {
                self.hovered_popup_item = false;
                self.active_mut().close_win_popup(now);
            } else {
                return;
            }
        }

        if self.active().overlay_has_focus() {
            if pressed && button == Button::Left {
                if let Some(action) = self
                    .active_mut()
                    .overlay_click([f64::from(x), f64::from(y)], now)
                {
                    self.handle_shell_action(action, now);
                }
            }
            return;
        }

        let mods = Self::win_mouse_mods(wparam);
        let cell = self.active().grid_cell_at(f64::from(x), f64::from(y));
        let px = Some((x.max(0) as u32, y.max(0) as u32));

        if !mods.shift
            && self.active().mouse_tracking_active()
            && let Some(cell) = cell
        {
            let kind = if pressed {
                MouseEvent::Press
            } else {
                MouseEvent::Release
            };
            if self
                .active_mut()
                .report_mouse(kind, button, cell, px, mods, now)
            {
                return;
            }
        }

        if button == Button::Left {
            if pressed {
                if let Some(cap) = self.active().win_caption_hit_test([f64::from(x), f64::from(y)]) {
                    match cap {
                        WinCaptionButton::Minimize => {
                            let _ = unsafe { ShowWindow(self.hwnd, SW_MINIMIZE) };
                        }
                        WinCaptionButton::Maximize => {
                            let cmd = if unsafe { IsZoomed(self.hwnd) }.as_bool() {
                                SW_RESTORE
                            } else {
                                SW_MAXIMIZE
                            };
                            let _ = unsafe { ShowWindow(self.hwnd, cmd) };
                        }
                        WinCaptionButton::Close => {
                            let _ = unsafe { PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
                        }
                    }
                    return;
                }
                if self.active().settings_button_hit_test([f64::from(x), f64::from(y)]) {
                    self.open_settings_window();
                    return;
                }
                if let Some(hit) = self.active().win_tab_hit_test([f64::from(x), f64::from(y)]) {
                    match hit {
                        WinTabHit::Tab(idx) => {
                            let dbl_secs = f64::from(unsafe { GetDoubleClickTime() }) / 1000.0;
                            let is_double = self.last_tab_click_idx == Some(idx)
                                && (now - self.last_tab_click_time) <= dbl_secs
                                && (x - self.last_tab_click_pos.0).abs() <= 4
                                && (y - self.last_tab_click_pos.1).abs() <= 4;
                            if is_double {
                                self.last_tab_click_idx = None;
                                self.switch_to_tab(idx, now);
                                self.open_tab_rename(idx, now);
                                return;
                            }
                            self.last_tab_click_time = now;
                            self.last_tab_click_pos = (x, y);
                            self.last_tab_click_idx = Some(idx);
                            self.switch_to_tab(idx, now);
                            if self.tabs.len() > 1
                                && let Some(rect) = self.active().win_tab_rect(idx)
                            {
                                self.tab_drag = Some(WinTabDragState {
                                    tab_idx: idx,
                                    start_x: f64::from(x),
                                    grab_offset_x: f64::from(x) - rect[0],
                                    dragging: false,
                                });
                                unsafe { SetCapture(self.hwnd) };
                            }
                        }
                        WinTabHit::Close(idx) => self.request_close(PendingWinClose::Tab(idx), now),
                        WinTabHit::NewTab => {
                            self.plus_press_start = Some(now);
                            self.plus_menu_opened = false;
                            unsafe { SetCapture(self.hwnd) };
                            unsafe { SetTimer(Some(self.hwnd), PLUS_HOLD_TIMER_ID, PLUS_LONG_PRESS_MS, None) };
                            self.active_mut().set_win_plus_press(Some(now), now);
                        }
                    }
                    return;
                }
                let ctrl_down = unsafe {
                    windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(VK_CONTROL.0))
                        < 0
                };
                if ctrl_down
                    && let Some(cell) = cell
                    && let Some(url) = self.active_mut().link_target(cell)
                {
                    let wide_url = HSTRING::from(url.as_str());
                    let open = HSTRING::from("open");
                    unsafe {
                        ShellExecuteW(
                            Some(self.hwnd),
                            &open,
                            &wide_url,
                            PCWSTR::null(),
                            PCWSTR::null(),
                            SW_SHOW,
                        );
                    }
                    return;
                }

                let dbl_sec = f64::from(unsafe { GetDoubleClickTime() }) / 1000.0;
                let near = (x - self.last_click_pos.0).abs() <= 4
                    && (y - self.last_click_pos.1).abs() <= 4;
                if near && (now - self.last_click_time) <= dbl_sec {
                    self.click_count = (self.click_count % 3) + 1;
                } else {
                    self.click_count = 1;
                }
                self.last_click_time = now;
                self.last_click_pos = (x, y);

                if let Some(cell) = cell {
                    unsafe { SetCapture(self.hwnd) };
                    self.selecting = true;
                    self.autoscroll_pos = Some([f64::from(x), f64::from(y)]);
                    match self.click_count {
                        2 => {
                            let _ = self.active_mut().select_word(cell, now);
                        }
                        3 => {
                            let _ = self.active_mut().select_line(cell, now);
                        }
                        _ => self.active_mut().begin_selection(cell, now),
                    }
                } else {
                    self.active_mut().clear_selection(now);
                }
            } else if self.tab_drag.is_some() {
                self.cancel_tab_drag(now, true);
                return;
            } else if self.plus_press_start.is_some() {
                let on_plus = self.active().win_tab_hit_test([f64::from(x), f64::from(y)])
                    == Some(WinTabHit::NewTab);
                let already_opened = self.plus_menu_opened;
                self.cancel_plus_press(now);
                self.plus_menu_opened = false;
                if !already_opened && on_plus {
                    self.new_tab(now);
                }
                return;
            } else if self.selecting {
                self.selecting = false;
                self.autoscroll_pos = None;
                let _ = unsafe { ReleaseCapture() };
                if let Some(cell) = cell {
                    self.active_mut().update_selection(cell, now);
                }
            }
        } else if button == Button::Middle {
            if pressed {
                if let Some(WinTabHit::Tab(idx) | WinTabHit::Close(idx)) =
                    self.active().win_tab_hit_test([f64::from(x), f64::from(y)])
                {
                    self.middle_close_tab = Some(idx);
                    unsafe { SetCapture(self.hwnd) };
                    return;
                }
            } else if let Some(idx) = self.middle_close_tab.take() {
                let _ = unsafe { ReleaseCapture() };
                if matches!(
                    self.active().win_tab_hit_test([f64::from(x), f64::from(y)]),
                    Some(WinTabHit::Tab(h) | WinTabHit::Close(h)) if h == idx
                ) {
                    self.request_close(PendingWinClose::Tab(idx), now);
                }
                return;
            }
        } else if button == Button::Right && pressed {
            match self.active().win_tab_hit_test([f64::from(x), f64::from(y)]) {
                Some(WinTabHit::NewTab) => {
                    self.show_shell_picker_menu(now);
                    return;
                }
                Some(WinTabHit::Tab(idx) | WinTabHit::Close(idx)) => {
                    self.show_tab_context_menu(idx, [f64::from(x), f64::from(y)], now);
                    return;
                }
                None => {}
            }
            self.popup_tab_index = None;
            match self.active().secondary_click_action() {
                SecondaryClickAction::OpenNativeMenu => {
                    self.show_context_menu([f64::from(x), f64::from(y)], now);
                }
                SecondaryClickAction::ReportToChild | SecondaryClickAction::Ignore => {}
            }
        }
    }

    fn handle_mouse_move(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let now = current_time();
        let (x, y) = Self::point_from_lparam(lparam);

        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                self.tracking_mouse = true;
            }
        }

        if self.active().win_confirm_open() {
            self.clear_chrome_hover(now);
            self.hovered_confirm_btn = self
                .active_mut()
                .win_confirm_pointer_move([f64::from(x), f64::from(y)], now);
            return;
        }

        if self.active().win_rename_open() {
            self.clear_chrome_hover(now);
            self.hovered_rename_btn = self
                .active_mut()
                .win_rename_pointer_move([f64::from(x), f64::from(y)], now);
            return;
        }

        if self.active().win_switcher_open() {
            self.clear_chrome_hover(now);
            self.hovered_switcher_row = self
                .active_mut()
                .win_switcher_pointer_move([f64::from(x), f64::from(y)], now);
            return;
        }

        if self.active().win_popup_open() {
            self.clear_chrome_hover(now);
            self.hovered_popup_item = self
                .active_mut()
                .win_popup_pointer_move([f64::from(x), f64::from(y)], now);
            return;
        }

        if self.active().overlay_kind() != OverlayKind::None {
            self.clear_chrome_hover(now);
            self.active_mut()
                .overlay_pointer(Some([f64::from(x), f64::from(y)]), now);
            return;
        }

        let pt = [f64::from(x), f64::from(y)];
        if let Some(idx) = self.middle_close_tab {
            let still_inside = matches!(
                self.active().win_tab_hit_test(pt),
                Some(WinTabHit::Tab(h) | WinTabHit::Close(h)) if h == idx
            );
            if !still_inside {
                self.middle_close_tab = None;
                let _ = unsafe { ReleaseCapture() };
            }
        }
        if let Some(mut drag) = self.tab_drag {
            if !drag.dragging && (pt[0] - drag.start_x).abs() >= 6.0 * self.scale {
                drag.dragging = true;
            }
            if drag.dragging
                && let Some(rect) = self.active().win_tab_rect(drag.tab_idx)
            {
                let desired_x = pt[0] - drag.grab_offset_x;
                let center_x = desired_x + rect[2] * 0.5;
                if let Some(target_idx) = self.active().win_tab_drop_index(center_x)
                    && target_idx != drag.tab_idx
                {
                    self.move_tab(drag.tab_idx, target_idx, now);
                    drag.tab_idx = target_idx;
                }
                let updated_x = self
                    .active()
                    .win_tab_rect(drag.tab_idx)
                    .map_or(rect[0], |r| r[0]);
                let dx = (pt[0] - drag.grab_offset_x) - updated_x;
                self.active_mut().set_win_tab_drag(Some((drag.tab_idx, dx)), now);
            }
            self.tab_drag = Some(drag);
            return;
        }
        let over_cap = self.active().win_caption_hit_test(pt);
        if over_cap != self.hovered_caption {
            self.hovered_caption = over_cap;
            self.active_mut().set_win_caption_hover(over_cap, now);
        }

        let over_gear = over_cap.is_none() && self.active().settings_button_hit_test(pt);
        if over_gear != self.hovered_settings_button {
            self.hovered_settings_button = over_gear;
            self.active_mut().set_settings_button_hovered(over_gear, now);
        }

        let tab_hit = if over_cap.is_some() || over_gear {
            None
        } else {
            self.active().win_tab_hit_test(pt)
        };
        if tab_hit != self.hovered_tab {
            self.hovered_tab = tab_hit;
            self.active_mut().set_win_tab_hover(tab_hit, now);
        }
        if self.plus_press_start.is_some() && tab_hit != Some(WinTabHit::NewTab) {
            self.cancel_plus_press(now);
        }

        let cell = self.active().grid_cell_at(f64::from(x), f64::from(y));
        if self.selecting {
            self.autoscroll_pos = Some([f64::from(x), f64::from(y)]);
            if let Some(cell) = cell {
                self.active_mut().update_selection(cell, now);
            }
            return;
        }

        let mods = Self::win_mouse_mods(wparam);
        if self.active().mouse_tracking_active()
            && let Some(cell) = cell
        {
            let mk_left = (wparam.0 as u32 & 0x0001) != 0;
            let mk_right = (wparam.0 as u32 & 0x0002) != 0;
            let mk_middle = (wparam.0 as u32 & 0x0010) != 0;
            let (kind, btn) = if mk_left {
                (MouseEvent::Drag, Button::Left)
            } else if mk_right {
                (MouseEvent::Drag, Button::Right)
            } else if mk_middle {
                (MouseEvent::Drag, Button::Middle)
            } else {
                (MouseEvent::Motion, Button::Left)
            };
            let _ = self.active_mut().report_mouse(
                kind,
                btn,
                cell,
                Some((x.max(0) as u32, y.max(0) as u32)),
                mods,
                now,
            );
        }

        let ctrl_down = unsafe {
            windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(i32::from(VK_CONTROL.0)) < 0
        };
        let hover_cell = if ctrl_down { cell } else { None };
        let _ = self.active_mut().set_link_hover(hover_cell, now);
        if let Some(link) = self.active_mut().take_link_cursor_update() {
            self.hovered_link = link;
        }
    }

    fn handle_wheel(&mut self, wparam: WPARAM, lparam: LPARAM) {
        let now = current_time();
        let (sx, sy) = Self::point_from_lparam(lparam);
        let mut pt = POINT { x: sx, y: sy };
        let _ = unsafe { ScreenToClient(self.hwnd, &mut pt) };
        let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;

        if self.active().win_confirm_open()
            || self.active().win_rename_open()
            || self.active().win_switcher_open()
        {
            return;
        }

        if self.active().win_popup_open() {
            self.hovered_popup_item = false;
            self.active_mut().close_win_popup(now);
            return;
        }

        if self.active().overlay_kind() != OverlayKind::None {
            let lines = f64::from(delta) / f64::from(WHEEL_DELTA) * 3.0;
            self.active_mut().overlay_scroll(lines, now);
            return;
        }

        if let Some(cell) = self
            .active()
            .grid_cell_at(f64::from(pt.x), f64::from(pt.y))
            && self.active().mouse_tracking_active()
        {
            self.wheel_accum += delta;
            let mods = Self::win_mouse_mods(wparam);
            while self.wheel_accum.abs() >= WHEEL_DELTA as i32 {
                let button = if self.wheel_accum > 0 {
                    self.wheel_accum -= WHEEL_DELTA as i32;
                    Button::WheelUp
                } else {
                    self.wheel_accum += WHEEL_DELTA as i32;
                    Button::WheelDown
                };
                self.active_mut().report_mouse(
                    MouseEvent::Press,
                    button,
                    cell,
                    Some((pt.x.max(0) as u32, pt.y.max(0) as u32)),
                    mods,
                    now,
                );
            }
            return;
        }

        let lines = f64::from(delta) / f64::from(WHEEL_DELTA) * 3.0;
        if self.active().alternate_scroll_active() {
            let steps = lines.abs().round().max(1.0) as usize;
            let _ = self.active_mut().alternate_scroll(delta > 0, steps, now);
            return;
        }
        self.active_mut()
            .scroll_input(lines, now, false, false, false, now);
    }

    fn handle_keydown(&mut self, wparam: WPARAM, lparam: LPARAM) -> bool {
        let vk = (wparam.0 & 0xFFFF) as u16;
        // Ignore pure modifier presses so Alt/Ctrl/Shift down doesn't dismiss anything or send bytes.
        if vk == VK_SHIFT.0 || vk == VK_CONTROL.0 || vk == VK_MENU.0 {
            return false;
        }

        let now = current_time();
        let mods = current_modifiers();
        self.suppress_next_char = false;

        if self.active().win_confirm_open() {
            self.suppress_next_char = true;
            if let Some(res) = self.active_mut().win_confirm_key(vk, now) {
                match res {
                    WinConfirmResult::Confirm => self.execute_pending_close(now),
                    WinConfirmResult::Cancel => {
                        self.pending_close = None;
                        self.hovered_confirm_btn = false;
                    }
                }
            }
            return true;
        }

        if self.active().win_rename_open() {
            let res = self.active_mut().win_rename_key(vk, mods.control, now);
            if res.is_some() || mods.control {
                self.suppress_next_char = true;
            }
            match res {
                Some(WinRenameResult::Commit { tab_idx, title }) => {
                    self.commit_tab_rename(tab_idx, title, now);
                }
                Some(WinRenameResult::Cancel) => {
                    self.hovered_rename_btn = false;
                }
                None => {}
            }
            return true;
        }

        if self.active().win_switcher_open() {
            if matches!(keys::match_shortcut(vk, mods), Some(AppShortcut::ShowAllTabs)) {
                self.hovered_switcher_row = false;
                self.active_mut().close_win_switcher(now);
                self.suppress_next_char = true;
                return true;
            }
            let res = self.active_mut().win_switcher_key(vk, now);
            if res.is_some() || mods.control {
                self.suppress_next_char = true;
            }
            match res {
                Some(WinSwitcherResult::Select(idx)) => {
                    self.hovered_switcher_row = false;
                    self.switch_to_tab(idx, now);
                }
                Some(WinSwitcherResult::Cancel) => {
                    self.hovered_switcher_row = false;
                }
                None => {}
            }
            return true;
        }

        if self.active().win_popup_open() {
            if let Some(action) = self.active_mut().win_popup_key(vk, now) {
                self.suppress_next_char = true;
                if let Some(id) = action {
                    self.hovered_popup_item = false;
                    self.handle_popup_command(id, now);
                }
                if !self.active().win_popup_open() {
                    self.hovered_popup_item = false;
                }
                return true;
            }
        }

        if let Some(shortcut) = keys::match_shortcut(vk, mods) {
            self.handle_shortcut(shortcut, now);
            self.suppress_next_char = true;
            return true;
        }

        if self.active().overlay_has_focus() {
            if let Some(okey) = overlay_key_from_vk(vk) {
                let (outcome, action) = self
                    .active_mut()
                    .overlay_key(okey, overlay_mods(mods), now);
                if let Some(action) = action {
                    self.handle_shell_action(action, now);
                }
                if outcome == mt_gpu::KeyOutcome::Consumed {
                    self.suppress_next_char = true;
                    return true;
                }
            }
            return false;
        }

        if self.active().local_dock_active()
            && self
                .active_mut()
                .local_dock_key(vk, mods.control, mods.shift, mods.option, now)
        {
            self.suppress_next_char = true;
            return true;
        }

        let extended = ((lparam.0 as usize) & (1 << 24)) != 0;
        if let Some(bytes) = encode_win_key(vk, extended, mods, self.active()) {
            let deletion = is_text_deletion_vk(vk);
            self.active_mut().send_input(&bytes, now, deletion);
            self.suppress_next_char = true;
            return true;
        }
        false
    }

    fn handle_char(&mut self, wparam: WPARAM) {
        let code = (wparam.0 & 0xFFFF) as u16;
        if self.suppress_next_char {
            self.suppress_next_char = false;
            return;
        }

        let ch = if (0xD800..=0xDBFF).contains(&code) {
            self.pending_surrogate = Some(code);
            return;
        } else if (0xDC00..=0xDFFF).contains(&code) {
            let Some(hi) = self.pending_surrogate.take() else {
                return;
            };
            let scalar = 0x10000 + ((u32::from(hi - 0xD800) << 10) | u32::from(code - 0xDC00));
            let Some(c) = char::from_u32(scalar) else {
                return;
            };
            c
        } else {
            self.pending_surrogate = None;
            // Control chars (< 0x20, 0x7F) are handled by WM_KEYDOWN/WM_SYSKEYDOWN.
            if code < 0x20 || code == 0x7F {
                return;
            }
            let Some(c) = char::from_u32(u32::from(code)) else {
                return;
            };
            c
        };

        let now = current_time();
        if self.active().win_confirm_open() || self.active().win_popup_open() {
            return;
        }
        if self.active().win_rename_open() {
            self.active_mut().win_rename_char(ch, now);
            return;
        }
        if self.active().win_switcher_open() {
            self.active_mut().win_switcher_char(ch, now);
            return;
        }
        if self.active().overlay_has_focus() {
            let mods = current_modifiers();
            let (_, action) = self
                .active_mut()
                .overlay_key(mt_gpu::Key::Char(ch), overlay_mods(mods), now);
            if let Some(action) = action {
                self.handle_shell_action(action, now);
            }
            return;
        }

        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        if self.active().local_dock_active() {
            self.active_mut().local_dock_insert(s, now);
            return;
        }
        self.active_mut().send_input(s.as_bytes(), now, false);
    }

    fn caption_from_ht(ht: usize) -> Option<WinCaptionButton> {
        match ht as u32 {
            HTMINBUTTON => Some(WinCaptionButton::Minimize),
            HTMAXBUTTON => Some(WinCaptionButton::Maximize),
            HTCLOSE => Some(WinCaptionButton::Close),
            _ => None,
        }
    }

    fn open_system_menu(&self, sx: i32, sy: i32) {
        let menu = unsafe { GetSystemMenu(self.hwnd, false) };
        if menu.is_invalid() {
            return;
        }
        let zoomed = unsafe { IsZoomed(self.hwnd) }.as_bool();
        unsafe {
            let _ = EnableMenuItem(
                menu,
                SC_RESTORE,
                MF_BYCOMMAND | if zoomed { MF_ENABLED } else { MF_GRAYED },
            );
            let _ = EnableMenuItem(
                menu,
                SC_MOVE,
                MF_BYCOMMAND | if zoomed { MF_GRAYED } else { MF_ENABLED },
            );
            let _ = EnableMenuItem(
                menu,
                SC_SIZE,
                MF_BYCOMMAND | if zoomed { MF_GRAYED } else { MF_ENABLED },
            );
            let _ = EnableMenuItem(
                menu,
                SC_MAXIMIZE,
                MF_BYCOMMAND | if zoomed { MF_GRAYED } else { MF_ENABLED },
            );
        }
        let cmd = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                sx,
                sy,
                Some(0),
                self.hwnd,
                None,
            )
        };
        if cmd.0 != 0 {
            let _ = unsafe {
                PostMessageW(
                    Some(self.hwnd),
                    WM_SYSCOMMAND,
                    WPARAM(cmd.0 as usize),
                    LPARAM(0),
                )
            };
        }
    }

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCACTIVATE => {
                let active = (wparam.0 & 0xFFFF) != 0;
                let now = current_time();
                self.window_active = active;
                if !active {
                    self.hovered_caption = None;
                    self.pressed_caption = None;
                }
                for tab in &mut self.tabs {
                    tab.set_win_window_active(active, now);
                    if !active {
                        tab.set_win_caption_hover(None, now);
                        tab.set_win_caption_pressed(None, now);
                    }
                }
                None
            }
            WM_NCCALCSIZE => {
                if wparam.0 != 0 && lparam.0 != 0 {
                    let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                    let original_top = params.rgrc[0].top;
                    let ret = unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) };
                    if ret.0 != 0 {
                        return Some(ret);
                    }
                    params.rgrc[0].top = original_top;
                    let zoomed = unsafe { IsZoomed(self.hwnd) }.as_bool();
                    if zoomed {
                        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
                        let dpi = if dpi == 0 { 96 } else { dpi };
                        let resize_h = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) }
                            + unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) };
                        params.rgrc[0].top += resize_h;

                        // Shrink edge by 2 px on auto-hide taskbar edges so mouseover still reveals taskbar.
                        let mon = unsafe { MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST) };
                        if !mon.is_invalid() {
                            let mut mon_info = MONITORINFO {
                                cbSize: size_of::<MONITORINFO>() as u32,
                                ..Default::default()
                            };
                            if unsafe { GetMonitorInfoW(mon, &mut mon_info) }.as_bool() {
                                let mut abd = APPBARDATA {
                                    cbSize: size_of::<APPBARDATA>() as u32,
                                    ..Default::default()
                                };
                                let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) } as u32;
                                if (state & ABS_AUTOHIDE) != 0 {
                                    let has_bar = |edge: u32| -> bool {
                                        let mut data = APPBARDATA {
                                            cbSize: size_of::<APPBARDATA>() as u32,
                                            uEdge: edge,
                                            rc: mon_info.rcMonitor,
                                            ..Default::default()
                                        };
                                        unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut data) != 0 }
                                    };
                                    if has_bar(ABE_TOP) {
                                        params.rgrc[0].top += AUTOHIDE_TASKBAR_SIZE;
                                    }
                                    if has_bar(ABE_BOTTOM) {
                                        params.rgrc[0].bottom -= AUTOHIDE_TASKBAR_SIZE;
                                    }
                                    if has_bar(ABE_LEFT) {
                                        params.rgrc[0].left += AUTOHIDE_TASKBAR_SIZE;
                                    }
                                    if has_bar(ABE_RIGHT) {
                                        params.rgrc[0].right -= AUTOHIDE_TASKBAR_SIZE;
                                    }
                                }
                            }
                        }
                    }
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_NCHITTEST => {
                let orig = unsafe { DefWindowProcW(self.hwnd, msg, wparam, lparam) };
                if orig.0 != HTCLIENT as isize {
                    return Some(orig);
                }
                let (sx, sy) = Self::point_from_lparam(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = unsafe { ScreenToClient(self.hwnd, &mut pt) };
                let zoomed = unsafe { IsZoomed(self.hwnd) }.as_bool();
                let header_h = self.active().win_header_height();
                if pt.y >= 0 && f64::from(pt.y) < header_h {
                    let c_pt = [f64::from(pt.x), f64::from(pt.y)];
                    if self.active().win_confirm_open()
                        || self.active().win_rename_open()
                        || self.active().win_switcher_open()
                        || self.active().win_popup_open()
                        || self.active().overlay_kind() != OverlayKind::None
                    {
                        return Some(LRESULT(HTCLIENT as isize));
                    }
                    if let Some(cap) = self.active().win_caption_hit_test(c_pt) {
                        let code = match cap {
                            WinCaptionButton::Minimize => HTMINBUTTON,
                            WinCaptionButton::Maximize => HTMAXBUTTON,
                            WinCaptionButton::Close => HTCLOSE,
                        };
                        return Some(LRESULT(code as isize));
                    }
                    if !zoomed {
                        let edge = (5.0 * self.scale).round() as i32;
                        if pt.y < edge {
                            let code = if pt.x < edge {
                                HTTOPLEFT
                            } else if pt.x >= self.width as i32 - edge {
                                HTTOPRIGHT
                            } else {
                                HTTOP
                            };
                            return Some(LRESULT(code as isize));
                        }
                    }
                    if self.active().settings_button_hit_test(c_pt)
                        || self.active().win_tab_hit_test(c_pt).is_some()
                    {
                        return Some(LRESULT(HTCLIENT as isize));
                    }
                    return Some(LRESULT(HTCAPTION as isize));
                }
                Some(LRESULT(HTCLIENT as isize))
            }
            WM_NCMOUSEMOVE => {
                let now = current_time();
                if let Some(cap) = Self::caption_from_ht(wparam.0) {
                    if self.hovered_settings_button {
                        self.hovered_settings_button = false;
                        self.active_mut().set_settings_button_hovered(false, now);
                    }
                    if self.hovered_tab.is_some() {
                        self.hovered_tab = None;
                        self.active_mut().set_win_tab_hover(None, now);
                    }
                    if self.hovered_caption != Some(cap) {
                        self.hovered_caption = Some(cap);
                        self.active_mut().set_win_caption_hover(Some(cap), now);
                    }
                    if !self.tracking_nc_mouse {
                        let mut tme = TRACKMOUSEEVENT {
                            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                            dwFlags: TME_LEAVE | TME_NONCLIENT,
                            hwndTrack: self.hwnd,
                            dwHoverTime: 0,
                        };
                        if unsafe { TrackMouseEvent(&mut tme) }.is_ok() {
                            self.tracking_nc_mouse = true;
                        }
                    }
                    return Some(LRESULT(0));
                }
                if self.hovered_caption.is_some() {
                    self.hovered_caption = None;
                    self.active_mut().set_win_caption_hover(None, now);
                }
                None
            }
            WM_NCMOUSELEAVE_MSG => {
                self.tracking_nc_mouse = false;
                let now = current_time();
                if self.hovered_caption.is_some() {
                    self.hovered_caption = None;
                    self.active_mut().set_win_caption_hover(None, now);
                }
                if self.pressed_caption.is_some() {
                    self.pressed_caption = None;
                    self.active_mut().set_win_caption_pressed(None, now);
                }
                Some(LRESULT(0))
            }
            WM_NCLBUTTONDOWN => {
                let now = current_time();
                if let Some(cap) = Self::caption_from_ht(wparam.0) {
                    self.pressed_caption = Some(cap);
                    self.active_mut().set_win_caption_pressed(Some(cap), now);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_NCLBUTTONUP => {
                let now = current_time();
                if let Some(cap) = Self::caption_from_ht(wparam.0) {
                    let fire = self.pressed_caption.take() == Some(cap);
                    self.active_mut().set_win_caption_pressed(None, now);
                    if fire {
                        match cap {
                            WinCaptionButton::Minimize => {
                                let _ = unsafe {
                                    PostMessageW(
                                        Some(self.hwnd),
                                        WM_SYSCOMMAND,
                                        WPARAM(SC_MINIMIZE as usize),
                                        LPARAM(0),
                                    )
                                };
                            }
                            WinCaptionButton::Maximize => {
                                let cmd = if unsafe { IsZoomed(self.hwnd) }.as_bool() {
                                    SC_RESTORE
                                } else {
                                    SC_MAXIMIZE
                                };
                                let _ = unsafe {
                                    PostMessageW(
                                        Some(self.hwnd),
                                        WM_SYSCOMMAND,
                                        WPARAM(cmd as usize),
                                        LPARAM(0),
                                    )
                                };
                            }
                            WinCaptionButton::Close => {
                                let _ = unsafe {
                                    PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0))
                                };
                            }
                        }
                    }
                    return Some(LRESULT(0));
                }
                if self.pressed_caption.take().is_some() {
                    self.active_mut().set_win_caption_pressed(None, now);
                }
                None
            }
            WM_NCRBUTTONUP => {
                if wparam.0 == HTCAPTION as usize {
                    let (sx, sy) = Self::point_from_lparam(lparam);
                    self.open_system_menu(sx, sy);
                    return Some(LRESULT(0));
                }
                None
            }
            WM_SIZE => {
                // Ignore SIZE_MINIMIZED (0x0 layout).
                if wparam.0 != 1 {
                    let now = current_time();
                    let maximized = unsafe { IsZoomed(self.hwnd) }.as_bool();
                    for tab in &mut self.tabs {
                        tab.set_win_maximized(maximized, now);
                    }
                    self.hovered_popup_item = false;
                    self.active_mut().close_win_popup(now);
                    let w = (lparam.0 & 0xFFFF) as u32;
                    let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                    self.resize_all(w, h);
                    self.active_mut().pacer.wake_once(now);
                }
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                let dpi = ((wparam.0 >> 16) & 0xFFFF) as u32;
                if dpi > 0 {
                    self.scale = f64::from(dpi) / 96.0;
                }
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                let _ = unsafe {
                    SetWindowPos(
                        self.hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )
                };
                Some(LRESULT(0))
            }
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                let _ = unsafe { ValidateRect(Some(self.hwnd), None) };
                self.active_mut().pacer.wake_once(current_time());
                Some(LRESULT(0))
            }
            WM_SETFOCUS | WM_KILLFOCUS => {
                let focused = msg == WM_SETFOCUS;
                let now = current_time();
                if !focused {
                    self.cancel_plus_press(now);
                    self.cancel_tab_drag(now, true);
                    self.middle_close_tab = None;
                    self.pressed_caption = None;
                    self.active_mut().set_win_caption_pressed(None, now);
                    self.hovered_popup_item = false;
                    self.active_mut().close_win_popup(now);
                }
                self.active_mut().report_focus(focused, now);
                self.active_mut().pacer.wake_once(now);
                Some(LRESULT(0))
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                if self.handle_keydown(wparam, lparam) {
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_CHAR => {
                self.handle_char(wparam);
                Some(LRESULT(0))
            }
            WM_IME_STARTCOMPOSITION => {
                self.update_ime_window();
                Some(LRESULT(0))
            }
            WM_IME_COMPOSITION => {
                self.update_ime_window();
                let flags = lparam.0 as u32;
                let now = current_time();
                let himc = unsafe { ImmGetContext(self.hwnd) };
                if !himc.is_invalid() {
                    if (flags & GCS_COMPSTR.0) != 0
                        && let Some(comp) = Self::read_ime_string(himc, GCS_COMPSTR)
                    {
                        if self.active().overlay_has_focus() {
                            self.active_mut().overlay_set_preedit(&comp, now);
                        } else {
                            self.active_mut().set_preedit(&comp, now);
                        }
                    }
                    let mut committed = false;
                    if (flags & GCS_RESULTSTR.0) != 0
                        && let Some(result) = Self::read_ime_string(himc, GCS_RESULTSTR)
                    {
                        committed = true;
                        if self.active().overlay_has_focus() {
                            self.active_mut().overlay_commit_preedit(&result, now);
                        } else if self.active().local_dock_active()
                            && !result.contains(['\r', '\n'])
                        {
                            self.active_mut().set_preedit("", now);
                            if !result.is_empty() {
                                self.active_mut().local_dock_insert(&result, now);
                            }
                        } else {
                            self.active_mut().set_preedit("", now);
                            if !result.is_empty() {
                                self.active_mut().send_input(result.as_bytes(), now, false);
                            }
                        }
                    }
                    let _ = unsafe { ImmReleaseContext(self.hwnd, himc) };
                    if committed {
                        return Some(LRESULT(0));
                    }
                }
                None
            }
            WM_IME_ENDCOMPOSITION => {
                let now = current_time();
                if self.active().overlay_has_focus() {
                    self.active_mut().overlay_set_preedit("", now);
                } else {
                    self.active_mut().set_preedit("", now);
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                self.handle_mouse_button(Button::Left, true, wparam, lparam);
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                self.handle_mouse_button(Button::Left, false, wparam, lparam);
                Some(LRESULT(0))
            }
            WM_RBUTTONDOWN => {
                self.handle_mouse_button(Button::Right, true, wparam, lparam);
                Some(LRESULT(0))
            }
            WM_RBUTTONUP => {
                self.handle_mouse_button(Button::Right, false, wparam, lparam);
                Some(LRESULT(0))
            }
            WM_MBUTTONDOWN => {
                self.handle_mouse_button(Button::Middle, true, wparam, lparam);
                Some(LRESULT(0))
            }
            WM_MBUTTONUP => {
                self.handle_mouse_button(Button::Middle, false, wparam, lparam);
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                self.handle_mouse_move(wparam, lparam);
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE_MSG => {
                self.tracking_mouse = false;
                let now = current_time();
                if self.hovered_caption.is_some() {
                    self.hovered_caption = None;
                    self.active_mut().set_win_caption_hover(None, now);
                }
                if self.hovered_settings_button {
                    self.hovered_settings_button = false;
                    self.active_mut().set_settings_button_hovered(false, now);
                }
                if self.hovered_tab.is_some() {
                    self.hovered_tab = None;
                    self.active_mut().set_win_tab_hover(None, now);
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                self.handle_wheel(wparam, lparam);
                Some(LRESULT(0))
            }
            WM_CAPTURECHANGED => {
                let now = current_time();
                self.selecting = false;
                self.autoscroll_pos = None;
                self.middle_close_tab = None;
                self.cancel_tab_drag(now, false);
                self.cancel_plus_press(now);
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 as u32 & 0xFFFF) == 1 {
                    let cursor_id = if self.active().win_confirm_open() {
                        if self.hovered_confirm_btn {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        }
                    } else if self.active().win_rename_open() {
                        if self.hovered_rename_btn {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        }
                    } else if self.active().win_switcher_open() {
                        if self.hovered_switcher_row {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        }
                    } else if self.active().win_popup_open() {
                        if self.hovered_popup_item {
                            IDC_HAND
                        } else {
                            IDC_ARROW
                        }
                    } else if self.hovered_caption.is_some() {
                        IDC_ARROW
                    } else if self.hovered_link
                        || self.hovered_settings_button
                        || self.hovered_tab.is_some()
                    {
                        IDC_HAND
                    } else if self.active().overlay_kind() == OverlayKind::None
                        && !self.active().mouse_tracking_active()
                    {
                        IDC_IBEAM
                    } else {
                        IDC_ARROW
                    };
                    if let Ok(cursor) = unsafe { LoadCursorW(None, cursor_id) } {
                        unsafe { SetCursor(Some(cursor)) };
                    }
                    Some(LRESULT(1))
                } else {
                    None
                }
            }
            WM_ENTERSIZEMOVE => {
                let now = current_time();
                self.hovered_popup_item = false;
                self.active_mut().close_win_popup(now);
                self.in_size_move = true;
                for tab in &mut self.tabs {
                    tab.set_live_resizing(true);
                }
                unsafe { SetTimer(Some(self.hwnd), SIZEMOVE_TIMER_ID, 16, None) };
                Some(LRESULT(0))
            }
            WM_EXITSIZEMOVE => {
                self.in_size_move = false;
                let _ = unsafe { KillTimer(Some(self.hwnd), SIZEMOVE_TIMER_ID) };
                for tab in &mut self.tabs {
                    tab.set_live_resizing(false);
                }
                save_window_placement(self.hwnd);
                self.active_mut().pacer.wake_once(current_time());
                Some(LRESULT(0))
            }
            WM_DROPFILES => {
                let hdrop = HDROP(wparam.0 as *mut std::ffi::c_void);
                let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
                let mut quoted = Vec::with_capacity(count as usize);
                for i in 0..count {
                    let len = unsafe { DragQueryFileW(hdrop, i, None) };
                    if len > 0 {
                        let mut buf = vec![0u16; len as usize + 1];
                        let copied = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) };
                        let path = String::from_utf16_lossy(&buf[..copied as usize]);
                        quoted.push(quote_shell_path(&path));
                    }
                }
                unsafe { DragFinish(hdrop) };
                if !quoted.is_empty() {
                    let payload = quoted.join(" ");
                    let now = current_time();
                    if self.active().local_dock_active() && !payload.contains(['\r', '\n']) {
                        self.active_mut().local_dock_insert(&payload, now);
                    } else {
                        self.active_mut().send_input(payload.as_bytes(), now, false);
                    }
                }
                Some(LRESULT(0))
            }
            WM_TIMER => {
                if wparam.0 == SIZEMOVE_TIMER_ID {
                    let _ = self.tick();
                    Some(LRESULT(0))
                } else if wparam.0 == PLUS_HOLD_TIMER_ID {
                    let now = current_time();
                    self.plus_menu_opened = true;
                    self.show_shell_picker_menu(now);
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_APP_DISPATCH => {
                drain_main_callbacks();
                self.active_mut().pacer.wake_once(current_time());
                Some(LRESULT(0))
            }
            WM_APP_WAKE => {
                super::clear_wake_pending();
                Some(LRESULT(0))
            }
            WM_APP_SETTINGS_CHANGED => {
                let now = current_time();
                for tab in &mut self.tabs {
                    tab.adopt_all_settings();
                    tab.pacer.wake_once(now);
                }
                apply_window_appearance(
                    self.hwnd,
                    self.active().window_opacity(),
                    self.active().transparent_bars(),
                );
                self.sync_title();
                self.sync_tabs_chrome(now);
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                let now = current_time();
                self.request_close(PendingWinClose::Window, now);
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                super::settings_window::close_if_open();
                if self.plus_press_start.is_some() {
                    let _ = unsafe { KillTimer(Some(self.hwnd), PLUS_HOLD_TIMER_ID) };
                }
                if self.in_size_move {
                    let _ = unsafe { KillTimer(Some(self.hwnd), SIZEMOVE_TIMER_ID) };
                }
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

pub unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize) };
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }

    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    if !ptr.is_null() {
        let state = unsafe { &mut *ptr };
        if msg == WM_NCDESTROY_MSG {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            drop(unsafe { Box::from_raw(ptr) });
            return LRESULT(0);
        }
        if let Some(res) = state.handle_message(msg, wparam, lparam) {
            return res;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

const WM_NCDESTROY_MSG: u32 = windows::Win32::UI::WindowsAndMessaging::WM_NCDESTROY;

pub fn create_main_window(
    hinstance: windows::Win32::Foundation::HMODULE,
    class_name: PCWSTR,
    ctx: Rc<GpuContext>,
) -> Result<(HWND, bool), String> {
    let placement = load_window_placement();
    let (init_x, init_y, init_w, init_h, maximized) = match placement {
        Some(p) => (p.x, p.y, p.w, p.h, p.maximized),
        None => (
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            1160,
            760,
            false,
        ),
    };
    let title = HSTRING::from("Metalterm");
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            &title,
            windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW
                | windows::Win32::UI::WindowsAndMessaging::WS_CLIPCHILDREN
                | windows::Win32::UI::WindowsAndMessaging::WS_CLIPSIBLINGS,
            init_x,
            init_y,
            init_w,
            init_h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))?;

    let state = match WindowState::new(hwnd, ctx) {
        Ok(mut state) => {
            if maximized {
                for tab in &mut state.tabs {
                    tab.set_win_maximized(true, current_time());
                }
            }
            state
        }
        Err(err) => {
            let _ = unsafe { DestroyWindow(hwnd) };
            return Err(err);
        }
    };
    let raw = Box::into_raw(Box::new(state));
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
        DragAcceptFiles(hwnd, true);
    }
    Ok((hwnd, maximized))
}

pub fn tick_hwnd(hwnd: HWND) -> (Cadence, bool) {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowState;
    if ptr.is_null() {
        return (Cadence::Idle, false);
    }
    let state = unsafe { &mut *ptr };
    let presented = state.tick();
    (state.cadence(current_time()), presented)
}
