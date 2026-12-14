//! Win32 virtual-key translation, shortcuts, and terminal key encoding.

use mt_gpu::Renderer;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, VK_ADD, VK_BACK, VK_CLEAR, VK_CONTROL,
    VK_DECIMAL, VK_DELETE, VK_DIVIDE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4,
    VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_F11, VK_F12, VK_F13, VK_F14, VK_F15, VK_F16,
    VK_F17, VK_F18, VK_F19, VK_F20, VK_HOME, VK_INSERT, VK_LCONTROL, VK_LEFT, VK_LMENU, VK_LWIN,
    VK_MENU, VK_MULTIPLY, VK_NEXT, VK_NUMPAD0, VK_NUMPAD1, VK_NUMPAD2, VK_NUMPAD3, VK_NUMPAD4,
    VK_NUMPAD5, VK_NUMPAD6, VK_NUMPAD7, VK_NUMPAD8, VK_NUMPAD9, VK_OEM_1, VK_OEM_2, VK_OEM_3,
    VK_OEM_4, VK_OEM_5, VK_OEM_6, VK_OEM_7, VK_OEM_COMMA, VK_OEM_MINUS, VK_OEM_PERIOD,
    VK_OEM_PLUS, VK_PRIOR, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RWIN, VK_SHIFT,
    VK_SPACE, VK_SUBTRACT, VK_TAB, VK_UP,
};

use super::panes::NavDirection;
use crate::keys::{self, KeyboardContext, KeyboardProtocol, Modifiers, vk as mac_vk};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppShortcut {
    Copy,
    Paste,
    Palette,
    Find,
    Settings,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    NewTab,
    NewWindow,
    CloseTab,
    NextTab,
    PrevTab,
    ShowAllTabs,
    SplitRight,
    SplitDown,
    TogglePaneZoom,
    FocusPane(NavDirection),
    ResizePane(NavDirection),
    EqualizePanes,
    NextPane,
    PrevPane,
    SelectTab(usize),
    ClearScreen,
    ToggleInputDock,
}

pub fn current_modifiers() -> Modifiers {
    let down = |vk: u16| unsafe { GetKeyState(i32::from(vk)) < 0 };
    let shift = down(VK_SHIFT.0);
    let win = down(VK_LWIN.0) || down(VK_RWIN.0);

    let ralt = down(VK_RMENU.0);
    let lctrl = down(VK_LCONTROL.0);
    let rctrl = down(VK_RCONTROL.0);
    let lalt = down(VK_LMENU.0);

    // Windows synthesizes LControl + RMenu together for AltGr on international layouts.
    let alt_gr = ralt && lctrl && !lalt && !rctrl;
    let (control, option) = if alt_gr {
        (false, false)
    } else {
        (down(VK_CONTROL.0), down(VK_MENU.0))
    };

    Modifiers {
        control,
        option,
        shift,
        command: win,
    }
}

pub fn is_text_deletion_vk(vk: u16) -> bool {
    vk == VK_BACK.0 || vk == VK_DELETE.0
}

pub fn overlay_key_from_vk(vk: u16) -> Option<mt_gpu::Key> {
    Some(match vk {
        x if x == VK_UP.0 => mt_gpu::Key::Up,
        x if x == VK_DOWN.0 => mt_gpu::Key::Down,
        x if x == VK_LEFT.0 => mt_gpu::Key::Left,
        x if x == VK_RIGHT.0 => mt_gpu::Key::Right,
        x if x == VK_RETURN.0 => mt_gpu::Key::Enter,
        x if x == VK_ESCAPE.0 => mt_gpu::Key::Escape,
        x if x == VK_TAB.0 => mt_gpu::Key::Tab,
        x if x == VK_BACK.0 => mt_gpu::Key::Backspace,
        x if x == VK_HOME.0 => mt_gpu::Key::Home,
        x if x == VK_END.0 => mt_gpu::Key::End,
        _ => return None,
    })
}

pub fn overlay_mods(mods: Modifiers) -> mt_gpu::Mods {
    mt_gpu::Mods {
        command: mods.control,
        shift: mods.shift,
        control: mods.control,
        option: mods.option,
    }
}

