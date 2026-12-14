//! Windows ConPTY (`CreatePseudoConsole`) pseudoterminal and child shell lifecycle.

use std::collections::HashSet;
use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_BROKEN_PIPE,
    ERROR_PIPE_NOT_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_BASIC_PROCESS_ID_LIST, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicProcessIdList, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Pipes::{CreatePipe, PeekNamedPipe};
use windows::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcess,
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, STARTUPINFOEXW, STARTUPINFOW,
    TerminateProcess, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use super::{
    ForegroundProcess, Integration, SpawnConfig, StartupTrace, WinSize, inherited_lie,
    integration_for_shell, theme_env,
};
use crate::theme::{Theme, default_theme};

struct OwnedHandle(HANDLE);

// SAFETY: Win32 kernel handles (`HANDLE`) used for pipes, processes, and jobs are
// thread-safe kernel object references whose operations serialize inside the kernel.
unsafe impl Send for OwnedHandle {}
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn is_valid(handle: HANDLE) -> bool {
        !handle.is_invalid() && handle != INVALID_HANDLE_VALUE && !handle.0.is_null()
    }

    fn try_clone(&self) -> io::Result<Self> {
        let mut dup = HANDLE::default();
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle and `self.0` is an open handle
        // owned by this wrapper.
        unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                self.0,
                GetCurrentProcess(),
                &mut dup,
                0,
                false,
                DUPLICATE_SAME_ACCESS,
            )
        }
        .map_err(win_err_to_io)?;
        Ok(Self(dup))
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if Self::is_valid(self.0) {
            // SAFETY: `self.0` is exclusively owned by this `OwnedHandle`.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct OwnedHpcon(HPCON);

// SAFETY: `HPCON` is a kernel pseudoconsole handle safe to move across threads and drop
// from the session shutdown thread.
unsafe impl Send for OwnedHpcon {}
unsafe impl Sync for OwnedHpcon {}

impl Drop for OwnedHpcon {
    fn drop(&mut self) {
        if self.0.0 != 0 {
            // SAFETY: `self.0` was created by `CreatePseudoConsole` and is owned here.
            unsafe { ClosePseudoConsole(self.0) };
        }
    }
}

struct ProcThreadAttributeList {
    buf: Vec<u8>,
    initialized: bool,
}

impl ProcThreadAttributeList {
    fn new(attribute_count: u32) -> io::Result<Self> {
        let mut size = 0usize;
        // SAFETY: two-step Win32 pattern: first call queries the required byte size.
        let _ = unsafe {
            InitializeProcThreadAttributeList(None, attribute_count, Some(0), &mut size)
        };
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; size];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(buf.as_mut_ptr().cast());
        // SAFETY: `buf` is sized exactly to `size` bytes as requested above.
        unsafe { InitializeProcThreadAttributeList(Some(list), attribute_count, Some(0), &mut size) }
            .map_err(win_err_to_io)?;
        Ok(Self {
            buf,
            initialized: true,
        })
    }

    fn as_mut_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.buf.as_mut_ptr().cast())
    }
}

impl Drop for ProcThreadAttributeList {
    fn drop(&mut self) {
        if self.initialized {
            // SAFETY: `as_mut_ptr()` was initialized by `InitializeProcThreadAttributeList`.
            unsafe { DeleteProcThreadAttributeList(self.as_mut_ptr()) };
        }
    }
}

/// A running child shell attached to a Windows ConPTY pseudoconsole.
pub struct Pty {
    hpcon: Option<OwnedHpcon>,
    in_write: Option<OwnedHandle>,
    out_read: Option<OwnedHandle>,
    process: OwnedHandle,
    job: Option<OwnedHandle>,
    child_pid: u32,
    reaped: bool,
    expects_edit_line: bool,
    feed_bottom_anchor: bool,
}

/// Owned reader handle duplicated from the ConPTY output pipe.
pub(crate) struct PtyReader(OwnedHandle);

