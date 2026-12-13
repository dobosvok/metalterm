//! Native platform shell: window, surface, event loop, input.
//!
//! `mt-gpu` below knows about GPU rendering and nothing about OS windows.

pub mod keys;

#[cfg(all(target_os = "macos", feature = "agent-bridge"))]
pub mod agent_bridge;
#[cfg(target_os = "macos")]
pub mod app;
#[cfg(target_os = "macos")]
mod close;
#[cfg(target_os = "macos")]
pub mod diag;
#[cfg(target_os = "macos")]
mod keyboard_layout;
#[cfg(target_os = "macos")]
pub mod menu;
#[cfg(target_os = "macos")]
pub mod pasteboard;
#[cfg(target_os = "macos")]
mod services;
#[cfg(target_os = "macos")]
pub mod settings_ui;
#[cfg(target_os = "macos")]
pub mod settings_window;
#[cfg(target_os = "macos")]
pub mod split;
#[cfg(target_os = "macos")]
mod tab_controller;
#[cfg(target_os = "macos")]
mod tab_model;
#[cfg(target_os = "macos")]
mod tabbar;
#[cfg(target_os = "macos")]
pub mod tabmenu;
#[cfg(target_os = "macos")]
pub mod tabwindow;
#[cfg(target_os = "macos")]
pub mod updater;
#[cfg(target_os = "macos")]
pub mod view;
#[cfg(target_os = "macos")]
pub mod window_background;
#[cfg(target_os = "macos")]
mod window_placement;
#[cfg(target_os = "macos")]
mod window_restore;

#[cfg(target_os = "macos")]
pub use app::run;
#[cfg(target_os = "macos")]
pub use view::{ResizeSnapshot, TerminalView, current_time};

#[cfg(windows)]
pub mod win32;
#[cfg(windows)]
pub use win32::{current_time, run};