pub fn match_shortcut(vk: u16, mods: Modifiers) -> Option<AppShortcut> {
    if mods.command {
        return None;
    }
    if !mods.control && mods.option && !mods.shift {
        return match vk {
            x if x == VK_LEFT.0 => Some(AppShortcut::FocusPane(NavDirection::Left)),
            x if x == VK_RIGHT.0 => Some(AppShortcut::FocusPane(NavDirection::Right)),
            x if x == VK_UP.0 => Some(AppShortcut::FocusPane(NavDirection::Up)),
            x if x == VK_DOWN.0 => Some(AppShortcut::FocusPane(NavDirection::Down)),
            _ => None,
        };
    }
    if !mods.control && mods.option && mods.shift {
        return match vk {
            0x44 => Some(AppShortcut::SplitRight),
            x if x == VK_OEM_PLUS.0 || x == VK_ADD.0 => Some(AppShortcut::SplitRight),
            x if x == VK_OEM_MINUS.0 || x == VK_SUBTRACT.0 => Some(AppShortcut::SplitDown),
            _ => None,
        };
    }
    if mods.control && mods.option && mods.shift {
        return match vk {
            x if x == VK_LEFT.0 => Some(AppShortcut::ResizePane(NavDirection::Left)),
            x if x == VK_RIGHT.0 => Some(AppShortcut::ResizePane(NavDirection::Right)),
            x if x == VK_UP.0 => Some(AppShortcut::ResizePane(NavDirection::Up)),
            x if x == VK_DOWN.0 => Some(AppShortcut::ResizePane(NavDirection::Down)),
            0x30 => Some(AppShortcut::EqualizePanes),
            x if x == VK_NUMPAD0.0 => Some(AppShortcut::EqualizePanes),
            _ => None,
        };
    }
    if mods.control && mods.option && !mods.shift {
        return match vk {
            x if x == VK_OEM_6.0 => Some(AppShortcut::NextPane),
            x if x == VK_OEM_4.0 => Some(AppShortcut::PrevPane),
            _ => None,
        };
    }
    if !mods.control || mods.option {
        return None;
    }
    if mods.shift {
        return match vk {
            0x41 => Some(AppShortcut::ShowAllTabs),   // A
            0x43 => Some(AppShortcut::Copy),        // C
            0x44 => Some(AppShortcut::SplitRight),  // D
            0x45 => Some(AppShortcut::SplitDown),   // E
            0x46 => Some(AppShortcut::Find),        // F
            0x49 => Some(AppShortcut::ToggleInputDock), // I
            0x4B => Some(AppShortcut::ClearScreen), // K
            0x4E => Some(AppShortcut::NewWindow),   // N
            0x50 => Some(AppShortcut::Palette),     // P
            0x54 => Some(AppShortcut::NewTab),      // T
            0x56 => Some(AppShortcut::Paste),       // V
            0x57 => Some(AppShortcut::CloseTab),    // W
            x if x == VK_RETURN.0 => Some(AppShortcut::TogglePaneZoom),
            x if x == VK_TAB.0 => Some(AppShortcut::PrevTab),
            x if x == VK_OEM_PLUS.0 || x == VK_ADD.0 => Some(AppShortcut::ZoomIn),
            _ => None,
        };
    }
    match vk {
        x if x == VK_OEM_COMMA.0 => Some(AppShortcut::Settings),
        x if x == VK_OEM_PLUS.0 || x == VK_ADD.0 => Some(AppShortcut::ZoomIn),
        x if x == VK_OEM_MINUS.0 || x == VK_SUBTRACT.0 => Some(AppShortcut::ZoomOut),
        0x30 => Some(AppShortcut::ZoomReset),
        x if x == VK_NUMPAD0.0 => Some(AppShortcut::ZoomReset),
        x if (0x31..=0x39).contains(&x) => Some(AppShortcut::SelectTab((x - 0x31) as usize)),
        x if x == VK_TAB.0 => Some(AppShortcut::NextTab),
        _ => None,
    }
}