impl PtyReader {
    pub(crate) fn wait_readable(&self, timeout_ms: i32) -> io::Result<bool> {
        let deadline = if timeout_ms < 0 {
            None
        } else {
            Some(Instant::now() + Duration::from_millis(timeout_ms as u64))
        };
        loop {
            let mut avail = 0u32;
            // SAFETY: `self.0` is an open pipe read handle.
            let res = unsafe {
                PeekNamedPipe(self.0.0, None, 0, None, Some(&mut avail), None)
            };
            match res {
                Ok(()) if avail > 0 => return Ok(true),
                Ok(()) => {}
                Err(err) => {
                    let code = err.code().0 as u32;
                    if code == hresult_from_win32(ERROR_BROKEN_PIPE.0)
                        || code == hresult_from_win32(ERROR_PIPE_NOT_CONNECTED.0)
                    {
                        // Pipe closed: return true so `read` observes EOF (`Ok(0)`).
                        return Ok(true);
                    }
                    return Err(win_err_to_io(err));
                }
            }
            if let Some(deadline) = deadline
                && Instant::now() >= deadline
            {
                return Ok(false);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(crate) fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        read_pipe_handle(self.0.0, buf)
    }
}

/// Owned writer handle duplicated from the ConPTY input pipe.
pub(crate) struct PtyWriter(OwnedHandle);

impl PtyWriter {
    pub(crate) fn wait_writable(&self, _timeout_ms: i32) -> io::Result<bool> {
        Ok(true)
    }

    pub(crate) fn write(&self, buf: &[u8]) -> io::Result<usize> {
        write_pipe_handle(self.0.0, buf)
    }
}

impl Pty {
    #[must_use]
    pub fn expects_edit_line(&self) -> bool {
        self.expects_edit_line
    }

    #[must_use]
    pub fn feed_bottom_anchor(&self) -> bool {
        self.feed_bottom_anchor
    }

    pub fn set_feed_bottom_anchor(&mut self, enabled: bool) {
        self.feed_bottom_anchor = enabled;
    }

    pub fn set_expects_edit_line(&mut self, enabled: bool) {
        self.expects_edit_line = enabled;
    }

    pub fn spawn(size: WinSize) -> io::Result<Self> {
        Self::spawn_with_theme(size, default_theme())
    }

    pub fn spawn_with_theme(size: WinSize, theme: Theme) -> io::Result<Self> {
        Self::spawn_in(size, theme, None)
    }

    pub fn spawn_in(size: WinSize, theme: Theme, cwd: Option<&Path>) -> io::Result<Self> {
        Self::spawn_in_with_tab_url(size, theme, cwd, None)
    }

    pub fn spawn_in_with_tab_url(
        size: WinSize,
        theme: Theme,
        cwd: Option<&Path>,
        tab_url: Option<&str>,
    ) -> io::Result<Self> {
        Self::spawn_with_shell(size, theme, cwd, tab_url, None)
    }

    pub fn spawn_with_shell(
        size: WinSize,
        theme: Theme,
        cwd: Option<&Path>,
        tab_url: Option<&str>,
        shell_override: Option<&OsStr>,
    ) -> io::Result<Self> {
        let trace = StartupTrace::begin();
        let config = match shell_override.filter(|s| !s.is_empty()) {
            Some(sh) => SpawnConfig::load_for_shell(sh),
            None => SpawnConfig::load(),
        };
        if let Some(trace) = trace {
            trace.mark("shell settings resolved");
        }
        Self::spawn_shell_with_config_and_tab_url(size, theme, cwd, &config, trace, tab_url)
    }

    #[cfg(debug_assertions)]
    pub(crate) fn spawn_probe(size: WinSize, theme: Theme) -> io::Result<Self> {
        let config = SpawnConfig {
            shell: OsString::from("cmd.exe"),
            startup_command: None,
            input_dock: false,
        };
        Self::spawn_shell_with_config_and_tab_url(size, theme, None, &config, None, None)
    }

    fn spawn_shell_with_config_and_tab_url(
        size: WinSize,
        theme: Theme,
        cwd: Option<&Path>,
        config: &SpawnConfig,
        trace: Option<StartupTrace>,
        tab_url: Option<&str>,
    ) -> io::Result<Self> {
        let mut in_read_raw = HANDLE::default();
        let mut in_write_raw = HANDLE::default();
        let mut out_read_raw = HANDLE::default();
        let mut out_write_raw = HANDLE::default();
        // SAFETY: out-pointers are valid and non-aliasing.
        unsafe { CreatePipe(&mut in_read_raw, &mut in_write_raw, None, 0) }
            .map_err(win_err_to_io)?;
        let in_read = OwnedHandle(in_read_raw);
        let in_write = OwnedHandle(in_write_raw);

        // SAFETY: out-pointers are valid and non-aliasing.
        unsafe { CreatePipe(&mut out_read_raw, &mut out_write_raw, None, 0) }
            .map_err(win_err_to_io)?;
        let out_read = OwnedHandle(out_read_raw);
        let out_write = OwnedHandle(out_write_raw);

        let coord = COORD {
            X: size.cols.clamp(1, i16::MAX as u16) as i16,
            Y: size.rows.clamp(1, i16::MAX as u16) as i16,
        };
        // SAFETY: `in_read` and `out_write` are open pipe handles.
        let hpcon = unsafe { CreatePseudoConsole(coord, in_read.0, out_write.0, 0) }
            .map_err(win_err_to_io)?;
        let hpcon = OwnedHpcon(hpcon);

        let mut attr_list = ProcThreadAttributeList::new(1)?;
        // SAFETY: `PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE` expects the `HPCON` value
        // directly cast to `*const c_void` with size `size_of::<HPCON>()`.
        unsafe {
            UpdateProcThreadAttribute(
                attr_list.as_mut_ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                Some(hpcon.0.0 as *const c_void),
                std::mem::size_of::<HPCON>(),
                None,
                None,
            )
        }
        .map_err(win_err_to_io)?;

        let mut cmdline = build_command_line(&config.shell, config.startup_command.as_deref());
        let env_block = build_environment_block(theme, trace, tab_url);

        let cwd_wide = cwd.filter(|p| p.is_dir()).map(to_wide_null);
        let cwd_ptr = cwd_wide
            .as_ref()
            .map_or(PCWSTR::null(), |w| PCWSTR(w.as_ptr()));

        let si = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOEXW>() as u32,
                ..Default::default()
            },
            lpAttributeList: attr_list.as_mut_ptr(),
        };
        let mut pi = PROCESS_INFORMATION::default();

        // SAFETY: `cmdline` is mutable NUL-terminated UTF-16, `env_block` is double-NUL
        // UTF-16, and `si` points to the live `attr_list`.
        unsafe {
            CreateProcessW(
                PCWSTR::null(),
                Some(PWSTR(cmdline.as_mut_ptr())),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                Some(env_block.as_ptr().cast()),
                cwd_ptr,
                &si.StartupInfo,
                &mut pi,
            )
        }
        .map_err(win_err_to_io)?;

        // Close our copies of the slave pipe ends only after `CreateProcessW` succeeds,
        // matching Microsoft's ConPTY handle-lifetime sequence.
        drop(in_read);
        drop(out_write);

        let process = OwnedHandle(pi.hProcess);
        let _thread = OwnedHandle(pi.hThread);
        let child_pid = pi.dwProcessId;

        let job = create_kill_on_close_job(process.0);

        if let Some(trace) = trace {
            trace.mark("CreateProcessW ConPTY child ready");
        }

        Ok(Self {
            hpcon: Some(hpcon),
            in_write: Some(in_write),
            out_read: Some(out_read),
            process,
            job,
            child_pid,
            reaped: false,
            expects_edit_line: config.input_dock,
            feed_bottom_anchor: config.input_dock,
        })
    }

