//! The family of faces a terminal draws with, and the per-character resolution that
//! picks one.
//!
//! Three things live here that cannot live in [`Font`](crate::font::Font):
//!
//! * **Faces.** Bold and italic are separate fonts, not a shader effect.
//! * **Fallback.** No monospace font covers Unicode. A codepoint the primary family
//!   lacks is looked up through the system cascade, once, and remembered.
//! * **Metrics authority.** Only the primary regular face defines the cell. A fallback
//!   font has its own advance, and deriving the grid from it would make the column
//!   width depend on which script happened to be on screen.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

/// Which face of the family a cell asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Style {
    #[default]
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

/// Number of distinct faces, and the length of every per-style table here.
pub const STYLES: usize = 4;

impl Style {
    #[inline]
    pub const fn index(self) -> usize {
        self as usize
    }

    /// The face a cell's bold and italic attributes name.
    ///
    /// Takes booleans rather than the attribute word: the bit layout is owned by
    /// `mt-core`, and a fourth private copy of those constants is exactly how the
    /// shader and the model drift apart.
    #[inline]
    pub const fn new(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (false, false) => Self::Regular,
            (true, false) => Self::Bold,
            (false, true) => Self::Italic,
            (true, true) => Self::BoldItalic,
        }
    }

    pub const ALL: [Self; STYLES] = [Self::Regular, Self::Bold, Self::Italic, Self::BoldItalic];
}

/// Index into a [`FontSet`]'s fonts. Part of the atlas key: glyph ids are per-font, so
/// two fonts in one atlas without this would silently share entries.
pub type FontId = u16;

/// Where a character was found. `glyph == 0` is .notdef — nothing has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Resolved {
    pub font: FontId,
    pub glyph: u16,
}

impl Resolved {
    pub const MISSING: Self = Self { font: 0, glyph: 0 };

    #[inline]
    pub const fn found(self) -> Option<Self> {
        if self.glyph == 0 { None } else { Some(self) }
    }
}

/// Printable ASCII, the range the direct table covers.
pub(super) const ASCII_FIRST: u8 = b' ';
pub(super) const ASCII_LAST: u8 = b'~';
pub(super) const ASCII_COUNT: usize = (ASCII_LAST - ASCII_FIRST) as usize + 1;

/// Below this codepoint the cascade keeps its answer, whatever it is.
pub(super) const EMOJI_PRESENTATION_FLOOR: u32 = 0x1_F000;

#[inline]
pub(super) fn ascii_offset(c: char) -> Option<usize> {
    let b = u32::from(c);
    (u32::from(ASCII_FIRST)..=u32::from(ASCII_LAST))
        .contains(&b)
        .then(|| (b - u32::from(ASCII_FIRST)) as usize)
}
