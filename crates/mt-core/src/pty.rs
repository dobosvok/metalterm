//! The pseudoterminal and the child shell.

use std::ffi::{OsStr, OsString};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::theme::{Theme, mix_oklab};

#[cfg(unix)]
#[allow(unused_imports)]
use std::{
    ffi::CString,
    fs,
    io::{self, Read},
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    os::unix::ffi::OsStrExt,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
#[cfg(unix)]
#[allow(unused_imports)]
use crate::theme::default_theme;

#[cfg(unix)]
#[path = "pty/terminfo.rs"]
mod terminfo;

#[cfg(unix)]
pub use terminfo::TERM_NAME;
#[cfg(unix)]
#[allow(unused_imports)]
use terminfo::*;
#[cfg(not(unix))]
pub const TERM_NAME: &str = "xterm-metalterm";

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[derive(Clone, Copy)]
pub(super) struct StartupTrace {
    pub(super) started: Instant,
    pub(super) epoch_seconds: f64,
}

impl StartupTrace {
    pub(super) fn begin() -> Option<Self> {
        std::env::var_os("MT_STARTUP_TRACE").map(|_| Self {
            started: Instant::now(),
            epoch_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64(),
        })
    }

    pub(super) fn mark(self, label: &str) {
        eprintln!(
            "mt-shell-startup: {:>8.3} ms {label}",
            self.started.elapsed().as_secs_f64() * 1_000.0
        );
    }
}

/// Grid geometry the child needs, including pixel dimensions — the inline-graphics
/// protocol reads those.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WinSize {
    pub cols: u16,
    pub rows: u16,
    pub width_px: u16,
    pub height_px: u16,
}

/// Whether the configured shell will expose Metalterm's custom input dock.
///
/// This is intentionally answerable before a PTY exists: the first window frame is
/// submitted before `forkpty`, and reserving the dock only after zsh's first edit-line
/// report would visibly move the grid. `shell_command` is the setting's text value;
/// empty has exactly the same meaning as the spawn path — [`default_shell`].
///
/// No settings file is read here. The renderer calls this while it is already applying
/// its in-memory settings snapshot, keeping shell startup and filesystem work off the
/// first-frame path.
#[must_use]
pub fn input_dock_expected(shell_command: &str, enabled: bool) -> bool {
    let command = shell_command.trim();
    if command.is_empty() {
        let shell = default_shell();
        return input_dock_expected_for_shell(&shell, enabled);
    }
    input_dock_expected_for_shell(OsStr::new(command), enabled)
}

fn input_dock_expected_for_shell(shell: &OsStr, enabled: bool) -> bool {
    if cfg!(windows) {
        let _ = shell;
        return enabled;
    }
    ShellInputPlan::new(integration_for_shell(shell), enabled).custom_dock
}

pub(super) fn integration_for_shell(shell: &OsStr) -> Option<Integration> {
    let text = shell.to_string_lossy();
    Integration::for_shell(&text)
}

/// The two independent input-surface decisions made once for each child.
///
/// Shell integration is a capability: only recognized zsh can report the live editor that
/// Metalterm replaces with custom chrome. Feed placement is a preference: explicit
/// `input_dock = false` means ordinary top-to-bottom terminal layout even when the shell is
/// bash, fish, or a launcher whose basename cannot be recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ShellInputPlan {
    pub(super) custom_dock: bool,
    pub(super) feed_bottom_anchor: bool,
}

impl ShellInputPlan {
    pub(super) fn new(integration: Option<Integration>, input_dock: bool) -> Self {
        Self {
            custom_dock: input_dock && integration == Some(Integration::Zsh),
            feed_bottom_anchor: input_dock,
        }
    }
}

/// The three `shell.*` values one child needs, captured from one settings snapshot.
pub(super) struct SpawnConfig {
    pub(super) shell: OsString,
    pub(super) startup_command: Option<String>,
    pub(super) input_dock: bool,
}

impl SpawnConfig {
    pub(super) fn load() -> Self {
        Self::from_settings(spawn_settings(), None)
    }

    /// Test-only and internal explicit-shell entry points still pin the executable while
    /// reading the other two values from the same source production uses.
    #[cfg(any(test, windows))]
    pub(super) fn load_for_shell(shell: &OsStr) -> Self {
        Self::from_settings(spawn_settings(), Some(shell.to_os_string()))
    }

