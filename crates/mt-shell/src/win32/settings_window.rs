//! Native Win32 + Direct3D 11 interactive Settings window.

use std::cell::RefCell;
use std::rc::Rc;

use mt_atlas::font::installed_monospace_families;
use mt_core::settings::{
    Control, Field, Section, Settings, Value, choices, control_of, format_value,
    nudge_stepper_value, range,
};
use mt_core::{THEMES, Theme, available_windows_shells, default_theme};
use mt_gpu::elements::kit::{
    DrawList, Kit, Metrics, Rect, Role, UiFaces, WEIGHT_REGULAR, WEIGHT_SEMIBOLD, with_alpha,
};
use mt_gpu::grid::GAMMA_BOOST;
use mt_gpu::shape::{ShapeInstance, ShapeUniforms};
use mt_gpu::text::{FRAMES_IN_FLIGHT, TextResources, clear_atlas, clear_colour_page};
use mt_gpu::uitext::UiTextUniforms;
use mt_gpu::{AtlasHandle, GpuContext, srgb_to_linear};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D11::D3D11_VIEWPORT;
use windows::Win32::Graphics::Dwm::{DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Dxgi::DXGI_PRESENT;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_ESCAPE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect,
    GetWindowLongPtrW, GWLP_USERDATA, IDC_ARROW, IDC_HAND, KillTimer, LoadCursorW, PostMessageW,
    RegisterClassExW, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, WHEEL_DELTA,
    WM_CAPTURECHANGED, WM_DESTROY, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_ERASEBKGND,
    WM_EXITSIZEMOVE, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WM_SIZE, WM_TIMER, WNDCLASSEXW,
    WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_OVERLAPPEDWINDOW,
};
use windows_core::{BOOL, HSTRING, PCWSTR};

use super::current_time;
use super::swapchain::SwapChainSurface;

thread_local! {
    static SETTINGS_WIN: RefCell<Option<Box<SettingsWindow>>> = const { RefCell::new(None) };
    static REGISTERED_CLASS: RefCell<bool> = const { RefCell::new(false) };
}

const DEFAULT_WIDTH_PT: f64 = 900.0;
const DEFAULT_HEIGHT_PT: f64 = 660.0;
const SIDEBAR_WIDTH_PT: f64 = 204.0;
const SIZEMOVE_TIMER_ID: usize = 1;
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

#[derive(Clone)]
enum HitAction {
    SelectSection(Section),
    OpenToml,
    ResetAll,
    SetField(Field, Value),
    DragSlider { field: Field, track: Rect },
}

struct HitTarget {
    rect: Rect,
    action: HitAction,
}

#[derive(Clone, Copy)]
struct ActiveSliderDrag {
    field: Field,
    track: Rect,
}

struct SettingsWindow {
    hwnd: HWND,
    owner: HWND,
    ctx: Rc<GpuContext>,
    surface: SwapChainSurface,
    atlas_handle: AtlasHandle,
    text: TextResources,
    faces: UiFaces,
    draw_list: DrawList,
    width: u32,
    height: u32,
    scale: f64,
    active_section: Section,
    scroll_y: f64,
    content_height: f64,
    hover_pos: Option<[f64; 2]>,
    hover_index: Option<usize>,
    tracking_mouse: bool,
    in_size_move: bool,
    slider_drag: Option<ActiveSliderDrag>,
    hits: Vec<HitTarget>,
    mono_families: Vec<String>,
    frame_index: usize,
    generation: u64,
    dirty: bool,
}

fn ensure_window_class() -> Result<(), String> {
    let already = REGISTERED_CLASS.with(|flag| *flag.borrow());
    if already {
        return Ok(());
    }
    let hinstance = unsafe { GetModuleHandleW(None) }.map_err(|e| format!("GetModuleHandleW: {e}"))?;
    let class_name = HSTRING::from("MetaltermSettingsWindowClass");
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: Default::default(),
        lpfnWndProc: Some(settings_wnd_proc),
        hInstance: hinstance.into(),
        hIcon: super::load_app_icon(hinstance, false),
        hIconSm: super::load_app_icon(hinstance, true),
        hCursor: cursor,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&wc) } == 0 {
        return Err("RegisterClassExW(Settings) failed".to_owned());
    }
    REGISTERED_CLASS.with(|flag| *flag.borrow_mut() = true);
    Ok(())
}

pub fn open_or_focus(owner: HWND, ctx: Rc<GpuContext>) {
    let existing = SETTINGS_WIN.with(|slot| slot.borrow().as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = existing {
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        mark_dirty_if_open();
        return;
    }

    if let Err(err) = ensure_window_class() {
        eprintln!("metalterm: {err}");
        return;
    }
    let Ok(hinstance) = (unsafe { GetModuleHandleW(None) }) else {
        return;
    };
    let dpi = unsafe { GetDpiForWindow(owner) };
    let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };
    let init_w = (DEFAULT_WIDTH_PT * scale).round() as i32;
    let init_h = (DEFAULT_HEIGHT_PT * scale).round() as i32;
    let class_name = HSTRING::from("MetaltermSettingsWindowClass");
    let title = HSTRING::from("Metalterm Settings");

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            Default::default(),
            &class_name,
            &title,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            init_w,
            init_h,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }) else {
        return;
    };

    let Ok(mut win) = SettingsWindow::new(hwnd, owner, ctx) else {
        let _ = unsafe { DestroyWindow(hwnd) };
        return;
    };

    let dark: BOOL = true.into();
    let _ = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    win.render(true);
    let _ = unsafe { ValidateRect(Some(hwnd), None) };

    let mut boxed = Box::new(win);
    let raw: *mut SettingsWindow = &mut *boxed;
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
    }
    SETTINGS_WIN.with(|slot| *slot.borrow_mut() = Some(boxed));

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
}

