//! Multi-window workspace persistence (`%LOCALAPPDATA%\metalterm\workspace.state`).

use std::path::PathBuf;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};

use super::panes::SplitAxis;

const MAX_WINDOWS: usize = 8;
const MAX_TABS_PER_WINDOW: usize = 32;
const MAX_PANES_PER_TAB: usize = 16;

#[derive(Clone, Debug, PartialEq)]
pub struct SavedWorkspace {
    pub windows: Vec<SavedWindow>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedWindow {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub maximized: bool,
    pub active_tab: usize,
    pub tabs: Vec<SavedTab>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SavedTab {
    pub label: String,
    pub shell: Option<String>,
    pub custom_title: Option<String>,
    pub color: Option<u32>,
    pub zoomed: bool,
    pub focused_leaf_idx: usize,
    pub tree: SavedNode,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SavedNode {
    Leaf { cwd: Option<String> },
    Split {
        axis: SplitAxis,
        ratio: f64,
        first: Box<SavedNode>,
        second: Box<SavedNode>,
    },
}

pub fn restore_enabled() -> bool {
    mt_gpu::settings_store::shared()
        .borrow()
        .get(mt_core::Field::WindowRestoreWindows)
        .as_bool()
        .unwrap_or(false)
}

fn workspace_state_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("AppData").join("Local"))
        })?;
    Some(base.join("metalterm").join("workspace.state"))
}

pub fn clear_saved_workspace() {
    if let Some(path) = workspace_state_path() {
        let _ = std::fs::remove_file(path);
    }
}

pub fn save_workspace(ws: &SavedWorkspace) {
    let Some(path) = workspace_state_path() else {
        return;
    };
    if ws.windows.is_empty() {
        let _ = std::fs::remove_file(path);
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let body = encode_workspace(ws);
    let tmp = path.with_extension("state.tmp");
    if std::fs::write(&tmp, &body).is_ok() {
        if std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::write(&path, body);
            let _ = std::fs::remove_file(tmp);
        }
    }
}

pub fn load_workspace() -> Option<SavedWorkspace> {
    let path = workspace_state_path()?;
    let raw = std::fs::read_to_string(path).ok()?;
    let mut ws = decode_workspace(&raw)?;
    for win in &mut ws.windows {
        clamp_window_to_monitor(win);
    }
    (!ws.windows.is_empty()).then_some(ws)
}

fn clamp_window_to_monitor(win: &mut SavedWindow) {
    if win.w < 320 {
        win.w = 1160;
    }
    if win.h < 200 {
        win.h = 760;
    }
    let rc = RECT {
        left: win.x,
        top: win.y,
        right: win.x + win.w,
        bottom: win.y + win.h,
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
            win.w = win.w.min(work_w);
            win.h = win.h.min(work_h);
            win.x = win.x.clamp(work.left, work.right - win.w);
            win.y = win.y.clamp(work.top, work.bottom - win.h);
        }
    }
}

fn escape_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b == b'%' || b <= b' ' || b == b'|' {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(b as char);
        }
    }
    out
}

fn unescape_str(s: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(s.len());
    let raw = s.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            if i + 2 >= raw.len() {
                return None;
            }
            let hex = std::str::from_utf8(&raw[i + 1..i + 3]).ok()?;
            let val = u8::from_str_radix(hex, 16).ok()?;
            bytes.push(val);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    String::from_utf8(bytes).ok()
}

fn encode_opt(opt: Option<&str>) -> String {
    match opt {
        Some(s) if !s.is_empty() => format!("={}", escape_str(s)),
        _ => "-".to_owned(),
    }
}

fn decode_opt(tok: &str) -> Option<Option<String>> {
    if tok == "-" {
        Some(None)
    } else if let Some(rest) = tok.strip_prefix('=') {
        let decoded = unescape_str(rest)?;
        Some((!decoded.is_empty()).then_some(decoded))
    } else {
        None
    }
}

fn encode_workspace(ws: &SavedWorkspace) -> String {
    use std::fmt::Write;
    let mut out = String::from("V1\n");
    for win in ws.windows.iter().take(MAX_WINDOWS) {
        let _ = writeln!(
            out,
            "W {} {} {} {} {} {}",
            win.x, win.y, win.w, win.h, win.maximized, win.active_tab
        );
        for tab in win.tabs.iter().take(MAX_TABS_PER_WINDOW) {
            let color_tok = tab
                .color
                .map_or_else(|| "-".to_owned(), |c| format!("{c:08X}"));
            let _ = writeln!(
                out,
                "T {} {} {} {} {} {}",
                escape_str(&tab.label),
                encode_opt(tab.shell.as_deref()),
                encode_opt(tab.custom_title.as_deref()),
                color_tok,
                tab.zoomed,
                tab.focused_leaf_idx,
            );
            let mut count = 0usize;
            encode_node(&tab.tree, &mut out, &mut count);
        }
    }
    out
}