    pub fn set_theme(&self, _theme: Theme) -> io::Result<()> {
        Ok(())
    }

    pub fn child_pid(&self) -> u32 {
        self.child_pid
    }

    pub(crate) fn session_id(&self) -> u64 {
        u64::from(self.child_pid)
    }

    pub(crate) fn dup_reader(&self) -> io::Result<PtyReader> {
        let out_read = self
            .out_read
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty is closed"))?;
        out_read.try_clone().map(PtyReader)
    }

    pub(crate) fn dup_writer(&self) -> io::Result<PtyWriter> {
        let in_write = self
            .in_write
            .as_ref()
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "pty is closed"))?;
        in_write.try_clone().map(PtyWriter)
    }

    pub fn write(&self, mut bytes: &[u8]) -> io::Result<()> {
        let Some(in_write) = &self.in_write else {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "pty is closed"));
        };
        while !bytes.is_empty() {
            let n = write_pipe_handle(in_write.0, bytes)?;
            if n == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "pty write returned zero",
                ));
            }
            bytes = &bytes[n..];
        }
        Ok(())
    }

    pub fn read(&self, buf: &mut [u8]) -> io::Result<usize> {
        let Some(out_read) = &self.out_read else {
            return Ok(0);
        };
        read_pipe_handle(out_read.0, buf)
    }

    pub fn resize(&self, size: WinSize) -> io::Result<()> {
        let Some(hpcon) = &self.hpcon else {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "pty is closed"));
        };
        let coord = COORD {
            X: size.cols.clamp(1, i16::MAX as u16) as i16,
            Y: size.rows.clamp(1, i16::MAX as u16) as i16,
        };
        // SAFETY: `hpcon.0` is an open pseudoconsole handle.
        unsafe { ResizePseudoConsole(hpcon.0, coord) }.map_err(win_err_to_io)
    }

    pub fn try_wait(&mut self) -> Option<i32> {
        if self.reaped {
            return None;
        }
        // SAFETY: `self.process.0` is an open process handle.
        let wait = unsafe { WaitForSingleObject(self.process.0, 0) };
        if wait != WAIT_OBJECT_0 {
            return None;
        }
        let mut code = 0u32;
        // SAFETY: process has signalled termination.
        if unsafe { GetExitCodeProcess(self.process.0, &mut code) }.is_ok() {
            self.reaped = true;
            Some(code as i32)
        } else {
            self.reaped = true;
            None
        }
    }

    pub fn reap(&mut self) -> Option<i32> {
        if self.reaped {
            return None;
        }
        // SAFETY: `self.process.0` is an open process handle.
        let wait = unsafe { WaitForSingleObject(self.process.0, INFINITE) };
        if wait != WAIT_OBJECT_0 {
            self.reaped = true;
            return None;
        }
        let mut code = 0u32;
        // SAFETY: process has signalled termination.
        let res = unsafe { GetExitCodeProcess(self.process.0, &mut code) };
        self.reaped = true;
        res.ok().map(|()| code as i32)
    }

    pub fn is_reaped(&self) -> bool {
        self.reaped
    }

    pub fn close_master(&mut self) {
        self.hpcon.take();
        self.in_write.take();
        self.out_read.take();
    }

    pub(crate) fn terminate_graceful(&self) {
        // `close_master` already drops the `HPCON` via `ClosePseudoConsole`, which
        // sends the console shutdown signal to attached processes.
    }

    pub(crate) fn terminate_force(&self) {
        if let Some(job) = &self.job {
            // SAFETY: `job.0` is an owned job object handle.
            let _ = unsafe { TerminateJobObject(job.0, 1) };
        }
        // SAFETY: `self.process.0` is an owned process handle.
        let _ = unsafe { TerminateProcess(self.process.0, 1) };
    }

    pub(crate) fn foreground_process_name_for_session(&self) -> Option<String> {
        match self.foreground_process_for_session() {
            ForegroundProcess::Command(name) => name,
            ForegroundProcess::Shell => process_image_basename(self.child_pid),
            ForegroundProcess::Unknown => None,
        }
    }

    pub(crate) fn foreground_process_for_session(&self) -> ForegroundProcess {
        let Some(job) = &self.job else {
            return ForegroundProcess::Unknown;
        };
        let Some(pids) = query_job_pids(job.0) else {
            return ForegroundProcess::Unknown;
        };
        for &pid in pids.iter().rev() {
            if pid == self.child_pid {
                continue;
            }
            if let Some(name) = process_image_basename(pid) {
                if name.eq_ignore_ascii_case("conhost.exe")
                    || name.eq_ignore_ascii_case("openconsole.exe")
                {
                    continue;
                }
                return ForegroundProcess::Command(Some(name));
            }
            return ForegroundProcess::Command(None);
        }
        if pids.contains(&self.child_pid) {
            ForegroundProcess::Shell
        } else {
            ForegroundProcess::Unknown
        }
    }

    pub(crate) fn has_foreground_command(&self) -> bool {
        matches!(
            self.foreground_process_for_session(),
            ForegroundProcess::Command(_)
        )
    }

    pub(crate) fn foreground_reads_raw_input(&self) -> bool {
        false
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if self.reaped {
            return;
        }
        self.close_master();
        for _ in 0..50 {
            if self.try_wait().is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        self.terminate_force();
        self.reap();
    }
}

