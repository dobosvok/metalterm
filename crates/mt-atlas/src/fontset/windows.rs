//! DirectWrite FontSet and fallback resolution for Windows.

use std::cell::OnceCell;
use std::collections::HashMap;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_READING_DIRECTION, DWRITE_READING_DIRECTION_LEFT_TO_RIGHT, IDWriteFactory2,
    IDWriteFont, IDWriteFontFallback, IDWriteNumberSubstitution, IDWriteTextAnalysisSource,
    IDWriteTextAnalysisSource_Impl,
};
use windows::core::{Interface, OutRef, PCWSTR, Result as WinResult, implement};

use super::{
    ASCII_COUNT, ASCII_FIRST, EMOJI_PRESENTATION_FLOOR, FontId, Resolved, STYLES, Style,
    ascii_offset,
};
use crate::font::{Font, FontError, dwrite_factory, family_equals, system_font_collection};

const EMOJI_FAMILY: &str = "Segoe UI Emoji";

const BACKUP_FAMILIES: [&str; 7] = [
    "Segoe UI Symbol",
    "Segoe UI",
    "Malgun Gothic",
    "Yu Gothic",
    "Microsoft YaHei",
    "Nirmala UI",
    "Arial",
];

#[implement(IDWriteTextAnalysisSource)]
struct SingleCharSource {
    utf16: [u16; 2],
    len: usize,
    locale: [u16; 6],
}

impl SingleCharSource {
    fn new(c: char) -> Self {
        let mut utf16 = [0u16; 2];
        let len = c.encode_utf16(&mut utf16).len();
        Self {
            utf16,
            len,
            locale: [b'e' as u16, b'n' as u16, b'-' as u16, b'U' as u16, b'S' as u16, 0],
        }
    }
}

impl IDWriteTextAnalysisSource_Impl for SingleCharSource_Impl {
    fn GetTextAtPosition(
        &self,
        textposition: u32,
        textstring: *mut *mut u16,
        textlength: *mut u32,
    ) -> WinResult<()> {
        let pos = textposition as usize;
        // SAFETY: out-pointers provided by DirectWrite.
        unsafe {
            if pos >= self.len {
                *textstring = std::ptr::null_mut();
                *textlength = 0;
            } else {
                *textstring = self.utf16.as_ptr().add(pos).cast_mut();
                *textlength = (self.len - pos) as u32;
            }
        }
        Ok(())
    }

    fn GetTextBeforePosition(
        &self,
        textposition: u32,
        textstring: *mut *mut u16,
        textlength: *mut u32,
    ) -> WinResult<()> {
        let pos = (textposition as usize).min(self.len);
        // SAFETY: out-pointers provided by DirectWrite.
        unsafe {
            if pos == 0 {
                *textstring = std::ptr::null_mut();
                *textlength = 0;
            } else {
                *textstring = self.utf16.as_ptr().cast_mut();
                *textlength = pos as u32;
            }
        }
        Ok(())
    }

    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION {
        DWRITE_READING_DIRECTION_LEFT_TO_RIGHT
    }

    fn GetLocaleName(
        &self,
        textposition: u32,
        textlength: *mut u32,
        localename: *mut *mut u16,
    ) -> WinResult<()> {
        let pos = textposition as usize;
        // SAFETY: out-pointers provided by DirectWrite.
        unsafe {
            *localename = self.locale.as_ptr().cast_mut();
            *textlength = self.len.saturating_sub(pos) as u32;
        }
        Ok(())
    }

    fn GetNumberSubstitution(
        &self,
        _textposition: u32,
        textlength: *mut u32,
        numbersubstitution: OutRef<'_, IDWriteNumberSubstitution>,
    ) -> WinResult<()> {
        // SAFETY: `textlength` out-pointer provided by DirectWrite.
        unsafe {
            *textlength = 0;
        }
        let _ = numbersubstitution.write(None);
        Ok(())
    }
}

pub struct FontSet {
    faces: Vec<OnceCell<Font>>,
    fallback: Vec<Font>,
    system_fallback: Option<IDWriteFontFallback>,
    backup_tried: bool,
    ascii: Vec<[Resolved; ASCII_COUNT]>,
    ascii_ready: u8,
    other: HashMap<(char, Style), Resolved>,
    size: f64,
    scale: f64,
    emoji: Option<Option<FontId>>,
}

impl FontSet {
    pub fn new(size: f64, scale: f64) -> Result<Self, FontError> {
        Self::from_regular(Font::new(size, scale)?, size, scale)
    }

    pub fn new_with_line_height(
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        Self::from_regular(
            Font::new_with_line_height(size, scale, line_height)?,
            size,
            scale,
        )
    }