    fn from_settings(
        settings: crate::settings::Settings,
        shell_override: Option<OsString>,
    ) -> Self {
        let named_shell = settings
            .get(crate::settings::Field::ShellCommand)
            .as_text()
            .unwrap_or_default()
            .trim()
            .to_owned();
        let startup = settings
            .get(crate::settings::Field::ShellStartupCommand)
            .as_text()
            .unwrap_or_default()
            .trim()
            .to_owned();
        let input_dock = settings
            .get(crate::settings::Field::InputDock)
            .as_bool()
            .unwrap_or(true);
        let shell = shell_override.unwrap_or_else(|| {
            if named_shell.is_empty() {
                default_shell()
            } else {
                OsString::from(named_shell)
            }
        });
        Self {
            shell,
            startup_command: (!startup.is_empty()).then_some(startup),
            input_dock,
        }
    }
}

/// Where the spawn path reads `shell.*` from — and the reason it is a choice at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellSettings {
    /// §8's defaults, reading nothing from disk. `shell.command` is empty, so
    /// [`SpawnConfig::load`] falls through to [`default_shell`].
    Defaults,
    /// The user's `settings.toml`, re-read at every spawn so newly opened sessions see an
    /// edit without restarting the app.
    UserConfig,
}

const UNDECLARED: u8 = 0;
const DEFAULTS: u8 = 1;
const USER_CONFIG: u8 = 2;
static SHELL_SETTINGS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(UNDECLARED);

/// Raised the first time a spawn runs against `UNDECLARED`, so the diagnostic is one line per
/// process rather than one per pane.
static WARNED_UNDECLARED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Installs `source` for every later spawn in this process, returning what it replaced.
pub fn set_shell_settings(source: ShellSettings) -> ShellSettings {
    let was = SHELL_SETTINGS.swap(
        match source {
            ShellSettings::Defaults => DEFAULTS,
            ShellSettings::UserConfig => USER_CONFIG,
        },
        std::sync::atomic::Ordering::Relaxed,
    );
    if was == USER_CONFIG {
        ShellSettings::UserConfig
    } else {
        ShellSettings::Defaults
    }
}

/// What [`set_shell_settings`] last installed — `Defaults` when nothing has.
#[must_use]
pub fn shell_settings() -> ShellSettings {
    if SHELL_SETTINGS.load(std::sync::atomic::Ordering::Relaxed) == USER_CONFIG {
        ShellSettings::UserConfig
    } else {
        ShellSettings::Defaults
    }
}

/// Whether any entry point in this process has chosen a settings source.
#[must_use]
pub fn shell_settings_declared() -> bool {
    SHELL_SETTINGS.load(std::sync::atomic::Ordering::Relaxed) != UNDECLARED
}

/// The settings the spawn path reads `shell.*` out of, per [`shell_settings`].
pub(super) fn spawn_settings() -> crate::settings::Settings {
    if !shell_settings_declared()
        && !WARNED_UNDECLARED.swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        eprintln!(
            "metalterm: spawning a shell before any entry point called \
             `set_shell_settings`; using §8's defaults and reading no `settings.toml`. \
             `mt_shell::run` installs `ShellSettings::UserConfig`; a second entry point that \
             wants the same must say so, and one that wants the defaults should install \
             `ShellSettings::Defaults` to say it meant them (`R3e-04`)."
        );
    }
    match shell_settings() {
        ShellSettings::Defaults => crate::settings::Settings::default(),
        ShellSettings::UserConfig => crate::settings::Settings::load(),
    }
}

/// A variable this process inherited that would be a lie inside the session it is about
/// to open, and so is dropped rather than passed on.
pub(super) fn inherited_lie(key: &[u8]) -> bool {
    matches!(
        key,
        b"COLUMNS"
            | b"LINES"
            | b"TERMCAP"
            | b"TERM_SESSION_ID"
            | b"LC_TERMINAL"
            | b"LC_TERMINAL_VERSION"
            | b"VTE_VERSION"
            | b"WINDOWID"
            | b"TMUX"
            | b"TMUX_PANE"
            | b"STY"
            | b"TERMINOLOGY"
    ) || key.starts_with(b"ITERM_")
        || key.starts_with(b"GHOSTTY_")
        || key.starts_with(b"KITTY_")
        || key.starts_with(b"ALACRITTY_")
        || key.starts_with(b"WEZTERM_")
        || key.starts_with(b"WARP_")
        || key.starts_with(b"KONSOLE_")
        || key.starts_with(b"ZELLIJ")
}