/// Discovered Windows shell profile for quick tab spawning and Settings selection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowsShellProfile {
    pub id: String,
    pub label: String,
    pub command: String,
}

fn discovered_wsl_distros(wsl_exe: &Path) -> &'static [String] {
    use std::os::windows::process::CommandExt;
    use std::sync::OnceLock;

    static DISTROS: OnceLock<Vec<String>> = OnceLock::new();
    DISTROS
        .get_or_init(|| {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let Ok(output) = std::process::Command::new(wsl_exe)
                .args(["-l", "-q"])
                .creation_flags(CREATE_NO_WINDOW)
                .output()
            else {
                return Vec::new();
            };
            if !output.status.success() {
                return Vec::new();
            }
            super::parse_wsl_distro_list(&output.stdout)
        })
        .as_slice()
}

/// Probes installed Windows terminal shells (`pwsh`, `powershell`, `cmd`, `wsl` + distros).
#[must_use]
pub fn available_windows_shells() -> Vec<WindowsShellProfile> {
    let mut out = Vec::new();
    let sys_root = std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));

    let pwsh = find_on_path("pwsh.exe").or_else(|| {
        std::env::var_os("ProgramFiles")
            .map(PathBuf::from)
            .map(|p| p.join("PowerShell").join("7").join("pwsh.exe"))
            .filter(|p| p.is_file())
    });
    if let Some(p) = pwsh {
        out.push(WindowsShellProfile {
            id: "pwsh".to_owned(),
            label: "PowerShell 7".to_owned(),
            command: p.to_string_lossy().into_owned(),
        });
    }

    let powershell = {
        let sys_ps = sys_root
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if sys_ps.is_file() {
            Some(sys_ps)
        } else {
            find_on_path("powershell.exe")
        }
    };
    if let Some(p) = powershell {
        out.push(WindowsShellProfile {
            id: "powershell".to_owned(),
            label: "Windows PowerShell".to_owned(),
            command: p.to_string_lossy().into_owned(),
        });
    }

    let cmd = std::env::var_os("COMSPEC")
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.is_file())
        .or_else(|| {
            let p = sys_root.join("System32").join("cmd.exe");
            p.is_file().then_some(p)
        })
        .or_else(|| find_on_path("cmd.exe"));
    if let Some(p) = cmd {
        out.push(WindowsShellProfile {
            id: "cmd".to_owned(),
            label: "Command Prompt".to_owned(),
            command: p.to_string_lossy().into_owned(),
        });
    }

    let wsl = {
        let sys_wsl = sys_root.join("System32").join("wsl.exe");
        if sys_wsl.is_file() {
            Some(sys_wsl)
        } else {
            find_on_path("wsl.exe")
        }
    };
    if let Some(p) = wsl {
        let distros = discovered_wsl_distros(&p);
        if distros.is_empty() {
            out.push(WindowsShellProfile {
                id: "wsl".to_owned(),
                label: "WSL".to_owned(),
                command: p.to_string_lossy().into_owned(),
            });
        } else {
            let exe = p.to_string_lossy();
            for distro in distros {
                let cmd_line = if distro.contains(char::is_whitespace) {
                    format!("{exe} -d \"{distro}\"")
                } else {
                    format!("{exe} -d {distro}")
                };
                out.push(WindowsShellProfile {
                    id: format!("wsl:{distro}"),
                    label: format!("WSL: {distro}"),
                    command: cmd_line,
                });
            }
        }
    }

    out
}

