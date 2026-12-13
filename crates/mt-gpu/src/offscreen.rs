//! Headless render target for golden-frame tests.
//!
//! Every render pass gets a test that draws it in isolation and compares the readback
//! against a reference. A failure points at exactly one pipeline — the Render lab from
//! the handoff, expressed as a test suite instead of a UI surface.
//!
//! This is compiled into the library rather than a test-only module so benches and the
//! debug menu can use the same harness.

/// A single BGRA8 pixel, unpacked to RGBA order for legible assertions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

#[cfg(target_os = "macos")]
#[path = "offscreen/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "offscreen/windows.rs"]
mod platform;

pub use platform::Offscreen;

/// Compares two BGRA8 buffers with a per-channel tolerance, returning the first
/// mismatch. Rasterization differs by a least significant bit across GPU families, so
/// golden comparisons are never exact.
pub fn compare(actual: &[u8], expected: &[u8], width: usize, tolerance: u8) -> Result<(), String> {
    if actual.len() != expected.len() {
        return Err(format!(
            "size mismatch: {} vs {} bytes",
            actual.len(),
            expected.len()
        ));
    }
    for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
        if a.abs_diff(*e) > tolerance {
            let px = i / 4;
            return Err(format!(
                "pixel ({}, {}) channel {} differs: {a} vs {e} (tolerance {tolerance})",
                px % width,
                px / width,
                i % 4
            ));
        }
    }
    Ok(())
}
