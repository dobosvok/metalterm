//! GPU resources for the text grid: the coverage atlas, the glyph table, the per-row
//! buffer, and the frames-in-flight instance ring.

/// Frames in flight. The CPU must not overwrite a buffer the GPU is still reading.
pub const FRAMES_IN_FLIGHT: usize = 2;

/// Matches `QuadInstance` in `quad.metal` / `quad.hlsl`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CursorQuad {
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub color: [f32; 4],
}

#[cfg(target_os = "macos")]
#[path = "text/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "text/windows.rs"]
mod platform;

pub use platform::*;