pub(super) fn theme_env(theme: Theme) -> Vec<(&'static str, String)> {
    let hex = |rgba: u32| format!("#{:06x}", rgba >> 8);
    vec![
        ("MT_THEME", theme.key.to_owned()),
        ("MT_BG", hex(theme.bg)),
        ("MT_F", hex(theme.fg)),
        ("MT_D", hex(theme.dim)),
        ("MT_A", hex(theme.accent)),
        ("MT_L", hex(theme.link)),
        ("MT_W", hex(theme.warn)),
        ("MT_B", hex(theme.err)),
        ("MT_OK", hex(theme.ok)),
        // Pre-blended values are computed once in perceptual space here.
        ("MT_SHELL_L55", hex(mix_oklab(theme.link, theme.bg, 0.55))),
        ("MT_SHELL_L60", hex(mix_oklab(theme.link, theme.bg, 0.60))),
        ("MT_SHELL_W85", hex(mix_oklab(theme.warn, theme.bg, 0.85))),
        ("MT_SHELL_F72", hex(mix_oklab(theme.fg, theme.bg, 0.72))),
        ("MT_SHELL_D80", hex(mix_oklab(theme.dim, theme.bg, 0.80))),
        (
            "MT_SHELL_D62",
            hex(mix_oklab(
                theme.dim,
                theme.bg,
                if theme.key == "solstice" { 0.78 } else { 0.62 },
            )),
        ),
        ("MT_SHELL_A75", hex(mix_oklab(theme.accent, theme.bg, 0.75))),
        ("MT_SHELL_D70", hex(mix_oklab(theme.dim, theme.bg, 0.70))),
        ("MT_SHELL_W80", hex(mix_oklab(theme.warn, theme.bg, 0.80))),
        ("MT_SHELL_A14", hex(mix_oklab(theme.accent, theme.bg, 0.14))),
        ("MT_SHELL_A12", hex(mix_oklab(theme.accent, theme.bg, 0.12))),
        ("MT_SHELL_B18", hex(mix_oklab(theme.err, theme.bg, 0.18))),
    ]
}

/// Shells with startup integration (rc files or native execution) — one list beside the code that
/// acts on it (`R9h-04`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Integration {
    Zsh,
    Bash,
    Fish,
    Nushell,
}

impl Integration {
    /// Every shell with an integration.
    pub const ALL: [Self; 4] = [Self::Zsh, Self::Bash, Self::Fish, Self::Nushell];

    /// The leaf name of the executable, which is what the fork dispatches on.
    #[must_use]
    pub const fn leaf(self) -> &'static str {
        match self {
            Self::Zsh => "zsh",
            Self::Bash => "bash",
            Self::Fish => "fish",
            Self::Nushell => "nu",
        }
    }

    /// Which integration a `shell.command` (or `$SHELL`) would get, or `None` for a shell
    /// this build generates nothing for.
    ///
    /// Takes the leaf of a path, and trims, because the value comes from a text field.
    #[must_use]
    pub fn for_shell(shell: &str) -> Option<Self> {
        let leaf = shell.trim().rsplit(['/', '\\']).next().unwrap_or_default();
        let leaf = leaf
            .strip_suffix(".exe")
            .or_else(|| leaf.strip_suffix(".EXE"))
            .unwrap_or(leaf);
        Self::ALL.into_iter().find(|kind| {
            if cfg!(windows) {
                kind.leaf().eq_ignore_ascii_case(leaf)
            } else {
                kind.leaf() == leaf
            }
        })
    }
}

pub(crate) enum ForegroundProcess {
    Shell,
    Command(Option<String>),
    Unknown,
}