    pub fn new_weighted(size: f64, scale: f64, weight: f64) -> Result<Self, FontError> {
        Self::from_regular(Font::new_weighted(size, scale, weight)?, size, scale)
    }

    pub fn with_family(name: &str, size: f64, scale: f64) -> Result<Self, FontError> {
        Self::from_regular(Font::with_grid_family(name, size, scale)?, size, scale)
    }

    pub fn with_family_and_line_height(
        name: &str,
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        Self::from_regular(
            Font::with_grid_family_and_line_height(name, size, scale, line_height)?,
            size,
            scale,
        )
    }

    pub fn preferred(preferred: Option<&str>, size: f64, scale: f64) -> Result<Self, FontError> {
        Self::from_regular(Font::preferred(preferred, size, scale)?, size, scale)
    }

    pub fn preferred_with_line_height(
        preferred: Option<&str>,
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        let regular = Font::preferred_with_line_height(preferred, size, scale, line_height)?;
        Self::from_regular(regular, size, scale)
    }

    fn from_regular(regular: Font, size: f64, scale: f64) -> Result<Self, FontError> {
        let mut faces = Vec::with_capacity(STYLES);
        let regular_cell = OnceCell::new();
        let _ = regular_cell.set(regular);
        faces.push(regular_cell);
        faces.resize_with(STYLES, OnceCell::new);

        let mut set = Self {
            faces,
            fallback: Vec::new(),
            system_fallback: None,
            backup_tried: false,
            ascii: vec![[Resolved::MISSING; ASCII_COUNT]; STYLES],
            ascii_ready: 0,
            other: HashMap::new(),
            size,
            scale,
            emoji: None,
        };
        set.fill_ascii_style(Style::Regular);
        Ok(set)
    }

    fn fill_ascii_style(&mut self, style: Style) {
        let index = style.index();
        let table = {
            let face = self.style_face(style);
            std::array::from_fn(|i| {
                let c = char::from(ASCII_FIRST + i as u8);
                face.glyph(c).map_or(Resolved::MISSING, |glyph| Resolved {
                    font: index as FontId,
                    glyph,
                })
            })
        };
        self.ascii[index] = table;
        self.ascii_ready |= 1 << index;
    }

    fn ensure_style(&mut self, style: Style) {
        let index = style.index();
        if self.ascii_ready & (1 << index) != 0 {
            return;
        }
        self.fill_ascii_style(style);
    }

    fn style_face(&self, style: Style) -> &Font {
        let index = style.index();
        if style == Style::Regular {
            return self.faces[index]
                .get()
                .expect("the regular face is always eager");
        }
        self.faces[index].get_or_init(|| styled_face(self.primary(), style))
    }

    fn ensure_system_fallback(&mut self) {
        if self.system_fallback.is_some() {
            return;
        }
        if let Ok(factory3) = dwrite_factory()
            && let Ok(factory2) = factory3.cast::<IDWriteFactory2>()
            && let Ok(fb) = unsafe { factory2.GetSystemFontFallback() }
        {
            self.system_fallback = Some(fb);
        }
    }

    pub fn primary(&self) -> &Font {
        self.style_face(Style::Regular)
    }