fn encode_node(node: &SavedNode, out: &mut String, count: &mut usize) {
    use std::fmt::Write;
    match node {
        SavedNode::Leaf { cwd } => {
            *count += 1;
            let _ = writeln!(out, "L {}", encode_opt(cwd.as_deref()));
        }
        SavedNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let ax = match axis {
                SplitAxis::Vertical => "V",
                SplitAxis::Horizontal => "H",
            };
            let _ = writeln!(out, "S {ax} {ratio:.4}");
            encode_node(first, out, count);
            encode_node(second, out, count);
        }
    }
}

fn decode_workspace(raw: &str) -> Option<SavedWorkspace> {
    let mut lines = raw.lines().filter(|l| !l.trim().is_empty()).peekable();
    if lines.next()? != "V1" {
        return None;
    }
    let mut windows = Vec::new();
    while let Some(&line) = lines.peek() {
        let Some(rest) = line.strip_prefix("W ") else {
            return None;
        };
        lines.next();
        if windows.len() >= MAX_WINDOWS {
            continue;
        }
        let mut parts = rest.split(' ');
        let x = parts.next()?.parse().ok()?;
        let y = parts.next()?.parse().ok()?;
        let w = parts.next()?.parse::<i32>().ok()?.max(320);
        let h = parts.next()?.parse::<i32>().ok()?.max(200);
        let maximized = parts.next()? == "true";
        let active_tab: usize = parts.next()?.parse().ok()?;

        let mut tabs = Vec::new();
        while let Some(&next_line) = lines.peek() {
            let Some(t_rest) = next_line.strip_prefix("T ") else {
                break;
            };
            lines.next();
            let mut tp = t_rest.split(' ');
            let label = unescape_str(tp.next()?)?;
            let shell = decode_opt(tp.next()?)?;
            let custom_title = decode_opt(tp.next()?)?;
            let color_tok = tp.next()?;
            let color = if color_tok == "-" {
                None
            } else {
                Some(u32::from_str_radix(color_tok, 16).ok()?)
            };
            let zoomed = tp.next()? == "true";
            let focused_leaf_idx: usize = tp.next()?.parse().ok()?;
            let mut leaf_count = 0usize;
            let tree = decode_node(&mut lines, &mut leaf_count)?;
            if leaf_count == 0 || leaf_count > MAX_PANES_PER_TAB {
                return None;
            }
            if tabs.len() < MAX_TABS_PER_WINDOW {
                tabs.push(SavedTab {
                    label,
                    shell,
                    custom_title,
                    color,
                    zoomed,
                    focused_leaf_idx: focused_leaf_idx.min(leaf_count - 1),
                    tree,
                });
            }
        }
        if !tabs.is_empty() {
            windows.push(SavedWindow {
                x,
                y,
                w,
                h,
                maximized,
                active_tab: active_tab.min(tabs.len() - 1),
                tabs,
            });
        }
    }
    Some(SavedWorkspace { windows })
}

fn decode_node<'a, I>(lines: &mut std::iter::Peekable<I>, leaf_count: &mut usize) -> Option<SavedNode>
where
    I: Iterator<Item = &'a str>,
{
    let line = lines.next()?;
    if let Some(rest) = line.strip_prefix("L ") {
        *leaf_count += 1;
        let cwd = decode_opt(rest)?;
        Some(SavedNode::Leaf { cwd })
    } else if let Some(rest) = line.strip_prefix("S ") {
        let mut parts = rest.split(' ');
        let axis = match parts.next()? {
            "V" => SplitAxis::Vertical,
            "H" => SplitAxis::Horizontal,
            _ => return None,
        };
        let ratio = parts.next()?.parse::<f64>().ok()?.clamp(0.1, 0.9);
        let first = Box::new(decode_node(lines, leaf_count)?);
        let second = Box::new(decode_node(lines, leaf_count)?);
        Some(SavedNode::Split {
            axis,
            ratio,
            first,
            second,
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_multi_window_split_tree_with_spaces_and_colors() {
        let ws = SavedWorkspace {
            windows: vec![SavedWindow {
                x: 100,
                y: 80,
                w: 1200,
                h: 800,
                maximized: false,
                active_tab: 0,
                tabs: vec![SavedTab {
                    label: "PowerShell 7".to_owned(),
                    shell: Some("C:/Program Files/PowerShell/7/pwsh.exe".to_owned()),
                    custom_title: Some("Prod % Env".to_owned()),
                    color: Some(0xE05A_5AFF),
                    zoomed: false,
                    focused_leaf_idx: 1,
                    tree: SavedNode::Split {
                        axis: SplitAxis::Vertical,
                        ratio: 0.4,
                        first: Box::new(SavedNode::Leaf {
                            cwd: Some("C:/Users/My Dir".to_owned()),
                        }),
                        second: Box::new(SavedNode::Split {
                            axis: SplitAxis::Horizontal,
                            ratio: 0.65,
                            first: Box::new(SavedNode::Leaf { cwd: None }),
                            second: Box::new(SavedNode::Leaf {
                                cwd: Some("D:/Work".to_owned()),
                            }),
                        }),
                    },
                }],
            }],
        };
        let encoded = encode_workspace(&ws);
        let decoded = decode_workspace(&encoded).expect("workspace decodes");
        assert_eq!(decoded, ws);
    }
}