pub fn win_vk_to_mac_vk(vk: u16, extended: bool) -> Option<u16> {
    Some(match vk {
        0x41 => mac_vk::A,
        0x42 => mac_vk::B,
        0x43 => mac_vk::C,
        0x44 => mac_vk::D,
        0x45 => mac_vk::E,
        0x46 => mac_vk::F,
        0x47 => mac_vk::G,
        0x48 => mac_vk::H,
        0x49 => mac_vk::I,
        0x4A => mac_vk::J,
        0x4B => mac_vk::K,
        0x4C => mac_vk::L,
        0x4D => mac_vk::M,
        0x4E => mac_vk::N,
        0x4F => mac_vk::O,
        0x50 => mac_vk::P,
        0x51 => mac_vk::Q,
        0x52 => mac_vk::R,
        0x53 => mac_vk::S,
        0x54 => mac_vk::T,
        0x55 => mac_vk::U,
        0x56 => mac_vk::V,
        0x57 => mac_vk::W,
        0x58 => mac_vk::X,
        0x59 => mac_vk::Y,
        0x5A => mac_vk::Z,
        0x30 => mac_vk::DIGIT_0,
        0x31 => mac_vk::DIGIT_1,
        0x32 => mac_vk::DIGIT_2,
        0x33 => mac_vk::DIGIT_3,
        0x34 => mac_vk::DIGIT_4,
        0x35 => mac_vk::DIGIT_5,
        0x36 => mac_vk::DIGIT_6,
        0x37 => mac_vk::DIGIT_7,
        0x38 => mac_vk::DIGIT_8,
        0x39 => mac_vk::DIGIT_9,
        x if x == VK_OEM_PLUS.0 => mac_vk::EQUAL,
        x if x == VK_OEM_MINUS.0 => mac_vk::MINUS,
        x if x == VK_OEM_6.0 => mac_vk::BRACKET_RIGHT,
        x if x == VK_OEM_4.0 => mac_vk::BRACKET_LEFT,
        x if x == VK_OEM_7.0 => mac_vk::QUOTE,
        x if x == VK_OEM_1.0 => mac_vk::SEMICOLON,
        x if x == VK_OEM_5.0 => mac_vk::BACKSLASH,
        x if x == VK_OEM_COMMA.0 => mac_vk::COMMA,
        x if x == VK_OEM_2.0 => mac_vk::SLASH,
        x if x == VK_OEM_PERIOD.0 => mac_vk::PERIOD,
        x if x == VK_OEM_3.0 => mac_vk::GRAVE,
        x if x == VK_RETURN.0 => {
            if extended {
                mac_vk::KEYPAD_ENTER
            } else {
                mac_vk::RETURN
            }
        }
        x if x == VK_TAB.0 => mac_vk::TAB,
        x if x == VK_BACK.0 => mac_vk::DELETE,
        x if x == VK_ESCAPE.0 => mac_vk::ESCAPE,
        x if x == VK_INSERT.0 => mac_vk::INSERT,
        x if x == VK_DELETE.0 => mac_vk::FORWARD_DELETE,
        x if x == VK_HOME.0 => mac_vk::HOME,
        x if x == VK_END.0 => mac_vk::END,
        x if x == VK_PRIOR.0 => mac_vk::PAGE_UP,
        x if x == VK_NEXT.0 => mac_vk::PAGE_DOWN,
        x if x == VK_LEFT.0 => mac_vk::LEFT,
        x if x == VK_RIGHT.0 => mac_vk::RIGHT,
        x if x == VK_DOWN.0 => mac_vk::DOWN,
        x if x == VK_UP.0 => mac_vk::UP,
        x if x == VK_DECIMAL.0 => mac_vk::KEYPAD_DECIMAL,
        x if x == VK_MULTIPLY.0 => mac_vk::KEYPAD_MULTIPLY,
        x if x == VK_ADD.0 => mac_vk::KEYPAD_PLUS,
        x if x == VK_CLEAR.0 => mac_vk::KEYPAD_CLEAR,
        x if x == VK_DIVIDE.0 => mac_vk::KEYPAD_DIVIDE,
        x if x == VK_SUBTRACT.0 => mac_vk::KEYPAD_MINUS,
        x if x == VK_NUMPAD0.0 => mac_vk::KEYPAD_0,
        x if x == VK_NUMPAD1.0 => mac_vk::KEYPAD_1,
        x if x == VK_NUMPAD2.0 => mac_vk::KEYPAD_2,
        x if x == VK_NUMPAD3.0 => mac_vk::KEYPAD_3,
        x if x == VK_NUMPAD4.0 => mac_vk::KEYPAD_4,
        x if x == VK_NUMPAD5.0 => mac_vk::KEYPAD_5,
        x if x == VK_NUMPAD6.0 => mac_vk::KEYPAD_6,
        x if x == VK_NUMPAD7.0 => mac_vk::KEYPAD_7,
        x if x == VK_NUMPAD8.0 => mac_vk::KEYPAD_8,
        x if x == VK_NUMPAD9.0 => mac_vk::KEYPAD_9,
        x if x == VK_F1.0 => mac_vk::F1,
        x if x == VK_F2.0 => mac_vk::F2,
        x if x == VK_F3.0 => mac_vk::F3,
        x if x == VK_F4.0 => mac_vk::F4,
        x if x == VK_F5.0 => mac_vk::F5,
        x if x == VK_F6.0 => mac_vk::F6,
        x if x == VK_F7.0 => mac_vk::F7,
        x if x == VK_F8.0 => mac_vk::F8,
        x if x == VK_F9.0 => mac_vk::F9,
        x if x == VK_F10.0 => mac_vk::F10,
        x if x == VK_F11.0 => mac_vk::F11,
        x if x == VK_F12.0 => mac_vk::F12,
        x if x == VK_F13.0 => mac_vk::F13,
        x if x == VK_F14.0 => mac_vk::F14,
        x if x == VK_F15.0 => mac_vk::F15,
        x if x == VK_F16.0 => mac_vk::F16,
        x if x == VK_F17.0 => mac_vk::F17,
        x if x == VK_F18.0 => mac_vk::F18,
        x if x == VK_F19.0 => mac_vk::F19,
        x if x == VK_F20.0 => mac_vk::F20,
        _ => return None,
    })
}