    pub fn size(&self) -> f64 {
        self.size
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn font(&self, id: FontId) -> &Font {
        let id = usize::from(id);
        if id < STYLES {
            self.style_face(Style::ALL[id])
        } else {
            &self.fallback[id - STYLES]
        }
    }

    pub fn len(&self) -> usize {
        self.faces
            .iter()
            .filter(|face| face.get().is_some())
            .count()
            + self.fallback.len()
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn resolve(&mut self, c: char, style: Style) -> Option<Resolved> {
        self.ensure_style(style);
        if let Some(offset) = ascii_offset(c) {
            return self.ascii[style.index()][offset].found();
        }
        if let Some(&hit) = self.other.get(&(c, style)) {
            return hit.found();
        }
        let resolved = self.resolve_uncached(c, style);
        self.other.insert((c, style), resolved);
        resolved.found()
    }

    fn resolve_uncached(&mut self, c: char, style: Style) -> Resolved {
        for candidate in [style.index(), Style::Regular.index()] {
            if let Some(glyph) = self.faces[candidate]
                .get()
                .expect("resolution opens the requested style first")
                .glyph(c)
            {
                return Resolved {
                    font: candidate as FontId,
                    glyph,
                };
            }
        }
        self.open_fallback(c)
    }

    fn open_fallback(&mut self, c: char) -> Resolved {
        if u32::from(c) >= EMOJI_PRESENTATION_FLOOR
            && let Some(found) = self.resolve_in_emoji_face(c)
        {
            return found;
        }

        // Check already-opened fallback faces first.
        for (slot, font) in self.fallback.iter().enumerate() {
            if let Some(glyph) = font.glyph(c) {
                return Resolved {
                    font: (STYLES + slot) as FontId,
                    glyph,
                };
            }
        }

        self.ensure_system_fallback();
        if let Some(fb) = self.system_fallback.clone() {
            let source: IDWriteTextAnalysisSource = SingleCharSource::new(c).into();
            let mut mapped_len = 0u32;
            let mut mapped_font: Option<IDWriteFont> = None;
            let mut scale_factor = 1.0f32;
            let collection = system_font_collection().ok();
            let base_name: Vec<u16> = self
                .primary()
                .family()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let text_len = c.len_utf16() as u32;
            // SAFETY: `source` implements `IDWriteTextAnalysisSource` for `c`.
            let ok = unsafe {
                fb.MapCharacters(
                    &source,
                    0,
                    text_len,
                    collection.as_ref(),
                    PCWSTR(base_name.as_ptr()),
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    &mut mapped_len,
                    &mut mapped_font,
                    &mut scale_factor,
                )
            }
            .is_ok();
            if ok
                && mapped_len > 0
                && let Some(dw_font) = mapped_font
                && let Ok(font) = Font::from_dwrite_font(&dw_font, self.size, self.scale, 1.0)
                && let Some(glyph) = font.glyph(c)
            {
                let slot = self.adopt_fallback(font);
                return Resolved {
                    font: (STYLES + slot) as FontId,
                    glyph,
                };
            }
        }

        if !self.backup_tried {
            self.backup_tried = true;
            for name in BACKUP_FAMILIES {
                if let Ok(font) = Font::with_family(name, self.size, self.scale) {
                    let _ = self.adopt_fallback(font);
                }
            }
            for (slot, font) in self.fallback.iter().enumerate() {
                if let Some(glyph) = font.glyph(c) {
                    return Resolved {
                        font: (STYLES + slot) as FontId,
                        glyph,
                    };
                }
            }
        }

        Resolved::MISSING
    }

    fn adopt_fallback(&mut self, font: Font) -> usize {
        if let Some(slot) = self
            .fallback
            .iter()
            .position(|existing| !existing.family().is_empty() && family_equals(existing.family(), font.family()))
        {
            return slot;
        }
        self.fallback.push(font);
        self.fallback.len() - 1
    }

    pub fn resolve_in_emoji_face(&mut self, c: char) -> Option<Resolved> {
        let font = self.emoji_face()?;
        let glyph = self.font(font).glyph(c)?;
        Some(Resolved { font, glyph })
    }

    fn emoji_face(&mut self) -> Option<FontId> {
        if let Some(found) = self.emoji {
            return found;
        }
        let existing = self
            .fallback
            .iter()
            .position(|font| family_equals(font.family(), EMOJI_FAMILY));
        let grid_height = self.primary().cell_height();
        let found = match existing {
            Some(slot) => {
                let cached_size = self.fallback[slot].size();
                let authored = self.fallback[slot].ascent()
                    + self.fallback[slot].descent()
                    + self.fallback[slot].leading();
                if authored > grid_height
                    && authored > 0.0
                    && let Ok(font) = Font::with_family(
                        EMOJI_FAMILY,
                        cached_size * grid_height / authored,
                        self.scale,
                    )
                    && font.is_colour()
                {
                    self.fallback[slot] = font;
                }
                Some((STYLES + slot) as FontId)
            }
            None => Font::with_family(EMOJI_FAMILY, self.size, self.scale)
                .ok()
                .filter(Font::is_colour)
                .and_then(|font| {
                    let authored = font.ascent() + font.descent() + font.leading();
                    if authored <= grid_height || authored <= 0.0 {
                        return Some(font);
                    }
                    let fitted_size = self.size * grid_height / authored;
                    Font::with_family(EMOJI_FAMILY, fitted_size, self.scale)
                        .ok()
                        .filter(Font::is_colour)
                })
                .map(|font| {
                    self.fallback.push(font);
                    (STYLES + self.fallback.len() - 1) as FontId
                }),
        };
        self.emoji = Some(found);
        found
    }
}

fn styled_face(regular: &Font, style: Style) -> Font {
    debug_assert!(style != Style::Regular);
    let (bold, italic) = match style {
        Style::Regular => (false, false),
        Style::Bold => (true, false),
        Style::Italic => (false, true),
        Style::BoldItalic => (true, true),
    };
    regular
        .clone_with_style(bold, italic)
        .unwrap_or_else(|| regular.clone_regular_variant())
}
