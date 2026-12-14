//! Native Windows toast notifications via `Shell_NotifyIconW` (`NIF_INFO`).

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};

pub struct WinNotifier {
    hwnd: HWND,
    callback_msg: u32,
    added: bool,
}

impl WinNotifier {
    pub fn new(hwnd: HWND, callback_msg: u32) -> Self {
        Self {
            hwnd,
            callback_msg,
            added: false,
        }
    }

    pub fn show(&mut self, title: &str, body: &str) {
        if !self.added {
            let icon = unsafe { GetModuleHandleW(None) }
                .ok()
                .map(|h| super::load_app_icon(h, true))
                .unwrap_or_default();
            let mut add_data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
                uCallbackMessage: self.callback_msg,
                hIcon: icon,
                ..Default::default()
            };
            copy_utf16_nul("Metalterm", &mut add_data.szTip);
            self.added = unsafe { Shell_NotifyIconW(NIM_ADD, &add_data) }.as_bool();
            if !self.added {
                return;
            }
        }

        let mut mod_data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO,
            ..Default::default()
        };
        let clean_title = if title.trim().is_empty() {
            "Metalterm"
        } else {
            title.trim()
        };
        let clean_body = if body.trim().is_empty() {
            "Command finished"
        } else {
            body.trim()
        };
        copy_utf16_nul(clean_title, &mut mod_data.szInfoTitle);
        copy_utf16_nul(clean_body, &mut mod_data.szInfo);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &mod_data);
        }
    }
}

impl Drop for WinNotifier {
    fn drop(&mut self) {
        if self.added {
            let data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            }
        }
    }
}

fn copy_utf16_nul(text: &str, dest: &mut [u16]) {
    if dest.is_empty() {
        return;
    }
    let limit = dest.len() - 1;
    let mut written = 0usize;
    for unit in text.encode_utf16() {
        if written >= limit {
            break;
        }
        // Avoid leaving an unpaired high surrogate at the end when truncating.
        if (0xD800..=0xDBFF).contains(&unit) && written + 1 >= limit {
            break;
        }
        dest[written] = unit;
        written += 1;
    }
    dest[written] = 0;
}
