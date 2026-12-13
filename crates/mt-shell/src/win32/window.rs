//! Win32 window procedure, input/IME routing, mouse/selection, and frame rendering.

use std::rc::Rc;

use mt_core::{Button, MouseEvent, MouseModifiers, settings::BellMode};
use mt_gpu::{
    Cadence, GpuContext, OverlayKind, Present, Renderer, SecondaryClickAction, ShellAction,
    WinCaptionButton, WinPopupItem, WinTabHit, WinTabItem,
};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ScreenToClient, ValidateRect};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::Ime::{
    CANDIDATEFORM, CFS_CANDIDATEPOS, CFS_POINT, COMPOSITIONFORM, GCS_COMPSTR, GCS_RESULTSTR,
    IME_COMPOSITION_STRING, ImmGetCompositionStringW, ImmGetContext, ImmReleaseContext,
    ImmSetCandidateWindow, ImmSetCompositionWindow,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetDoubleClickTime, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect,
    GetWindowLongPtrW, GWLP_USERDATA, HTCAPTION, HTCLIENT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    IDC_ARROW, IDC_HAND, IDC_IBEAM, IsZoomed, KillTimer, LoadCursorW, NCCALCSIZE_PARAMS,
    PostMessageW, PostQuitMessage, SM_CXFRAME, SM_CXPADDEDBORDER, SM_CYFRAME, SW_MAXIMIZE,
    SW_MINIMIZE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER, SetCursor, SetTimer,
    SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, WHEEL_DELTA, WM_APP,
    WM_CAPTURECHANGED, WM_CHAR, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_DROPFILES,
    WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_IME_COMPOSITION, WM_IME_ENDCOMPOSITION,
    WM_IME_STARTCOMPOSITION, WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCCALCSIZE, WM_NCCREATE,
    WM_NCHITTEST, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SETFOCUS, WM_SIZE,
    WM_SYSKEYDOWN, WM_TIMER,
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
const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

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
    hovered_link: bool,
    hovered_settings_button: bool,
    hovered_tab: Option<WinTabHit>,
    hovered_caption: Option<WinCaptionButton>,
    hovered_popup_item: bool,
    tracking_mouse: bool,
    tab_labels: Vec<String>,
    tab_ids: Vec<u64>,
    next_tab_id: u64,
    plus_press_start: Option<f64>,
    plus_menu_opened: bool,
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
        return prof.label.to_owned();
    }
    let leaf = target.rsplit(['/', '\\']).next().unwrap_or(&target);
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
            hovered_link: false,
            hovered_settings_button: false,
            hovered_tab: None,
            hovered_caption: None,
            hovered_popup_item: false,
            tracking_mouse: false,
            tab_labels: vec![shell_display_label(None)],
            tab_ids: vec![1],
            next_tab_id: 2,
            plus_press_start: None,
            plus_menu_opened: false,
            popup_shells: Vec::new(),
            wheel_accum: 0,
            in_size_move: false,
        };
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
                if self.active >= self.tabs.len() {
                    self.active = self.tabs.len() - 1;
                } else if idx < self.active {
                    self.active -= 1;
                }
                self.active_mut()
                    .animate_win_tab_close(idx, closed_title, was_active, now);
            } else {
                idx += 1;
            }
        }

        if let Some(osc52) = self.active_mut().take_clipboard_request() {
            clipboard::write_text(self.hwnd, &osc52);
        }
        if let Some(bell) = self.active_mut().take_bell()
            && bell == BellMode::Audible
        {
            let _ = unsafe { MessageBeep(windows::Win32::UI::WindowsAndMessaging::MB_OK) };
        }
        if self.active_mut().took_setting_change() {
            for i in 0..self.tabs.len() {
                if i != self.active {
                    self.tabs[i].adopt_all_settings();
                }
            }
        }
        self.sync_title();
        self.sync_tabs_chrome(now);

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
        self.active_mut().set_win_tab_hover(None, now);
        self.active_mut().set_win_caption_hover(None, now);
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

    fn new_tab(&mut self, now: f64) {
        self.new_tab_with_shell(None, now);
    }

    fn new_tab_with_shell(&mut self, shell: Option<&str>, now: f64) {
        let Ok(mut renderer) = Renderer::new(Rc::clone(&self.ctx), self.scale) else {
            return;
        };
        let from_rect = self.active().win_tab_rect(self.active);
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        renderer.resize(f64::from(self.width), f64::from(self.height), self.scale);
        renderer.set_win_maximized(unsafe { IsZoomed(self.hwnd) }.as_bool(), now);
        renderer.start_clock(now);
        renderer.start_session_with_shell(shell);
        renderer.pacer.wake_once(now);
        self.tabs.push(renderer);
        self.tab_labels.push(shell_display_label(shell));
        self.tab_ids.push(id);
        self.active = self.tabs.len() - 1;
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

    fn close_tab_at(&mut self, idx: usize, now: f64) {
        if idx >= self.tabs.len() {
            return;
        }
        self.hovered_popup_item = false;
        self.active_mut().close_win_popup(now);
        let closed_title = self.tab_title_at(idx);
        let was_active = idx == self.active;
        self.tabs[idx].close_session();
        if self.tabs.len() == 1 {
            let _ = unsafe { DestroyWindow(self.hwnd) };
            return;
        }
        self.tabs.remove(idx);
        if idx < self.tab_labels.len() {
            self.tab_labels.remove(idx);
        }
        if idx < self.tab_ids.len() {
            self.tab_ids.remove(idx);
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

    fn close_active_tab(&mut self, now: f64) {
        self.close_tab_at(self.active, now);
    }

    fn handle_popup_command(&mut self, id: u32, now: f64) {
        match id {
            CMD_COPY => self.copy_selection(now),
            CMD_PASTE => self.paste_clipboard(now),
            CMD_NEW_TAB => self.new_tab(now),
            CMD_TOGGLE_DOCK => self.toggle_input_dock(now),
            CMD_CLEAR => self.active_mut().clear_screen(now),
            CMD_FIND => self.active_mut().toggle_overlay(OverlayKind::Find, now),
            CMD_PALETTE => self.active_mut().toggle_overlay(OverlayKind::Palette, now),
            CMD_SETTINGS => self.open_settings_window(),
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
            ShellAction::ShowAllTabs => {}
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
                        WinTabHit::Tab(idx) => self.switch_to_tab(idx, now),
                        WinTabHit::Close(idx) => self.close_tab_at(idx, now),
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
        } else if button == Button::Middle && pressed {
            if let Some(WinTabHit::Tab(idx) | WinTabHit::Close(idx)) =
                self.active().win_tab_hit_test([f64::from(x), f64::from(y)])
            {
                self.close_tab_at(idx, now);
                return;
            }
        } else if button == Button::Right && pressed {
            if self.active().win_tab_hit_test([f64::from(x), f64::from(y)]) == Some(WinTabHit::NewTab) {
                self.show_shell_picker_menu(now);
                return;
            }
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

        if self.active().win_popup_open() {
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
            self.hovered_popup_item = self
                .active_mut()
                .win_popup_pointer_move([f64::from(x), f64::from(y)], now);
            return;
        }

        if self.active().overlay_kind() != OverlayKind::None {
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
            self.active_mut()
                .overlay_pointer(Some([f64::from(x), f64::from(y)]), now);
            return;
        }

        let pt = [f64::from(x), f64::from(y)];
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
        if self.active().win_popup_open() {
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

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCCALCSIZE => {
                if wparam.0 != 0 && lparam.0 != 0 {
                    let params = unsafe { &mut *(lparam.0 as *mut NCCALCSIZE_PARAMS) };
                    let dpi = unsafe { GetDpiForWindow(self.hwnd) };
                    let dpi = if dpi == 0 { 96 } else { dpi };
                    let pad = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
                    let fx = unsafe { GetSystemMetricsForDpi(SM_CXFRAME, dpi) } + pad;
                    let fy = unsafe { GetSystemMetricsForDpi(SM_CYFRAME, dpi) } + pad;
                    params.rgrc[0].left += fx;
                    params.rgrc[0].right -= fx;
                    params.rgrc[0].bottom -= fy;
                    if unsafe { IsZoomed(self.hwnd) }.as_bool() {
                        params.rgrc[0].top += fy;
                    }
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_NCHITTEST => {
                let (sx, sy) = Self::point_from_lparam(lparam);
                let mut pt = POINT { x: sx, y: sy };
                let _ = unsafe { ScreenToClient(self.hwnd, &mut pt) };
                let zoomed = unsafe { IsZoomed(self.hwnd) }.as_bool();
                if !zoomed {
                    let edge = (5.0 * self.scale).round() as i32;
                    if pt.y >= 0 && pt.y < edge {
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
                let header_h = self.active().win_header_height();
                if pt.y >= 0 && f64::from(pt.y) < header_h {
                    let c_pt = [f64::from(pt.x), f64::from(pt.y)];
                    if self.active().win_popup_open()
                        || self.active().overlay_kind() != OverlayKind::None
                        || self.active().win_caption_hit_test(c_pt).is_some()
                        || self.active().settings_button_hit_test(c_pt)
                        || self.active().win_tab_hit_test(c_pt).is_some()
                    {
                        return Some(LRESULT(HTCLIENT as isize));
                    }
                    return Some(LRESULT(HTCAPTION as isize));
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
                self.selecting = false;
                self.autoscroll_pos = None;
                self.cancel_plus_press(current_time());
                Some(LRESULT(0))
            }
            WM_SETCURSOR => {
                if (lparam.0 as u32 & 0xFFFF) == 1 {
                    let cursor_id = if self.active().win_popup_open() {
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
                self.sync_title();
                self.sync_tabs_chrome(now);
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                for tab in &mut self.tabs {
                    tab.close_session();
                }
                let _ = unsafe { DestroyWindow(self.hwnd) };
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
) -> Result<HWND, String> {
    let title = HSTRING::from("Metalterm");
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            &title,
            windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW
                | windows::Win32::UI::WindowsAndMessaging::WS_CLIPCHILDREN
                | windows::Win32::UI::WindowsAndMessaging::WS_CLIPSIBLINGS,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            1160,
            760,
            None,
            None,
            Some(hinstance.into()),
            None,
        )
    }
    .map_err(|e| format!("CreateWindowExW: {e}"))?;

    let state = match WindowState::new(hwnd, ctx) {
        Ok(state) => state,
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
    Ok(hwnd)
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