/// Default Windows shell: `$SHELL` if set and present, then `pwsh.exe` or
/// `powershell.exe` on `PATH`, then `%COMSPEC%`, finally `cmd.exe`.
#[must_use]
pub fn default_shell() -> OsString {
    if let Some(shell) = std::env::var_os("SHELL").filter(|s| !s.is_empty()) {
        let p = Path::new(&shell);
        if p.is_file() {
            return shell;
        }
    }
    for candidate in ["pwsh.exe", "powershell.exe"] {
        if let Some(found) = find_on_path(candidate) {
            return found.into_os_string();
        }
    }
    if let Some(comspec) = std::env::var_os("COMSPEC").filter(|s| !s.is_empty()) {
        return comspec;
    }
    OsString::from("cmd.exe")
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(exe);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn read_pipe_handle(handle: HANDLE, buf: &mut [u8]) -> io::Result<usize> {
    let mut read = 0u32;
    let max_len = buf.len().min(u32::MAX as usize);
    let slice = &mut buf[..max_len];
    // SAFETY: `handle` is an open pipe read handle and `slice` is valid for writes.
    match unsafe { ReadFile(handle, Some(slice), Some(&mut read), None) } {
        Ok(()) => Ok(read as usize),
        Err(err) => {
            let code = err.code().0 as u32;
            if code == hresult_from_win32(ERROR_BROKEN_PIPE.0)
                || code == hresult_from_win32(ERROR_PIPE_NOT_CONNECTED.0)
            {
                Ok(0)
            } else {
                Err(win_err_to_io(err))
            }
        }
    }
}

fn write_pipe_handle(handle: HANDLE, buf: &[u8]) -> io::Result<usize> {
    let mut written = 0u32;
    let slice = &buf[..buf.len().min(u32::MAX as usize)];
    // SAFETY: `handle` is an open pipe write handle and `slice` is valid for reads.
    unsafe { WriteFile(handle, Some(slice), Some(&mut written), None) }.map_err(win_err_to_io)?;
    Ok(written as usize)
}

fn create_kill_on_close_job(process: HANDLE) -> Option<OwnedHandle> {
    // SAFETY: creating an unnamed job object.
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null()) }.ok()?;
    let job = OwnedHandle(job);
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: `info` matches `JobObjectExtendedLimitInformation`.
    let set_ok = unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )
    };
    if set_ok.is_err() {
        return None;
    }
    // SAFETY: `job.0` and `process` are valid open handles. Nested non-breakable jobs on
    // older host configurations can decline assignment; treat that as best-effort.
    if unsafe { AssignProcessToJobObject(job.0, process) }.is_err() {
        return None;
    }
    Some(job)
}

