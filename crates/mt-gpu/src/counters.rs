//! Real GPU timing from hardware timestamp counters.

#[cfg(target_os = "macos")]
#[path = "counters/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "counters/windows.rs"]
mod platform;

pub use platform::GpuTimer;