/// Parses `wsl.exe -l -q` output (UTF-16LE with/without BOM or UTF-8), filtering
/// empty lines and internal Docker helper distros while preserving discovery order.
#[cfg(any(windows, test))]
pub(crate) fn parse_wsl_distro_list(bytes: &[u8]) -> Vec<String> {
    let text = if bytes.starts_with(&[0xFF, 0xFE]) || (bytes.len() >= 2 && bytes[1] == 0) {
        let start = usize::from(bytes.starts_with(&[0xFF, 0xFE])) * 2;
        let units: Vec<u16> = bytes[start..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };

    let mut seen = std::collections::HashSet::new();
    let mut distros = Vec::new();
    for line in text.lines() {
        let name = line
            .trim_matches(|c: char| c == '\u{FEFF}' || c == '\0' || c.is_whitespace());
        if name.is_empty()
            || name.eq_ignore_ascii_case("docker-desktop")
            || name.eq_ignore_ascii_case("docker-desktop-data")
        {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if seen.insert(lower) {
            distros.push(name.to_owned());
        }
    }
    distros
}

/// Splits a Windows shell command string (e.g. `C:\Windows\System32\wsl.exe -d Ubuntu`)
/// into `(executable, arguments)` so each token is quoted properly for `CreateProcessW`.
#[cfg(any(windows, test))]
pub(crate) fn split_windows_shell_command(shell: &str) -> (String, Vec<String>) {
    let trimmed = shell.trim();
    if trimmed.is_empty() {
        return (String::new(), Vec::new());
    }
    if let Some(after_open) = trimmed.strip_prefix('"') {
        if let Some(close) = after_open.find('"') {
            let exe = after_open[..close].trim().to_owned();
            let rest = after_open[close + 1..].trim_start();
            return (exe, parse_windows_args(rest));
        }
    }
    if std::path::Path::new(trimmed).is_file() {
        return (trimmed.to_owned(), Vec::new());
    }
    let lower = trimmed.to_ascii_lowercase();
    let mut search_from = 0usize;
    while let Some(rel) = lower[search_from..].find(".exe") {
        let exe_end = search_from + rel + 4;
        if exe_end == trimmed.len() {
            return (trimmed.to_owned(), Vec::new());
        }
        if trimmed[exe_end..]
            .chars()
            .next()
            .is_some_and(char::is_whitespace)
        {
            let exe = trimmed[..exe_end].trim().to_owned();
            let rest = trimmed[exe_end..].trim_start();
            return (exe, parse_windows_args(rest));
        }
        search_from = exe_end;
    }
    if let Some(ws) = trimmed.find(char::is_whitespace) {
        let exe = trimmed[..ws].to_owned();
        let rest = trimmed[ws..].trim_start();
        return (exe, parse_windows_args(rest));
    }
    (trimmed.to_owned(), Vec::new())
}

#[cfg(any(windows, test))]
fn parse_windows_args(rest: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut has_token = false;
    for ch in rest.chars() {
        if ch == '"' {
            in_quotes = !in_quotes;
            has_token = true;
        } else if ch.is_whitespace() && !in_quotes {
            if has_token {
                args.push(std::mem::take(&mut cur));
                has_token = false;
            }
        } else {
            cur.push(ch);
            has_token = true;
        }
    }
    if has_token {
        args.push(cur);
    }
    args
}

#[cfg(test)]
mod win_shell_parse_tests {
    use super::*;

    #[test]
    fn parse_wsl_distro_list_handles_utf16le_bom_and_docker_filter() {
        let sample = "\u{FEFF}Ubuntu-24.04\r\ndocker-desktop\r\nArch\r\ndocker-desktop-data\r\n\r\n";
        let mut utf16 = Vec::with_capacity(2 + sample.len() * 2);
        utf16.extend_from_slice(&[0xFF, 0xFE]);
        for u in sample.encode_utf16() {
            utf16.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(parse_wsl_distro_list(&utf16), vec!["Ubuntu-24.04", "Arch"]);
    }

    #[test]
    fn parse_wsl_distro_list_handles_utf8_and_dedupes() {
        let raw = b"Debian\nUbuntu\ndebian\n";
        assert_eq!(parse_wsl_distro_list(raw), vec!["Debian", "Ubuntu"]);
    }

    #[test]
    fn split_windows_shell_command_preserves_paths_and_distro_args() {
        assert_eq!(
            split_windows_shell_command(r"C:\Program Files\PowerShell\7\pwsh.exe"),
            (r"C:\Program Files\PowerShell\7\pwsh.exe".to_owned(), Vec::new())
        );
        assert_eq!(
            split_windows_shell_command(r"C:\Windows\System32\wsl.exe -d Ubuntu-24.04"),
            (
                r"C:\Windows\System32\wsl.exe".to_owned(),
                vec!["-d".to_owned(), "Ubuntu-24.04".to_owned()]
            )
        );
        assert_eq!(
            split_windows_shell_command(r#""C:\Program Files\App\foo.exe" --flag "arg 1""#),
            (
                r"C:\Program Files\App\foo.exe".to_owned(),
                vec!["--flag".to_owned(), "arg 1".to_owned()]
            )
        );
    }
}

#[cfg(all(test, unix))]
#[path = "pty/tests.rs"]
mod tests;