pub fn tick_if_dirty(vsync: bool) -> bool {
    SETTINGS_WIN.with(|slot| {
        if let Some(win) = slot.borrow_mut().as_mut()
            && win.dirty
        {
            return win.render(vsync);
        }
        false
    })
}

pub fn mark_dirty_if_open() {
    SETTINGS_WIN.with(|slot| {
        if let Some(win) = slot.borrow_mut().as_mut() {
            win.dirty = true;
        }
    });
}

pub fn close_if_open() {
    let hwnd = SETTINGS_WIN.with(|slot| slot.borrow().as_ref().map(|w| w.hwnd));
    if let Some(hwnd) = hwnd {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

impl SettingsWindow {
    fn new(hwnd: HWND, owner: HWND, ctx: Rc<GpuContext>) -> Result<Self, String> {
        let mut rect = RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut rect);
        }
        let width = (rect.right - rect.left).max(1) as u32;
        let height = (rect.bottom - rect.top).max(1) as u32;
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let scale = if dpi == 0 { 1.0 } else { f64::from(dpi) / 96.0 };

        let surface = SwapChainSurface::new(&ctx.gpu, hwnd, width, height)?;
        let atlas_handle = ctx
            .atlas_with_line_height("", 14.0, scale, 1.2)
            .map_err(|e| format!("settings atlas: {e}"))?;
        let mut text = TextResources::new(&ctx.gpu, &ctx.pipelines, atlas_handle.texture.clone())
            .map_err(|e| format!("settings text resources: {e}"))?;
        text.set_colour_texture(atlas_handle.colour());

        let mono_families = installed_monospace_families();

        Ok(Self {
            hwnd,
            owner,
            ctx,
            surface,
            atlas_handle,
            text,
            faces: UiFaces::default(),
            draw_list: DrawList::default(),
            width,
            height,
            scale,
            active_section: Section::Appearance,
            scroll_y: 0.0,
            content_height: 0.0,
            hover_pos: None,
            hover_index: None,
            tracking_mouse: false,
            in_size_move: false,
            slider_drag: None,
            hits: Vec::new(),
            mono_families,
            frame_index: 0,
            generation: 1,
            dirty: true,
        })
    }

    fn settings_theme(&self, settings: &Settings) -> Theme {
        let val = settings.get(Field::Theme);
        let key = val.as_text().unwrap_or_default().trim();
        mt_core::theme::by_key(key).unwrap_or_else(default_theme)
    }

    fn rebuild_atlas_for_scale(&mut self, scale: f64) {
        if (self.scale - scale).abs() <= f64::EPSILON {
            return;
        }
        self.scale = scale;
        if let Ok(handle) = self.ctx.atlas_with_line_height("", 14.0, scale, 1.2) {
            self.text.set_atlas_texture(handle.texture.clone());
            self.text.set_colour_texture(handle.colour());
            self.atlas_handle = handle;
            self.text.reset_glyph_tables();
        }
    }

    fn max_scroll(&self) -> f64 {
        (self.content_height - f64::from(self.height)).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        self.scroll_y = self.scroll_y.clamp(0.0, self.max_scroll());
    }

    fn notify_owner(&self) {
        let _ = unsafe {
            PostMessageW(
                Some(self.owner),
                super::window::WM_APP_SETTINGS_CHANGED,
                WPARAM(0),
                LPARAM(0),
            )
        };
    }

    fn open_settings_toml(&self) {
        let store = mt_gpu::settings_store::shared();
        let path_opt = store.borrow().path().map(std::path::Path::to_path_buf);
        if let Some(path) = path_opt {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if !path.exists() {
                let _ = std::fs::write(&path, "");
            }
            let arg = format!("\"{}\"", path.display());
            let app = HSTRING::from("notepad.exe");
            let params = HSTRING::from(arg.as_str());
            let open = HSTRING::from("open");
            unsafe {
                ShellExecuteW(
                    Some(self.hwnd),
                    &open,
                    &app,
                    &params,
                    PCWSTR::null(),
                    SW_SHOW,
                );
            }
        }
    }

    fn apply_slider_at(&mut self, drag: ActiveSliderDrag, x: f64) {
        let frac = ((x - drag.track.x) / drag.track.w.max(1.0)).clamp(0.0, 1.0);
        let (min, max, step) = range(drag.field);
        let raw = min + frac * (max - min);
        let stepped = min + ((raw - min) / step).round() * step;
        let clamped = stepped.clamp(min, max);
        let value = match drag.field {
            Field::Duration | Field::Scrollback | Field::BackgroundBlur => {
                Value::Int(clamped.round() as i64)
            }
            _ => Value::Float((clamped * 100.0).round() / 100.0),
        };
        let changed = mt_gpu::settings_store::shared()
            .borrow_mut()
            .set(drag.field, &value);
        if changed {
            self.dirty = true;
            self.notify_owner();
        }
    }

    fn build_ui(&mut self) {
        self.hits.clear();
        self.draw_list.clear();

        let store = mt_gpu::settings_store::shared();
        let settings = store.borrow();
        let theme = self.settings_theme(&settings);
        let ui_zoom = settings
            .get(Field::UiZoom)
            .as_float()
            .unwrap_or(1.0)
            .clamp(0.9, 1.3);

        let scale = self.scale;
        let s = scale * ui_zoom;
        let metrics = Metrics::new(s, 6.0 * s, 16.0 * s)
            .with_device_scale(scale)
            .with_zoom(ui_zoom);

        let w = f64::from(self.width);
        let h = f64::from(self.height);
        let sidebar_w = (SIDEBAR_WIDTH_PT * s).min(w * 0.38);

        let mut atlas = self.atlas_handle.atlas.borrow_mut();
        let mut kit = Kit::new(
            &mut atlas,
            &mut self.faces,
            &mut self.draw_list,
            &theme,
            metrics,
        );

        let hover_pos = self.hover_pos;
        let hovered = |r: &Rect| {
            hover_pos.is_some_and(|[px, py]| {
                px >= r.x && px <= r.right() && py >= r.y && py <= r.bottom()
            })
        };

        // ---- Left sidebar --------------------------------------------------
        kit.panel(
            Rect {
                x: 0.0,
                y: 0.0,
                w: sidebar_w,
                h,
            },
            0.0,
            Role::Fg.at(&theme, 0.03),
            0,
            0.0,
        );
        kit.segment(sidebar_w, 0.0, sidebar_w, h, Role::Fg.at(&theme, 0.08));

        let pad_x = 14.0 * s;
        let (title_base, title_h) = kit.text_metrics(11.0, WEIGHT_SEMIBOLD);
        kit.text_tracked(
            "SETTINGS",
            [pad_x, 18.0 * s + title_base],
            9.5,
            WEIGHT_SEMIBOLD,
            Role::Dim.at(&theme, 0.72),
            0.14,
        );

        let mut nav_y = 24.0 * s + title_h + 10.0 * s;
        let nav_h = 32.0 * s;
        let nav_gap = 4.0 * s;
        let nav_w = (sidebar_w - pad_x * 2.0).max(40.0);
        let (nav_base, nav_th) = kit.text_metrics(12.5, WEIGHT_SEMIBOLD);

        for section in Section::ALL {
            let rect = Rect {
                x: pad_x,
                y: nav_y,
                w: nav_w,
                h: nav_h,
            };
            let active = self.active_section == section;
            let fill = if active {
                Role::Accent.at(&theme, 0.16)
            } else if hovered(&rect) {
                Role::Fg.at(&theme, 0.07)
            } else {
                0
            };
            let stroke = if active {
                Role::Accent.at(&theme, 0.42)
            } else {
                0
            };
            if fill != 0 || stroke != 0 {
                kit.panel(rect, 7.0 * s, fill, stroke, metrics.hairline);
            }
            let text_col = if active {
                Role::Accent.at(&theme, 0.98)
            } else {
                Role::Fg.at(&theme, 0.85)
            };
            let py = rect.y + (rect.h - nav_th) * 0.5 + nav_base;
            kit.text(
                section.title(),
                [rect.x + 11.0 * s, py],
                12.5,
                if active { WEIGHT_SEMIBOLD } else { WEIGHT_REGULAR },
                text_col,
            );
            self.hits.push(HitTarget {
                rect,
                action: HitAction::SelectSection(section),
            });
            nav_y += nav_h + nav_gap;
        }

        // Sidebar footer action buttons
        let btn_h = 30.0 * s;
        let btn_gap = 8.0 * s;
        let footer_bottom = h - 16.0 * s;
        let reset_rect = Rect {
            x: pad_x,
            y: footer_bottom - btn_h,
            w: nav_w,
            h: btn_h,
        };
        let toml_rect = Rect {
            x: pad_x,
            y: reset_rect.y - btn_gap - btn_h,
            w: nav_w,
            h: btn_h,
        };
        let (btn_base, btn_th) = kit.text_metrics(11.0, WEIGHT_SEMIBOLD);

        for (rect, label, is_reset) in [
            (toml_rect, "Open settings.toml", false),
            (reset_rect, "Reset all", true),
        ] {
            let is_hov = hovered(&rect);
            let fill = if is_reset {
                if is_hov {
                    Role::Err.at(&theme, 0.22)
                } else {
                    Role::Err.at(&theme, 0.11)
                }
            } else if is_hov {
                Role::Fg.at(&theme, 0.11)
            } else {
                Role::Fg.at(&theme, 0.06)
            };
            let stroke = if is_reset {
                Role::Err.at(&theme, 0.35)
            } else {
                Role::Fg.at(&theme, 0.14)
            };
            kit.panel(rect, 6.0 * s, fill, stroke, metrics.hairline);
            let tw = kit.text_width(label, 11.0, WEIGHT_SEMIBOLD);
            let tx = rect.x + (rect.w - tw) * 0.5;
            let ty = rect.y + (rect.h - btn_th) * 0.5 + btn_base;
            let fg = if is_reset {
                Role::Err.at(&theme, 0.96)
            } else {
                Role::Fg.at(&theme, 0.88)
            };
            kit.text(label, [tx, ty], 11.0, WEIGHT_SEMIBOLD, fg);
            self.hits.push(HitTarget {
                rect,
                action: if is_reset {
                    HitAction::ResetAll
                } else {
                    HitAction::OpenToml
                },
            });
        }

        // ---- Right scrollable content pane ---------------------------------
        let content_x = sidebar_w + 26.0 * s;
        let content_right = (w - 28.0 * s).max(content_x + 220.0);
        let content_w = content_right - content_x;

        let mut cur_y = 22.0 * s - self.scroll_y;
        let (hdr_base, hdr_h) = kit.text_metrics(19.0, WEIGHT_SEMIBOLD);
        let (note_base, note_h) = kit.text_metrics(11.5, WEIGHT_REGULAR);
        let (lbl_base, lbl_h) = kit.text_metrics(12.5, WEIGHT_SEMIBOLD);
        let (sub_base, sub_h) = kit.text_metrics(10.5, WEIGHT_REGULAR);
        let (chip_base, chip_h) = kit.text_metrics(11.0, WEIGHT_SEMIBOLD);

        if cur_y + hdr_h + note_h >= 0.0 && cur_y <= h {
            kit.text(
                self.active_section.title(),
                [content_x, cur_y + hdr_base],
                19.0,
                WEIGHT_SEMIBOLD,
                Role::Fg.at(&theme, 0.96),
            );
            kit.text(
                self.active_section.note(),
                [content_x, cur_y + hdr_h + 3.0 * s + note_base],
                11.5,
                WEIGHT_REGULAR,
                Role::Dim.at(&theme, 0.8),
            );
        }
        cur_y += hdr_h + note_h + 22.0 * s;

        let ctrl_x = content_x + (content_w * 0.42).min(240.0 * s);
        let ctrl_max_w = (content_right - ctrl_x).max(160.0);
        let chip_h_px = (chip_h + 10.0 * s).max(24.0 * s);
        let chip_pad_x = 10.0 * s;
        let chip_gap = 6.0 * s;

        for field in Field::ALL
            .into_iter()
            .filter(|f| f.section() == self.active_section)
        {
            let value = settings.get(field).clone();
            let control = control_of(field);

            if control == Control::Cards {
                // Theme card grid across full `content_w`
                let row_top = cur_y;
                kit.text(
                    field.label(),
                    [content_x, cur_y + lbl_base],
                    12.5,
                    WEIGHT_SEMIBOLD,
                    Role::Fg.at(&theme, 0.94),
                );
                kit.text(
                    field.sublabel(),
                    [content_x + 68.0 * s, cur_y + lbl_base],
                    10.5,
                    WEIGHT_REGULAR,
                    Role::Dim.at(&theme, 0.78),
                );
                cur_y += lbl_h + 10.0 * s;

                let card_gap = 8.0 * s;
                let cols = ((content_w + card_gap) / (134.0 * s)).floor().max(2.0) as usize;
                let card_w = (content_w - card_gap * (cols.saturating_sub(1) as f64)) / (cols as f64);
                let card_h = 46.0 * s;
                let (card_base, card_th) = kit.text_metrics(10.5, WEIGHT_SEMIBOLD);

                for (idx, t) in THEMES.iter().enumerate() {
                    let col = idx % cols;
                    let row = idx / cols;
                    let rx = content_x + (col as f64) * (card_w + card_gap);
                    let ry = cur_y + (row as f64) * (card_h + card_gap);
                    let card_rect = Rect {
                        x: rx,
                        y: ry,
                        w: card_w,
                        h: card_h,
                    };
                    let selected = theme.key == t.key;
                    let visible = card_rect.bottom() >= 0.0 && card_rect.y <= h;
                    if visible {
                        let card_bg = with_alpha(t.bg, 0.98);
                        let stroke = if selected {
                            Role::Accent.at(&theme, 0.95)
                        } else if hovered(&card_rect) {
                            Role::Fg.at(&theme, 0.45)
                        } else {
                            Role::Fg.at(&theme, 0.14)
                        };
                        let sw = if selected {
                            (2.0 * scale).max(2.0)
                        } else {
                            metrics.hairline
                        };
                        kit.panel(card_rect, 7.0 * s, card_bg, stroke, sw);

                        // Foreground and accent dots
                        let dot_s = 8.0 * s;
                        kit.panel(
                            Rect {
                                x: rx + 10.0 * s,
                                y: ry + (card_h - dot_s) * 0.5,
                                w: dot_s,
                                h: dot_s,
                            },
                            dot_s * 0.5,
                            t.fg,
                            0,
                            0.0,
                        );
                        kit.panel(
                            Rect {
                                x: rx + 21.0 * s,
                                y: ry + (card_h - dot_s) * 0.5,
                                w: dot_s,
                                h: dot_s,
                            },
                            dot_s * 0.5,
                            t.accent,
                            0,
                            0.0,
                        );
                        let name_x = rx + 35.0 * s;
                        let name_y = ry + (card_h - card_th) * 0.5 + card_base;
                        kit.text(t.name, [name_x, name_y], 10.5, WEIGHT_SEMIBOLD, t.fg);
                    }
                    if card_rect.right() > sidebar_w && card_rect.y < h && card_rect.bottom() > 0.0 {
                        self.hits.push(HitTarget {
                            rect: card_rect,
                            action: HitAction::SetField(
                                Field::Theme,
                                Value::Text(t.key.to_owned()),
                            ),
                        });
                    }
                }
                let total_rows = THEMES.len().div_ceil(cols);
                cur_y += (total_rows as f64) * (card_h + card_gap) + 12.0 * s;
                let _ = row_top;
                continue;
            }

            // Compute control layout first to determine row height cleanly
            let mut row_h = (lbl_h + sub_h + 18.0 * s).max(46.0 * s);
            let ctrl_top = cur_y + 8.0 * s;

            let label_block = |kit: &mut Kit<'_>, top: f64| {
                kit.text(
                    field.label(),
                    [content_x, top + 8.0 * s + lbl_base],
                    12.5,
                    WEIGHT_SEMIBOLD,
                    Role::Fg.at(&theme, 0.94),
                );
                let note = if field == Field::InputDock {
                    "GPU command dock above terminal feed"
                } else if field == Field::ShellCommand {
                    "default shell for new tabs"
                } else {
                    field.sublabel()
                };
                kit.text(
                    note,
                    [content_x, top + 10.0 * s + lbl_h + sub_base],
                    10.5,
                    WEIGHT_REGULAR,
                    Role::Dim.at(&theme, 0.78),
                );
            };

            match control {
                Control::Toggle => {
                    let on = value.as_bool().unwrap_or(false);
                    let pill_w = 42.0 * s;
                    let pill_h = 22.0 * s;
                    let pill_rect = Rect {
                        x: content_right - pill_w,
                        y: cur_y + (row_h - pill_h) * 0.5,
                        w: pill_w,
                        h: pill_h,
                    };
                    if cur_y + row_h >= 0.0 && cur_y <= h {
                        label_block(&mut kit, cur_y);
                        let bg = if on {
                            Role::Accent.at(&theme, 0.88)
                        } else {
                            Role::Fg.at(&theme, 0.14)
                        };
                        kit.panel(
                            pill_rect,
                            pill_h * 0.5,
                            bg,
                            Role::Fg.at(&theme, 0.2),
                            metrics.hairline,
                        );
                        let knob = 16.0 * s;
                        let kx = if on {
                            pill_rect.right() - knob - 3.0 * s
                        } else {
                            pill_rect.x + 3.0 * s
                        };
                        kit.panel(
                            Rect {
                                x: kx,
                                y: pill_rect.y + 3.0 * s,
                                w: knob,
                                h: knob,
                            },
                            knob * 0.5,
                            theme.fg,
                            0,
                            0.0,
                        );
                        self.hits.push(HitTarget {
                            rect: pill_rect,
                            action: HitAction::SetField(field, Value::Bool(!on)),
                        });
                    }
                }
                Control::Slider => {
                    let (min, max, _) = range(field);
                    let cur_num = value
                        .as_float()
                        .unwrap_or_else(|| value.as_int().unwrap_or(0) as f64);
                    let frac = if (max - min).abs() > f64::EPSILON {
                        ((cur_num - min) / (max - min)).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    let val_str = format_value(field, &value);
                    let track_w = (ctrl_max_w - 86.0 * s).max(100.0);
                    let track_h = 6.0 * s;
                    let track_rect = Rect {
                        x: ctrl_x,
                        y: cur_y + (row_h - track_h) * 0.5,
                        w: track_w,
                        h: track_h,
                    };
                    let hit_rect = Rect {
                        x: track_rect.x - 6.0 * s,
                        y: cur_y + 6.0 * s,
                        w: track_w + 12.0 * s,
                        h: row_h - 12.0 * s,
                    };
                    if cur_y + row_h >= 0.0 && cur_y <= h {
                        label_block(&mut kit, cur_y);
                        kit.panel(
                            track_rect,
                            track_h * 0.5,
                            Role::Fg.at(&theme, 0.14),
                            0,
                            0.0,
                        );
                        kit.panel(
                            Rect {
                                w: (track_w * frac).max(track_h),
                                ..track_rect
                            },
                            track_h * 0.5,
                            Role::Accent.at(&theme, 0.90),
                            0,
                            0.0,
                        );
                        let knob = 14.0 * s;
                        kit.panel(
                            Rect {
                                x: track_rect.x + track_w * frac - knob * 0.5,
                                y: cur_y + (row_h - knob) * 0.5,
                                w: knob,
                                h: knob,
                            },
                            knob * 0.5,
                            theme.fg,
                            Role::Accent.at(&theme, 0.8),
                            metrics.hairline,
                        );
                        let vw = kit.text_width(&val_str, 11.0, WEIGHT_SEMIBOLD);
                        kit.text(
                            &val_str,
                            [
                                content_right - vw,
                                cur_y + (row_h - chip_h) * 0.5 + chip_base,
                            ],
                            11.0,
                            WEIGHT_SEMIBOLD,
                            Role::Fg.at(&theme, 0.85),
                        );
                        self.hits.push(HitTarget {
                            rect: hit_rect,
                            action: HitAction::DragSlider {
                                field,
                                track: track_rect,
                            },
                        });
                    }
                }
                Control::Stepper => {
                    let cur_num = value.as_float().unwrap_or(0.0);
                    let prev_val = nudge_stepper_value(field, cur_num, -1);
                    let next_val = nudge_stepper_value(field, cur_num, 1);
                    let val_str = format_value(field, &value);
                    let btn_w = 26.0 * s;
                    let btn_h = 24.0 * s;
                    let cy = cur_y + (row_h - btn_h) * 0.5;
                    let plus_rect = Rect {
                        x: content_right - btn_w,
                        y: cy,
                        w: btn_w,
                        h: btn_h,
                    };
                    let val_w = kit.text_width(&val_str, 11.5, WEIGHT_SEMIBOLD).max(46.0 * s);
                    let minus_rect = Rect {
                        x: plus_rect.x - val_w - 16.0 * s - btn_w,
                        y: cy,
                        w: btn_w,
                        h: btn_h,
                    };
                    if cur_y + row_h >= 0.0 && cur_y <= h {
                        label_block(&mut kit, cur_y);
                        for (rect, sym, next_num) in [
                            (minus_rect, "-", prev_val),
                            (plus_rect, "+", next_val),
                        ] {
                            let bg = if hovered(&rect) {
                                Role::Fg.at(&theme, 0.14)
                            } else {
                                Role::Fg.at(&theme, 0.07)
                            };
                            kit.panel(
                                rect,
                                5.0 * s,
                                bg,
                                Role::Fg.at(&theme, 0.18),
                                metrics.hairline,
                            );
                            let sw = kit.text_width(sym, 12.0, WEIGHT_SEMIBOLD);
                            kit.text(
                                sym,
                                [
                                    rect.x + (rect.w - sw) * 0.5,
                                    rect.y + (rect.h - chip_h) * 0.5 + chip_base,
                                ],
                                12.0,
                                WEIGHT_SEMIBOLD,
                                Role::Fg.at(&theme, 0.92),
                            );
                            self.hits.push(HitTarget {
                                rect,
                                action: HitAction::SetField(field, Value::Float(next_num)),
                            });
                        }
                        let actual_vw = kit.text_width(&val_str, 11.5, WEIGHT_SEMIBOLD);
                        let mid_x = minus_rect.right()
                            + ((plus_rect.x - minus_rect.right()) - actual_vw) * 0.5;
                        kit.text(
                            &val_str,
                            [mid_x, cy + (btn_h - chip_h) * 0.5 + chip_base],
                            11.5,
                            WEIGHT_SEMIBOLD,
                            Role::Fg.at(&theme, 0.92),
                        );
                    }
                }
                Control::Chips | Control::Picker | Control::Text => {
                    let options: Vec<(String, Value, bool)> = match control {
                        Control::Chips => choices(field)
                            .into_iter()
                            .map(|(lbl, v)| {
                                let active = v == value;
                                (lbl.to_owned(), v, active)
                            })
                            .collect(),
                        Control::Picker => {
                            let cur_font = value.as_text().unwrap_or_default().trim();
                            let mut items = vec![(
                                "Default".to_owned(),
                                Value::Text(String::new()),
                                cur_font.is_empty(),
                            )];
                            for fam in &self.mono_families {
                                items.push((
                                    fam.clone(),
                                    Value::Text(fam.clone()),
                                    cur_font.eq_ignore_ascii_case(fam),
                                ));
                            }
                            items
                        }
                        Control::Text if field == Field::ShellCommand => {
                            let cur_cmd = value.as_text().unwrap_or_default().trim();
                            let mut items = vec![(
                                "Auto".to_owned(),
                                Value::Text(String::new()),
                                cur_cmd.is_empty(),
                            )];
                            for prof in available_windows_shells() {
                                let active = !cur_cmd.is_empty()
                                    && cur_cmd.eq_ignore_ascii_case(&prof.command);
                                items.push((
                                    prof.label.to_owned(),
                                    Value::Text(prof.command),
                                    active,
                                ));
                            }
                            items
                        }
                        _ => Vec::new(),
                    };

                    if !options.is_empty() {
                        // Wrap chips cleanly within ctrl_max_w
                        let mut cx = ctrl_x;
                        let mut cy = ctrl_top;
                        let mut max_bottom = cy + chip_h_px;
                        let mut placed = Vec::with_capacity(options.len());
                        for (lbl, val, active) in options {
                            let tw = kit.text_width(&lbl, 11.0, WEIGHT_SEMIBOLD);
                            let cw = (tw + chip_pad_x * 2.0).min(ctrl_max_w);
                            if cx > ctrl_x && cx + cw > content_right {
                                cx = ctrl_x;
                                cy += chip_h_px + chip_gap;
                            }
                            let rect = Rect {
                                x: cx,
                                y: cy,
                                w: cw,
                                h: chip_h_px,
                            };
                            max_bottom = max_bottom.max(rect.bottom());
                            placed.push((lbl, val, active, rect, tw));
                            cx += cw + chip_gap;
                        }
                        row_h = row_h.max((max_bottom - cur_y) + 10.0 * s);
                        if cur_y + row_h >= 0.0 && cur_y <= h {
                            label_block(&mut kit, cur_y);
                            for (lbl, val, active, rect, tw) in placed {
                                if rect.bottom() < 0.0 || rect.y > h {
                                    continue;
                                }
                                let bg = if active {
                                    Role::Accent.at(&theme, 0.22)
                                } else if hovered(&rect) {
                                    Role::Fg.at(&theme, 0.12)
                                } else {
                                    Role::Fg.at(&theme, 0.06)
                                };
                                let stroke = if active {
                                    Role::Accent.at(&theme, 0.72)
                                } else {
                                    Role::Fg.at(&theme, 0.16)
                                };
                                kit.panel(rect, 5.0 * s, bg, stroke, metrics.hairline);
                                let tx = rect.x + (rect.w - tw).max(0.0) * 0.5;
                                let ty = rect.y + (rect.h - chip_h) * 0.5 + chip_base;
                                let tc = if active {
                                    Role::Accent.at(&theme, 0.98)
                                } else {
                                    Role::Fg.at(&theme, 0.88)
                                };
                                kit.text(&lbl, [tx, ty], 11.0, WEIGHT_SEMIBOLD, tc);
                                self.hits.push(HitTarget {
                                    rect,
                                    action: HitAction::SetField(field, val),
                                });
                            }
                        }
                    } else {
                        // Free text setting edited via settings.toml
                        let display = format_value(field, &value);
                        let btn_lbl = "Edit settings.toml";
                        let bw = kit.text_width(btn_lbl, 11.0, WEIGHT_SEMIBOLD) + 20.0 * s;
                        let btn_rect = Rect {
                            x: content_right - bw,
                            y: cur_y + (row_h - chip_h_px) * 0.5,
                            w: bw,
                            h: chip_h_px,
                        };
                        if cur_y + row_h >= 0.0 && cur_y <= h {
                            label_block(&mut kit, cur_y);
                            let dw = kit.text_width(&display, 11.0, WEIGHT_REGULAR);
                            kit.text(
                                &display,
                                [
                                    (btn_rect.x - dw - 12.0 * s).max(ctrl_x),
                                    btn_rect.y + (btn_rect.h - chip_h) * 0.5 + chip_base,
                                ],
                                11.0,
                                WEIGHT_REGULAR,
                                Role::Dim.at(&theme, 0.9),
                            );
                            let bg = if hovered(&btn_rect) {
                                Role::Fg.at(&theme, 0.14)
                            } else {
                                Role::Fg.at(&theme, 0.07)
                            };
                            kit.panel(
                                btn_rect,
                                5.0 * s,
                                bg,
                                Role::Fg.at(&theme, 0.18),
                                metrics.hairline,
                            );
                            kit.text(
                                btn_lbl,
                                [
                                    btn_rect.x + 10.0 * s,
                                    btn_rect.y + (btn_rect.h - chip_h) * 0.5 + chip_base,
                                ],
                                11.0,
                                WEIGHT_SEMIBOLD,
                                Role::Fg.at(&theme, 0.9),
                            );
                            self.hits.push(HitTarget {
                                rect: btn_rect,
                                action: HitAction::OpenToml,
                            });
                        }
                    }
                }
                Control::Cards => {}
            }

            cur_y += row_h;
            if cur_y >= 0.0 && cur_y <= h {
                kit.segment(
                    content_x,
                    cur_y,
                    content_right,
                    cur_y,
                    Role::Fg.at(&theme, 0.07),
                );
            }
            cur_y += 6.0 * s;
        }

        drop(kit);
        drop(atlas);

        self.content_height = (cur_y + self.scroll_y) + 20.0 * s;
        let max_scroll = self.max_scroll();
        if self.scroll_y > max_scroll {
            self.scroll_y = max_scroll;
        }

        // Scrollbar thumb when scrollable
        if self.content_height > h + 1.0 {
            let track_h = (h - 16.0 * s).max(20.0);
            let thumb_h = ((h / self.content_height) * track_h).max(28.0 * s);
            let travel = (track_h - thumb_h).max(0.0);
            let thumb_y = 8.0 * s
                + if max_scroll > 0.0 {
                    (self.scroll_y / max_scroll) * travel
                } else {
                    0.0
                };
            let sb_w = (4.0 * s).max(4.0);
            self.draw_list.shapes.push(ShapeInstance {
                origin: [(w - sb_w - 6.0 * s) as f32, thumb_y as f32],
                size: [sb_w as f32, thumb_h as f32],
                radius: (sb_w * 0.5) as f32,
                stroke_w: 0.0,
                fill: Role::Fg.at(&theme, 0.25),
                stroke_col: 0,
                birth_ms: 0,
                anim: 0,
                square_corners: 0,
            });
        }
    }

    fn render(&mut self, vsync: bool) -> bool {
        if self.width == 0 || self.height == 0 {
            self.dirty = false;
            return false;
        }

        self.build_ui();
        let slot = self.frame_index % FRAMES_IN_FLIGHT;
        self.generation = self.generation.wrapping_add(1).max(1);
        let frame_gen = self.generation;

        {
            let mut atlas = self.atlas_handle.atlas.borrow_mut();
            let uploads = atlas.take_uploads();
            let colour_uploads = atlas.take_colour_uploads();
            let needs_clear = self.atlas_handle.take_clear();
            if needs_clear {
                clear_atlas(&self.ctx.gpu, &self.text.atlas_texture);
                if let Some(page) = self.atlas_handle.colour() {
                    clear_colour_page(&self.ctx.gpu, &page);
                }
            }
            if !uploads.is_empty() {
                self.text
                    .upload_atlas_for_slot(&self.ctx.gpu, slot, &uploads);
            }
            if !colour_uploads.is_empty() {
                let size = atlas.colour_page_size();
                let page = self.atlas_handle.colour_or_open(&self.ctx.gpu, size);
                if page.is_some() && self.text.colour_texture.is_none() {
                    self.text.set_colour_texture(page);
                }
                self.text
                    .upload_colour_for_slot(&self.ctx.gpu, slot, &colour_uploads);
            }
            let _ = self.text.sync_glyph_table_for_slot(&self.ctx.gpu, slot, &atlas);
        }

        let _ = self
            .text
            .sync_top_shapes(&self.ctx.gpu, slot, &self.draw_list.shapes, frame_gen);
        let _ = self
            .text
            .sync_top_glyphs(&self.ctx.gpu, slot, &self.draw_list.glyphs, frame_gen);

        let Some(drawable) = self.surface.drawable(vsync) else {
            self.dirty = false;
            return false;
        };

        let store = mt_gpu::settings_store::shared();
        let theme = self.settings_theme(&store.borrow());
        let bg = [
            srgb_to_linear((theme.bg >> 24) as u8) as f32,
            srgb_to_linear((theme.bg >> 16) as u8) as f32,
            srgb_to_linear((theme.bg >> 8) as u8) as f32,
            1.0f32,
        ];

        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: drawable.width as f32,
            Height: drawable.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let scissor = windows::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: drawable.width as i32,
            bottom: drawable.height as i32,
        };
        let ctx = &self.ctx.gpu.context;
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(drawable.rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[viewport]));
            ctx.RSSetScissorRects(Some(&[scissor]));
            ctx.RSSetState(&self.ctx.gpu.rasterizer);
            ctx.OMSetDepthStencilState(&self.ctx.gpu.depth_stencil, 0);
            ctx.ClearRenderTargetView(&drawable.rtv, &bg);
        }

        let vp = [f64::from(drawable.width), f64::from(drawable.height)];
        let time_ms = ((current_time() * 1000.0) as u64 & 0xFFFF_FFFF) as u32;
        if !self.draw_list.shapes.is_empty() {
            let su = ShapeUniforms::new([vp[0] as f32, vp[1] as f32], time_ms);
            self.text
                .encode_top_shapes(ctx, slot, &su, self.ctx.tiles.blue_noise());
        }
        if !self.draw_list.glyphs.is_empty() {
            let ui = UiTextUniforms::new(vp, GAMMA_BOOST, time_ms);
            self.text
                .encode_top_ui_text(ctx, slot, self.draw_list.glyphs.len(), &ui);
        }

        unsafe { ctx.OMSetRenderTargets(None, None) };
        let mut presented = false;
        if let Some(sc) = &drawable.swap_chain {
            presented = unsafe { sc.Present(drawable.sync_interval, DXGI_PRESENT(0)) }.is_ok();
        }
        self.frame_index = self.frame_index.wrapping_add(1);
        self.dirty = false;
        presented
    }

    fn point_from_lparam(lparam: LPARAM) -> (f64, f64) {
        let raw = lparam.0 as isize;
        let x = (raw as i16) as i32;
        let y = ((raw >> 16) as i16) as i32;
        (f64::from(x), f64::from(y))
    }

    fn hit_index_at(&self, x: f64, y: f64) -> Option<usize> {
        self.hits
            .iter()
            .rposition(|h| x >= h.rect.x && x <= h.rect.right() && y >= h.rect.y && y <= h.rect.bottom())
    }

    fn hit_at(&self, x: f64, y: f64) -> Option<HitAction> {
        self.hit_index_at(x, y)
            .map(|idx| self.hits[idx].action.clone())
    }

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                let _ = unsafe { ValidateRect(Some(self.hwnd), None) };
                self.dirty = true;
                Some(LRESULT(0))
            }
            WM_SIZE => {
                if wparam.0 != 1 {
                    let w = (lparam.0 & 0xFFFF) as u32;
                    let h = ((lparam.0 >> 16) & 0xFFFF) as u32;
                    self.width = w;
                    self.height = h;
                    if w > 0 && h > 0 {
                        let _ = self.surface.resize(&self.ctx.gpu, w, h);
                        self.clamp_scroll();
                        self.dirty = true;
                    }
                }
                Some(LRESULT(0))
            }
            WM_ENTERSIZEMOVE => {
                self.in_size_move = true;
                unsafe { SetTimer(Some(self.hwnd), SIZEMOVE_TIMER_ID, 16, None) };
                Some(LRESULT(0))
            }
            WM_EXITSIZEMOVE => {
                self.in_size_move = false;
                let _ = unsafe { KillTimer(Some(self.hwnd), SIZEMOVE_TIMER_ID) };
                self.dirty = true;
                Some(LRESULT(0))
            }
            WM_TIMER => {
                if wparam.0 == SIZEMOVE_TIMER_ID {
                    if self.dirty {
                        let _ = self.render(true);
                    }
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_DPICHANGED => {
                let dpi = ((wparam.0 >> 16) & 0xFFFF) as u32;
                if dpi > 0 {
                    self.rebuild_atlas_for_scale(f64::from(dpi) / 96.0);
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
                self.dirty = true;
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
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
                if let Some(drag) = self.slider_drag {
                    self.hover_pos = Some([x, y]);
                    self.apply_slider_at(drag, x);
                    return Some(LRESULT(0));
                }
                let next_hover = self.hit_index_at(x, y);
                if next_hover != self.hover_index {
                    self.hover_index = next_hover;
                    self.hover_pos = Some([x, y]);
                    self.dirty = true;
                }
                Some(LRESULT(0))
            }
            WM_MOUSELEAVE_MSG => {
                self.tracking_mouse = false;
                let had_hover = self.hover_index.take().is_some();
                let had_pos = self.hover_pos.take().is_some();
                if had_hover || had_pos {
                    self.dirty = true;
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let (x, y) = Self::point_from_lparam(lparam);
                self.hover_pos = Some([x, y]);
                self.hover_index = self.hit_index_at(x, y);
                if let Some(action) = self.hit_at(x, y) {
                    match action {
                        HitAction::SelectSection(section) => {
                            if self.active_section != section {
                                self.active_section = section;
                                self.scroll_y = 0.0;
                                self.hover_index = None;
                                self.dirty = true;
                            }
                        }
                        HitAction::OpenToml => self.open_settings_toml(),
                        HitAction::ResetAll => {
                            mt_gpu::settings_store::shared().borrow_mut().reset_all();
                            self.dirty = true;
                            self.notify_owner();
                        }
                        HitAction::SetField(field, value) => {
                            let changed = mt_gpu::settings_store::shared()
                                .borrow_mut()
                                .set(field, &value);
                            if changed {
                                self.dirty = true;
                                self.notify_owner();
                            }
                        }
                        HitAction::DragSlider { field, track } => {
                            let drag = ActiveSliderDrag { field, track };
                            self.slider_drag = Some(drag);
                            unsafe { SetCapture(self.hwnd) };
                            self.apply_slider_at(drag, x);
                        }
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONUP | WM_CAPTURECHANGED => {
                if self.slider_drag.take().is_some() {
                    let _ = unsafe { ReleaseCapture() };
                }
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let step = -f64::from(delta) / f64::from(WHEEL_DELTA) * 48.0 * self.scale;
                let prev = self.scroll_y;
                self.scroll_y += step;
                self.clamp_scroll();
                if (self.scroll_y - prev).abs() > 0.1 {
                    self.dirty = true;
                }
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 as u32 & 0xFFFF) == 1 {
                    let id = if self.hover_index.is_some() || self.slider_drag.is_some() {
                        IDC_HAND
                    } else {
                        IDC_ARROW
                    };
                    if let Ok(cursor) = unsafe { LoadCursorW(None, id) } {
                        unsafe { SetCursor(Some(cursor)) };
                    }
                    Some(LRESULT(1))
                } else {
                    None
                }
            }
            WM_KEYDOWN => {
                let vk = (wparam.0 & 0xFFFF) as u16;
                if vk == VK_ESCAPE.0 {
                    let _ = unsafe { DestroyWindow(self.hwnd) };
                    return Some(LRESULT(0));
                }
                None
            }
            WM_DESTROY => {
                if self.in_size_move {
                    let _ = unsafe { KillTimer(Some(self.hwnd), SIZEMOVE_TIMER_ID) };
                }
                unsafe { SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0) };
                SETTINGS_WIN.with(|slot| *slot.borrow_mut() = None);
                Some(LRESULT(0))
            }
            _ => None,
        }
    }
}

unsafe extern "system" fn settings_wnd_proc(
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
    if msg == WM_NCDESTROY {
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut SettingsWindow;
    if !ptr.is_null() {
        let win = unsafe { &mut *ptr };
        if let Some(res) = win.handle_message(msg, wparam, lparam) {
            return res;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