fn query_job_pids(job: HANDLE) -> Option<Vec<u32>> {
    const MAX_PIDS: usize = 64;
    #[repr(C)]
    struct PidBuffer {
        header: JOBOBJECT_BASIC_PROCESS_ID_LIST,
        extra: [usize; MAX_PIDS - 1],
    }
    let mut buf = PidBuffer {
        header: JOBOBJECT_BASIC_PROCESS_ID_LIST::default(),
        extra: [0; MAX_PIDS - 1],
    };
    // SAFETY: `buf` begins with `JOBOBJECT_BASIC_PROCESS_ID_LIST` and has room for `MAX_PIDS`.
    unsafe {
        QueryInformationJobObject(
            Some(job),
            JobObjectBasicProcessIdList,
            (&raw mut buf).cast(),
            std::mem::size_of::<PidBuffer>() as u32,
            None,
        )
    }
    .ok()?;
    let count = (buf.header.NumberOfProcessIdsInList as usize).min(MAX_PIDS);
    let mut pids = Vec::with_capacity(count);
    let base = (&raw const buf.header.ProcessIdList).cast::<usize>();
    for i in 0..count {
        // SAFETY: `i < count <= MAX_PIDS`, within `PidBuffer`.
        let pid = unsafe { *base.add(i) };
        if let Ok(pid) = u32::try_from(pid) {
            pids.push(pid);
        }
    }
    Some(pids)
}