fn unshifted_char_for_vk(vk: u16) -> Option<char> {
    let raw = unsafe { MapVirtualKeyW(u32::from(vk), MAPVK_VK_TO_CHAR) };
    // High bit (0x8000_0000) indicates a dead key; bitmask 0xFFFF holds the UTF-16 code unit.
    let code = raw & 0xFFFF;
    if code == 0 {
        return None;
    }
    char::from_u32(code).map(|c| c.to_ascii_lowercase())
}

/// Encodes a `WM_KEYDOWN`/`WM_SYSKEYDOWN` event when it must be handled directly (editing
/// keys, Ctrl/Alt combinations, or Kitty `REPORT_ALL_AS_ESCAPE`). Plain printable keys
/// return `None` here so `TranslateMessage` + `WM_CHAR` handle keyboard layouts and dead keys.
pub fn encode_win_key(
    vk: u16,
    extended: bool,
    mods: Modifiers,
    renderer: &Renderer,
) -> Option<Vec<u8>> {
    let protocol = renderer.keyboard_protocol();
    let report_all = (protocol.kitty_flags() & keys::kitty::REPORT_ALL_AS_ESCAPE) != 0;

    let mac_code = win_vk_to_mac_vk(vk, extended);
    let is_special = mac_code.is_some_and(keys::is_editing_key);
    let is_chord = mods.control || mods.option;

    if !is_special && !is_chord && !report_all {
        return None;
    }

    let unshifted = unshifted_char_for_vk(vk);
    let chars_owned: String;
    let chars = if vk == VK_SPACE.0 {
        " "
    } else if let Some(ch) = unshifted {
        chars_owned = if mods.shift && ch.is_ascii_alphabetic() {
            ch.to_ascii_uppercase().to_string()
        } else {
            ch.to_string()
        };
        &chars_owned
    } else {
        ""
    };

    let code = mac_code.unwrap_or(0xFFFF);
    let kb_ctx = KeyboardContext {
        protocol: KeyboardProtocol {
            kitty_flags: protocol.kitty_flags(),
            modify_other_keys: protocol.modify_other_keys(),
        },
        layout_uses_ascii_letters: true,
        unshifted_character: unshifted,
    };

    keys::encode_with_keyboard_layout(
        code,
        chars,
        mods,
        renderer.application_cursor(),
        renderer.application_keypad(),
        renderer.newline_mode(),
        kb_ctx,
    )
}
