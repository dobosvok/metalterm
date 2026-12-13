//! Single-glyph rasterization into 8-bit coverage (and premultiplied RGBA for colour glyphs).
//!
//! Grayscale AA with LCD font smoothing **off**, by design. We correct the gamma
//! ourselves in the fragment shader, which is why the text stays consistent across
//! backgrounds. Turning smoothing on here would bake the background assumption into
//! the atlas.
//!
//! Everything in this module is in **device pixels**. Points appear only in the layout
//! maths on the way in.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Horizontal subpixel variants — the design's "Subpixel positioning".
///
/// A monospace advance is fractional, so column *n* lands on a fractional device pixel.
/// Three variants at 0, 1/3, 2/3 of a pixel cover that. Vertical position is always
/// integral because baselines are snapped to the pixel grid, so there are no vertical
/// variants.
pub const SUBPIXEL_BUCKETS: u8 = 3;

/// One texel of padding on every side, so linear sampling at the quad edge never
/// bleeds in a neighbouring glyph.
pub(super) const PAD: i32 = 1;
/// Typographic bounds can stop one antialiased pixel short above CJK ink. Keep one
/// extra row only at the top; widening every edge would spend atlas capacity.
pub(super) const EXTRA_TOP_PAD: i32 = 1;

/// A rasterized glyph: coverage bytes plus where the quad sits relative to the pen.
pub struct RasterGlyph {
    /// Coverage, row-major, `width * height` bytes, top row first.
    pub coverage: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Quad left edge, device pixels right of the pen origin. Often negative.
    pub left: i32,
    /// Quad top edge, device pixels **below** the baseline. Negative for anything with
    /// ink above the baseline, which is nearly everything.
    pub top: i32,
}

impl RasterGlyph {
    /// Drops the speculative second top guard when both guard rows are empty.
    pub(super) fn trim_spare_top_guard(mut self) -> Self {
        let stride = self.width as usize;
        if self.height > 2
            && self.coverage[..stride].iter().all(|&alpha| alpha == 0)
            && self.coverage[stride..stride * 2]
                .iter()
                .all(|&alpha| alpha == 0)
        {
            self.coverage.copy_within(stride.., 0);
            self.coverage.truncate(self.coverage.len() - stride);
            self.height -= 1;
            self.top += 1;
        }
        self
    }

    pub fn is_blank(&self) -> bool {
        self.coverage.iter().all(|&c| c == 0)
    }

    pub fn coverage_at(&self, x: u32, y: u32) -> u8 {
        self.coverage[(y * self.width + x) as usize]
    }
}

/// A rasterized **colour** glyph: premultiplied RGBA, four bytes per pixel.
pub struct ColourGlyph {
    /// Premultiplied RGBA, row-major, `width * height * 4` bytes, top row first.
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// Quad left edge, device pixels right of the pen origin.
    pub left: i32,
    /// Quad top edge, device pixels below the baseline.
    pub top: i32,
}

impl ColourGlyph {
    /// Blank means every pixel fully transparent — the alpha channel, not the colour.
    pub fn is_blank(&self) -> bool {
        self.pixels.chunks_exact(4).all(|px| px[3] == 0)
    }

    /// Centres the padded colour quad in a primary terminal cell.
    pub(crate) fn centre_in_cell(&mut self, cell_height: f64, baseline: f64) {
        let top_in_cell = ((cell_height - f64::from(self.height)) / 2.0).round();
        self.top = (top_in_cell - baseline).round() as i32;
    }

    pub(super) fn trim_spare_top_guard(mut self) -> Self {
        let stride = self.width as usize * 4;
        let row_clear = |row: &[u8]| row.chunks_exact(4).all(|pixel| pixel[3] == 0);
        if self.height > 2
            && row_clear(&self.pixels[..stride])
            && row_clear(&self.pixels[stride..stride * 2])
        {
            self.pixels.copy_within(stride.., 0);
            self.pixels.truncate(self.pixels.len() - stride);
            self.height -= 1;
            self.top += 1;
        }
        self
    }
}