fn process_image_basename(pid: u32) -> Option<String> {
    // SAFETY: `OpenProcess` with `PROCESS_QUERY_LIMITED_INFORMATION` only inspects metadata.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let handle = OwnedHandle(handle);
    let mut buf = vec![0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` is valid for `len` UTF-16 code units.
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let name = Path::new(&full)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&full);
    Some(name.to_owned())
}

const POWERSHELL_INIT_SCRIPT: &str = r#"# Metalterm PowerShell OSC 7 / OSC 133 integration
$global:__mt_ran = $false
$__mt_orig = (Get-Command prompt -ErrorAction SilentlyContinue).ScriptBlock
function global:prompt {
  $__mt_ok = $?
  $__mt_code = if ($__mt_ok) { 0 } elseif ($null -ne $LASTEXITCODE -and $LASTEXITCODE -ne 0) { $LASTEXITCODE } else { 1 }
  $__mt_esc = [char]27
  $__mt_bel = [char]7
  $__mt_out = ""
  if ($global:__mt_ran) {
    $__mt_out += "$__mt_esc]133;D;$__mt_code$__mt_bel"
  }
  $__mt_out += "$__mt_esc]9;4;0$__mt_bel"
  $__mt_raw = $ExecutionContext.SessionState.Path.CurrentFileSystemLocation.Path
  $__mt_parts = ($__mt_raw -replace '\\', '/') -split '/'
  $__mt_enc = for ($i = 0; $i -lt $__mt_parts.Length; $i++) {
    $seg = $__mt_parts[$i]
    if ($i -eq 0 -and $seg -match '^[A-Za-z]:$') { $seg } else { [System.Uri]::EscapeDataString($seg) }
  }
  $__mt_cwd = $__mt_enc -join '/'
  if ($__mt_cwd -notmatch '^/') { $__mt_cwd = "/$__mt_cwd" }
  [Console]::Write("$__mt_out$__mt_esc]7;file://localhost$__mt_cwd$__mt_bel$__mt_esc]133;A$__mt_bel")
  $__mt_text = if ($__mt_orig) { & $__mt_orig } else { "PS $($executionContext.SessionState.Path.CurrentLocation)> " }
  if ($null -eq $__mt_text) { $__mt_text = '' }
  return "$__mt_text$__mt_esc]133;B$__mt_bel"
}
if (Get-Module PSReadLine -ErrorAction SilentlyContinue) {
  Set-PSReadLineKeyHandler -Key Enter -ScriptBlock {
    $__mt_esc = [char]27
    $__mt_bel = [char]7
    [Console]::Write("$__mt_esc]133;C$__mt_bel")
    $global:__mt_ran = $true
    [Microsoft.PowerShell.PSConsoleReadLine]::AcceptLine()
  }
}
"#;

fn ensure_powershell_init_script() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|u| PathBuf::from(u).join("AppData").join("Local")))?;
    let dir = base.join("metalterm").join("shell");
    std::fs::create_dir_all(&dir).ok()?;
    let script = dir.join("init.ps1");
    let up_to_date = std::fs::read_to_string(&script)
        .map(|cur| cur == POWERSHELL_INIT_SCRIPT)
        .unwrap_or(false);
    if !up_to_date {
        std::fs::write(&script, POWERSHELL_INIT_SCRIPT).ok()?;
    }
    Some(script)
}

fn build_command_line(shell: &OsStr, startup_command: Option<&str>) -> Vec<u16> {
    let shell_str = shell.to_string_lossy();
    let (exe, base_args) = super::split_windows_shell_command(&shell_str);
    let mut cmd = quote_windows_arg(&exe);
    for arg in &base_args {
        cmd.push(' ');
        cmd.push_str(&quote_windows_arg(arg));
    }
    let leaf = exe
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let leaf_stem = leaf.strip_suffix(".exe").unwrap_or(&leaf);

    if let Some(startup) = startup_command {
        if integration_for_shell(OsStr::new(&exe)) == Some(Integration::Nushell) {
            cmd.push(' ');
            cmd.push_str("--execute ");
            cmd.push_str(&quote_windows_arg(startup));
        } else if matches!(leaf_stem, "pwsh" | "powershell") {
            cmd.push_str(" -NoLogo -NoExit -Command ");
            cmd.push_str(&quote_windows_arg(startup));
        } else if leaf_stem == "cmd" {
            cmd.push_str(" /K ");
            cmd.push_str(startup);
        }
    } else if matches!(leaf_stem, "pwsh" | "powershell") {
        if let Some(script) = ensure_powershell_init_script() {
            cmd.push_str(" -NoLogo -NoExit -ExecutionPolicy Bypass -File ");
            cmd.push_str(&quote_windows_arg(&script.to_string_lossy()));
        } else {
            cmd.push_str(" -NoLogo");
        }
    }
    let mut wide: Vec<u16> = cmd.encode_utf16().collect();
    wide.push(0);
    wide
}

fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_owned();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            out.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.extend(std::iter::repeat_n('\\', backslashes));
            out.push(ch);
            backslashes = 0;
        }
    }
    out.extend(std::iter::repeat_n('\\', backslashes * 2));
    out.push('"');
    out
}

fn build_environment_block(
    theme: Theme,
    trace: Option<StartupTrace>,
    tab_url: Option<&str>,
) -> Vec<u16> {
    let mut entries: Vec<(String, String)> = Vec::new();
    let mut seen_upper: HashSet<String> = HashSet::new();

    let mut insert_override = |key: &str, value: String| {
        let upper = key.to_ascii_uppercase();
        if seen_upper.insert(upper) {
            entries.push((key.to_owned(), value));
        }
    };

    insert_override("TERM", "xterm-256color".to_owned());
    insert_override("COLORTERM", "truecolor".to_owned());
    insert_override("TERM_PROGRAM", "metalterm".to_owned());
    insert_override(
        "TERM_PROGRAM_VERSION",
        env!("CARGO_PKG_VERSION").to_owned(),
    );
    insert_override("METALTERM", "1".to_owned());
    if let Some(url) = tab_url {
        insert_override("METALTERM_TAB_URL", url.to_owned());
    }
    if let Some(trace) = trace {
        insert_override(
            "METALTERM_STARTUP_EPOCH",
            format!("{:.6}", trace.epoch_seconds),
        );
    }
    for (key, value) in theme_env(theme) {
        insert_override(key, value);
    }

    for (key_os, val_os) in std::env::vars_os() {
        let key = key_os.to_string_lossy().into_owned();
        let upper = key.to_ascii_uppercase();
        if seen_upper.contains(&upper) || inherited_lie(upper.as_bytes()) {
            continue;
        }
        seen_upper.insert(upper);
        entries.push((key, val_os.to_string_lossy().into_owned()));
    }

    entries.sort_by(|a, b| a.0.to_ascii_uppercase().cmp(&b.0.to_ascii_uppercase()));

    let mut block = Vec::new();
    for (k, v) in entries {
        if k.contains('\0') || v.contains('\0') {
            continue;
        }
        block.extend(k.encode_utf16());
        block.push(b'=' as u16);
        block.extend(v.encode_utf16());
        block.push(0);
    }
    block.push(0);
    block
}

fn to_wide_null(path: &Path) -> Vec<u16> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    wide
}

const fn hresult_from_win32(err: u32) -> u32 {
    if err == 0 {
        0
    } else {
        (err & 0x0000_FFFF) | 0x8007_0000
    }
}

fn win_err_to_io(err: windows::core::Error) -> io::Error {
    let raw = err.code().0;
    if raw == 0 {
        // SAFETY: reads thread-local Win32 error code.
        let last = unsafe { GetLastError().0 };
        if last != 0 {
            return io::Error::from_raw_os_error(last as i32);
        }
    }
    io::Error::from_raw_os_error(raw)
}
