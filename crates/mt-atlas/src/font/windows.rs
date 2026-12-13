//! DirectWrite font loading and cell metrics for Windows.

use std::cell::OnceCell;
use std::ffi::c_void;

use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_METRICS, DWRITE_FONT_STRETCH_NORMAL,
    DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_GLYPH_METRICS, DWriteCreateFactory,
    IDWriteFactory, IDWriteFactory3, IDWriteFont, IDWriteFontCollection, IDWriteFontFace,
    IDWriteFontFace3, IDWriteFontFamily, IDWriteLocalizedStrings,
};
use windows::core::{BOOL, Interface, PCWSTR};

use super::{
    CELL_WIDTH_RATIO, FALLBACK_CHAIN, FontError, cell_height_for, family_matches, preferred_chain,
    snap,
};

thread_local! {
    static DWRITE_FACTORY: OnceCell<Option<IDWriteFactory3>> = const { OnceCell::new() };
}

pub(crate) fn dwrite_factory() -> Result<IDWriteFactory3, FontError> {
    DWRITE_FACTORY
        .with(|cell| {
            cell.get_or_init(|| {
                // SAFETY: `DWriteCreateFactory` has no preconditions beyond valid COM/DLL load.
                let base: IDWriteFactory =
                    unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }.ok()?;
                base.cast::<IDWriteFactory3>().ok()
            })
            .clone()
        })
        .ok_or(FontError::NoneAvailable)
}

pub(crate) fn system_font_collection() -> Result<IDWriteFontCollection, FontError> {
    let factory = dwrite_factory()?;
    let base: &IDWriteFactory = &factory;
    let mut collection: Option<IDWriteFontCollection> = None;
    // SAFETY: `GetSystemFontCollection` writes the shared system collection out-pointer.
    unsafe { base.GetSystemFontCollection(&mut collection, false) }
        .map_err(|_| FontError::NoneAvailable)?;
    collection.ok_or(FontError::NoneAvailable)
}

/// Installed monospace, non-colour font families, for the settings picker.
#[must_use]
pub fn installed_monospace_families() -> Vec<String> {
    let Ok(collection) = system_font_collection() else {
        return Vec::new();
    };
    // SAFETY: `GetFontFamilyCount` reads from the immutable system collection.
    let count = unsafe { collection.GetFontFamilyCount() };
    let mut families = Vec::new();
    for i in 0..count {
        // SAFETY: `i < count`.
        let Ok(family) = (unsafe { collection.GetFontFamily(i) }) else {
            continue;
        };
        let Some(name) = family_name(&family) else {
            continue;
        };
        // SAFETY: query standard regular face for monospace/colour traits.
        let Ok(dw_font) = (unsafe {
            family.GetFirstMatchingFont(
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
            )
        }) else {
            continue;
        };
        // SAFETY: `CreateFontFace` creates a face object for the font.
        let Ok(base_face) = (unsafe { dw_font.CreateFontFace() }) else {
            continue;
        };
        let Ok(face3) = base_face.cast::<IDWriteFontFace3>() else {
            continue;
        };
        // SAFETY: `IsMonospacedFont` / `IsColorFont` read immutable font face metadata.
        let mono = unsafe { face3.IsMonospacedFont().as_bool() };
        let colour = unsafe { face3.IsColorFont().as_bool() };
        if mono && !colour {
            families.push(name);
        }
    }
    families.sort();
    families.dedup();
    families
}

#[derive(Clone, Copy, Debug)]
struct VerticalMetrics {
    ascent: f64,
    descent: f64,
    leading: f64,
}

impl VerticalMetrics {
    fn line_height(self) -> f64 {
        self.ascent + self.descent + self.leading
    }
}

fn dwrite_vertical_metrics(face: &IDWriteFontFace, size_pt: f64) -> VerticalMetrics {
    let mut dw_metrics = DWRITE_FONT_METRICS::default();
    // SAFETY: `dw_metrics` is a valid out-pointer.
    unsafe { face.GetMetrics(&mut dw_metrics) };
    let upm = f64::from(dw_metrics.designUnitsPerEm).max(1.0);
    let fallback = VerticalMetrics {
        ascent: f64::from(dw_metrics.ascent) * size_pt / upm,
        descent: f64::from(dw_metrics.descent) * size_pt / upm,
        leading: f64::from(dw_metrics.lineGap).max(0.0) * size_pt / upm,
    };

    let head_upm = font_table(face, u32::from_be_bytes(*b"head"))
        .or_else(|| font_table(face, u32::from_be_bytes(*b"bhed")))
        .and_then(|bytes| read_u16(&bytes, 18))
        .map(f64::from)
        .filter(|&v| v > 0.0)
        .unwrap_or(upm);
    let scale = size_pt / head_upm;

    let hhea = font_table(face, u32::from_be_bytes(*b"hhea"))
        .and_then(|bytes| hhea_metrics(&bytes, scale));
    let os2 = font_table(face, u32::from_be_bytes(*b"OS/2"))
        .and_then(|bytes| os2_metrics(&bytes, scale));

    match (hhea, os2) {
        (None, _) => fallback,
        (Some(hhea), None) => hhea,
        (Some(_), Some(os2)) if os2.use_typo_metrics => os2.metrics,
        (Some(hhea), Some(_)) if hhea.ascent != 0.0 || hhea.descent != 0.0 => hhea,
        (Some(_), Some(os2)) if os2.metrics.ascent != 0.0 || os2.metrics.descent != 0.0 => {
            os2.metrics
        }
        (Some(_), Some(os2)) => os2.windows_metrics,
    }
}

fn font_table(face: &IDWriteFontFace, tag_be: u32) -> Option<Vec<u8>> {
    // OpenType table tags in DirectWrite (`DWRITE_MAKE_OPENTYPE_TAG`) are little-endian
    // fourCCs (`tag_be.swap_bytes()`).
    let tag_le = tag_be.swap_bytes();
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut size = 0u32;
    let mut ctx: *mut c_void = std::ptr::null_mut();
    let mut exists = BOOL::from(false);
    // SAFETY: out-pointers are valid; `ReleaseFontTable` is called before returning.
    let ok = unsafe {
        face.TryGetFontTable(tag_le, &mut ptr, &mut size, &mut ctx, &mut exists)
    }
    .is_ok();
    if !ok || !exists.as_bool() || ptr.is_null() || size == 0 {
        if !ctx.is_null() {
            // SAFETY: `ctx` came from `TryGetFontTable`.
            unsafe { face.ReleaseFontTable(ctx) };
        }
        return None;
    }
    // SAFETY: `ptr` is valid for `size` bytes until `ReleaseFontTable(ctx)`.
    let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size as usize) };
    let owned = slice.to_vec();
    // SAFETY: `ctx` came from `TryGetFontTable`.
    unsafe { face.ReleaseFontTable(ctx) };
    Some(owned)
}

fn hhea_metrics(bytes: &[u8], scale: f64) -> Option<VerticalMetrics> {
    Some(VerticalMetrics {
        ascent: f64::from(read_i16(bytes, 4)?) * scale,
        descent: -f64::from(read_i16(bytes, 6)?) * scale,
        leading: f64::from(read_i16(bytes, 8)?) * scale,
    })
}

struct Os2Metrics {
    use_typo_metrics: bool,
    metrics: VerticalMetrics,
    windows_metrics: VerticalMetrics,
}

fn os2_metrics(bytes: &[u8], scale: f64) -> Option<Os2Metrics> {
    let selection = read_u16(bytes, 62)?;
    Some(Os2Metrics {
        use_typo_metrics: selection & (1 << 7) != 0,
        metrics: VerticalMetrics {
            ascent: f64::from(read_i16(bytes, 68)?) * scale,
            descent: -f64::from(read_i16(bytes, 70)?) * scale,
            leading: f64::from(read_i16(bytes, 72)?) * scale,
        },
        windows_metrics: VerticalMetrics {
            ascent: f64::from(read_u16(bytes, 74)?) * scale,
            descent: f64::from(read_u16(bytes, 76)?) * scale,
            leading: 0.0,
        },
    })
}

fn read_i16(bytes: &[u8], offset: usize) -> Option<i16> {
    Some(i16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_be_bytes(
        bytes.get(offset..offset + 2)?.try_into().ok()?,
    ))
}

pub struct Font {
    face: IDWriteFontFace3,
    dw_family: Option<IDWriteFontFamily>,
    family: String,
    size: f64,
    scale: f64,
    line_height: f64,
    cell_width: f64,
    cell_height: f64,
    baseline: f64,
    ascent: f64,
    descent: f64,
    leading: f64,
    underline_offset: f64,
    underline_thickness: f64,
    strike_offset: f64,
    colour: bool,
    monospace: bool,
    units_per_em: f64,
    weight: DWRITE_FONT_WEIGHT,
}

impl Font {
    pub fn new(size: f64, scale: f64) -> Result<Self, FontError> {
        Self::preferred(None, size, scale)
    }

    pub fn new_with_line_height(
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        Self::preferred_with_line_height(None, size, scale, line_height)
    }

    pub fn preferred(preferred: Option<&str>, size: f64, scale: f64) -> Result<Self, FontError> {
        Self::preferred_with_line_height(preferred, size, scale, 1.0)
    }

    pub fn preferred_with_line_height(
        preferred: Option<&str>,
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        for name in preferred_chain(preferred) {
            if let Ok(font) = Self::with_grid_family_and_line_height(name, size, scale, line_height)
            {
                return Ok(font);
            }
        }
        Err(FontError::NoneAvailable)
    }

    pub fn new_weighted(size: f64, scale: f64, weight: f64) -> Result<Self, FontError> {
        let dw_weight = map_coretext_weight(weight);
        for name in FALLBACK_CHAIN {
            if let Ok(font) = Self::with_family_weighted(name, size, scale, dw_weight) {
                return Ok(font);
            }
        }
        Err(FontError::NoneAvailable)
    }

    fn with_family_weighted(
        name: &str,
        size: f64,
        scale: f64,
        weight: DWRITE_FONT_WEIGHT,
    ) -> Result<Self, FontError> {
        let (dw_family, dw_font, resolved_family) = open_dw_family_font(name, weight, false)?;
        let base_face = unsafe { dw_font.CreateFontFace() }.map_err(|_| FontError::NoneAvailable)?;
        let face = base_face
            .cast::<IDWriteFontFace3>()
            .map_err(|_| FontError::NoneAvailable)?;
        Ok(Self::from_dwrite_face_inner(
            face,
            Some(dw_family),
            resolved_family,
            size,
            scale,
            1.0,
            weight,
        ))
    }

    pub fn with_family(name: &str, size: f64, scale: f64) -> Result<Self, FontError> {
        Self::with_family_and_line_height(name, size, scale, 1.0)
    }

    fn with_family_and_line_height(
        name: &str,
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        let (dw_family, dw_font, resolved_family) =
            open_dw_family_font(name, DWRITE_FONT_WEIGHT_NORMAL, false)?;
        let base_face = unsafe { dw_font.CreateFontFace() }.map_err(|_| FontError::NoneAvailable)?;
        let face = base_face
            .cast::<IDWriteFontFace3>()
            .map_err(|_| FontError::NoneAvailable)?;
        Ok(Self::from_dwrite_face_inner(
            face,
            Some(dw_family),
            resolved_family,
            size,
            scale,
            line_height,
            DWRITE_FONT_WEIGHT_NORMAL,
        ))
    }

    pub fn with_grid_family(name: &str, size: f64, scale: f64) -> Result<Self, FontError> {
        Self::with_grid_family_and_line_height(name, size, scale, 1.0)
    }

    pub fn with_grid_family_and_line_height(
        name: &str,
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        let font = Self::with_family_and_line_height(name, size, scale, line_height)?;
        if font.is_grid_suitable() {
            Ok(font)
        } else {
            Err(FontError::NoneAvailable)
        }
    }

    pub(crate) fn from_dwrite_font(
        dw_font: &IDWriteFont,
        size: f64,
        scale: f64,
        line_height: f64,
    ) -> Result<Self, FontError> {
        let dw_family = unsafe { dw_font.GetFontFamily() }.ok();
        let family = dw_family
            .as_ref()
            .and_then(family_name)
            .unwrap_or_default();
        let weight = unsafe { dw_font.GetWeight() };
        let base_face = unsafe { dw_font.CreateFontFace() }.map_err(|_| FontError::NoneAvailable)?;
        let face = base_face
            .cast::<IDWriteFontFace3>()
            .map_err(|_| FontError::NoneAvailable)?;
        Ok(Self::from_dwrite_face_inner(
            face,
            dw_family,
            family,
            size,
            scale,
            line_height,
            weight,
        ))
    }

    fn from_dwrite_face_inner(
        face: IDWriteFontFace3,
        dw_family: Option<IDWriteFontFamily>,
        family: String,
        size: f64,
        scale: f64,
        line_height: f64,
        weight: DWRITE_FONT_WEIGHT,
    ) -> Self {
        let base_face: &IDWriteFontFace = &face;
        let mut dw_metrics = DWRITE_FONT_METRICS::default();
        // SAFETY: `dw_metrics` is a valid out-pointer.
        unsafe { base_face.GetMetrics(&mut dw_metrics) };
        let units_per_em = f64::from(dw_metrics.designUnitsPerEm).max(1.0);

        let cell_width = size * CELL_WIDTH_RATIO;
        let metrics = dwrite_vertical_metrics(base_face, size);
        let (ascent, descent, leading) = (metrics.ascent, metrics.descent, metrics.leading);
        let face_height = metrics.line_height();
        let base_cell_height_px = (face_height * scale).round().max(1.0);
        let line_height = if line_height.is_finite() {
            line_height.max(1.0)
        } else {
            1.0
        };
        let cell_height = cell_height_for(face_height, scale, line_height);
        let cell_height_px = cell_height * scale;

        let face_baseline_px = (leading / 2.0 + descent) * scale;
        let base_baseline_from_bottom_px = (face_baseline_px
            - (base_cell_height_px - face_height * scale) / 2.0)
            .round()
            .clamp(0.0, base_cell_height_px);
        let base_baseline_from_top_px = base_cell_height_px - base_baseline_from_bottom_px;
        let baseline_px =
            (base_baseline_from_top_px + (cell_height_px - base_cell_height_px) / 2.0).round();
        let baseline = baseline_px.clamp(0.0, cell_height_px) / scale;

        let underline_pos = f64::from(dw_metrics.underlinePosition) * size / units_per_em;
        let underline_thick =
            (f64::from(dw_metrics.underlineThickness) * size / units_per_em).max(0.0);
        let underline_offset = snap(baseline - underline_pos, scale);
        let underline_thickness = (underline_thick * scale).round().max(1.0) / scale;

        let x_height = if dw_metrics.xHeight > 0 {
            f64::from(dw_metrics.xHeight) * size / units_per_em
        } else {
            ascent * 0.5
        };
        let strike_offset = snap(baseline - x_height / 2.0, scale);

        // SAFETY: `IsColorFont` and `IsMonospacedFont` read immutable face metadata.
        let colour = unsafe { face.IsColorFont().as_bool() };
        let monospace = unsafe { face.IsMonospacedFont().as_bool() };

        Self {
            face,
            dw_family,
            family,
            size,
            scale,
            line_height,
            cell_width,
            cell_height,
            baseline,
            ascent,
            descent,
            leading,
            underline_offset,
            underline_thickness,
            strike_offset,
            colour,
            monospace,
            units_per_em,
            weight,
        }
    }

    pub(crate) fn face(&self) -> &IDWriteFontFace3 {
        &self.face
    }

    pub(crate) fn em_size_px(&self) -> f32 {
        (self.size * self.scale) as f32
    }

    pub(crate) fn clone_with_style(&self, bold: bool, italic: bool) -> Option<Self> {
        let family = self.dw_family.as_ref()?;
        let weight = if bold {
            DWRITE_FONT_WEIGHT_BOLD
        } else {
            self.weight
        };
        let style = if italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        // SAFETY: `GetFirstMatchingFont` queries the family for the requested style cut.
        let dw_font =
            unsafe { family.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, style) }.ok()?;
        let base_face = unsafe { dw_font.CreateFontFace() }.ok()?;
        let face = base_face.cast::<IDWriteFontFace3>().ok()?;
        Some(Self::from_dwrite_face_inner(
            face,
            Some(family.clone()),
            self.family.clone(),
            self.size,
            self.scale,
            1.0,
            weight,
        ))
    }

    pub(crate) fn clone_regular_variant(&self) -> Self {
        Self::from_dwrite_face_inner(
            self.face.clone(),
            self.dw_family.clone(),
            self.family.clone(),
            self.size,
            self.scale,
            1.0,
            self.weight,
        )
    }

    pub(crate) fn glyph_advance_px(&self, glyph: u16) -> f32 {
        let mut metrics = DWRITE_GLYPH_METRICS::default();
        let base: &IDWriteFontFace = &self.face;
        // SAFETY: `glyph` and `metrics` point to 1 element each.
        if unsafe { base.GetDesignGlyphMetrics(&glyph, 1, &mut metrics, false) }.is_err() {
            return (self.cell_width * self.scale) as f32;
        }
        (f64::from(metrics.advanceWidth) * self.size * self.scale / self.units_per_em) as f32
    }

    /// Returns `(left, bottom, right, top)` in points relative to baseline origin,
    /// using y-up coordinates (`top > bottom`) so callers share the exact CoreText box math.
    pub(crate) fn glyph_box_pt(&self, glyph: u16) -> Option<(f64, f64, f64, f64)> {
        let mut gm = DWRITE_GLYPH_METRICS::default();
        let base: &IDWriteFontFace = &self.face;
        // SAFETY: 1-element glyph index and out-struct.
        unsafe { base.GetDesignGlyphMetrics(&glyph, 1, &mut gm, false) }.ok()?;
        let scale = self.size / self.units_per_em;
        let left = f64::from(gm.leftSideBearing) * scale;
        let right = f64::from(gm.advanceWidth as i32 - gm.rightSideBearing) * scale;
        let top = f64::from(gm.verticalOriginY - gm.topSideBearing) * scale;
        let bottom =
            f64::from(gm.verticalOriginY - gm.advanceHeight as i32 + gm.bottomSideBearing) * scale;
        Some((left, bottom, right.max(left), top.max(bottom)))
    }

    pub fn is_colour(&self) -> bool {
        self.colour
    }

    pub fn is_grid_suitable(&self) -> bool {
        if self.colour {
            return false;
        }
        self.monospace || has_fixed_printable_ascii_advance(&self.face, self.size, self.units_per_em)
    }

    pub fn family(&self) -> &str {
        &self.family
    }

    pub fn size(&self) -> f64 {
        self.size
    }

    pub fn scale(&self) -> f64 {
        self.scale
    }

    pub fn line_height(&self) -> f64 {
        self.line_height
    }

    pub fn cell_width(&self) -> f64 {
        self.cell_width
    }

    pub fn cell_height(&self) -> f64 {
        self.cell_height
    }

    pub fn cell_height_for_line_height(&self, line_height: f64) -> f64 {
        cell_height_for(
            self.ascent + self.descent + self.leading,
            self.scale,
            line_height,
        )
    }

    pub fn baseline(&self) -> f64 {
        self.baseline
    }

    pub fn ascent(&self) -> f64 {
        self.ascent
    }

    pub fn descent(&self) -> f64 {
        self.descent
    }

    pub fn leading(&self) -> f64 {
        self.leading
    }

    pub fn underline_offset(&self) -> f64 {
        self.underline_offset
    }

    pub fn underline_thickness(&self) -> f64 {
        self.underline_thickness
    }

    pub fn strike_offset(&self) -> f64 {
        self.strike_offset
    }

    pub fn glyph(&self, c: char) -> Option<u16> {
        let cp = u32::from(c);
        let mut glyph = 0u16;
        let base: &IDWriteFontFace = &self.face;
        // SAFETY: `cp` and `glyph` are 1-element buffers.
        let ok = unsafe { base.GetGlyphIndices(&cp, 1, &mut glyph) }.is_ok();
        (ok && glyph != 0).then_some(glyph)
    }

    pub fn text_width(&self, text: &str) -> f64 {
        text.chars().map(|c| self.advance(c)).sum()
    }

    #[inline]
    pub fn advance(&self, c: char) -> f64 {
        if c.is_ascii() {
            return self.cell_width;
        }
        advance_of(&self.face, c, self.size, self.units_per_em).unwrap_or(self.cell_width)
    }
}

fn map_coretext_weight(weight: f64) -> DWRITE_FONT_WEIGHT {
    // CoreText: 0.0 = 400 (Regular), 0.23 = 500 (Medium), 0.3 = 600 (SemiBold), 0.4 = 700 (Bold).
    let css = if weight <= 0.0 {
        (400.0 + weight * 750.0).round()
    } else if weight <= 0.3 {
        (400.0 + (weight / 0.3) * 200.0).round()
    } else {
        (600.0 + ((weight - 0.3) / 0.1) * 100.0).round()
    };
    DWRITE_FONT_WEIGHT(css.clamp(100.0, 900.0) as i32)
}

fn open_dw_family_font(
    name: &str,
    weight: DWRITE_FONT_WEIGHT,
    italic: bool,
) -> Result<(IDWriteFontFamily, IDWriteFont, String), FontError> {
    let collection = system_font_collection()?;
    let mut wide: Vec<u16> = name.encode_utf16().collect();
    wide.push(0);
    let mut index = 0u32;
    let mut exists = BOOL::from(false);
    // SAFETY: `wide` is NUL-terminated UTF-16.
    unsafe { collection.FindFamilyName(PCWSTR(wide.as_ptr()), &mut index, &mut exists) }
        .map_err(|_| FontError::NoneAvailable)?;
    if !exists.as_bool() {
        // Fallback prefix match across installed families (e.g. "JetBrainsMonoNL" -> "JetBrains Mono NL").
        let count = unsafe { collection.GetFontFamilyCount() };
        let mut matched = None;
        for i in 0..count {
            let Ok(fam) = (unsafe { collection.GetFontFamily(i) }) else {
                continue;
            };
            if let Some(fam_name) = family_name(&fam)
                && family_matches(name, &fam_name)
            {
                matched = Some((fam, fam_name));
                break;
            }
        }
        let (fam, resolved) = matched.ok_or(FontError::NoneAvailable)?;
        let style = if italic {
            DWRITE_FONT_STYLE_ITALIC
        } else {
            DWRITE_FONT_STYLE_NORMAL
        };
        let font = unsafe { fam.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, style) }
            .map_err(|_| FontError::NoneAvailable)?;
        return Ok((fam, font, resolved));
    }

    // SAFETY: `exists` was true so `index` is valid.
    let fam = unsafe { collection.GetFontFamily(index) }.map_err(|_| FontError::NoneAvailable)?;
    let resolved = family_name(&fam).unwrap_or_else(|| name.to_owned());
    if !family_matches(name, &resolved) {
        return Err(FontError::NoneAvailable);
    }
    let style = if italic {
        DWRITE_FONT_STYLE_ITALIC
    } else {
        DWRITE_FONT_STYLE_NORMAL
    };
    // SAFETY: queries matching weight/style from the resolved family.
    let font = unsafe { fam.GetFirstMatchingFont(weight, DWRITE_FONT_STRETCH_NORMAL, style) }
        .map_err(|_| FontError::NoneAvailable)?;
    Ok((fam, font, resolved))
}

fn family_name(family: &IDWriteFontFamily) -> Option<String> {
    // SAFETY: `GetFamilyNames` returns localized family name strings.
    let names: IDWriteLocalizedStrings = unsafe { family.GetFamilyNames() }.ok()?;
    let mut index = 0u32;
    let mut exists = BOOL::from(false);
    let en_us: [u16; 6] = [b'e' as u16, b'n' as u16, b'-' as u16, b'u' as u16, b's' as u16, 0];
    // SAFETY: `en_us` is NUL-terminated.
    let _ = unsafe { names.FindLocaleName(PCWSTR(en_us.as_ptr()), &mut index, &mut exists) };
    if !exists.as_bool() {
        // SAFETY: `GetCount` returns number of localized entries.
        if unsafe { names.GetCount() } == 0 {
            return None;
        }
        index = 0;
    }
    // SAFETY: `index` is valid.
    let len = unsafe { names.GetStringLength(index) }.ok()?;
    let mut buf = vec![0u16; len as usize + 1];
    // SAFETY: `buf` holds `len + 1` elements for the string plus NUL.
    unsafe { names.GetString(index, &mut buf) }.ok()?;
    Some(String::from_utf16_lossy(&buf[..len as usize]))
}

fn advance_of(face: &IDWriteFontFace3, c: char, size: f64, units_per_em: f64) -> Option<f64> {
    let cp = u32::from(c);
    let mut glyph = 0u16;
    let base: &IDWriteFontFace = face;
    // SAFETY: 1-element buffers.
    unsafe { base.GetGlyphIndices(&cp, 1, &mut glyph) }.ok()?;
    if glyph == 0 {
        return None;
    }
    let mut gm = DWRITE_GLYPH_METRICS::default();
    // SAFETY: 1-element buffers.
    unsafe { base.GetDesignGlyphMetrics(&glyph, 1, &mut gm, false) }.ok()?;
    let adv = f64::from(gm.advanceWidth) * size / units_per_em;
    (adv > 0.0).then_some(adv)
}

fn has_fixed_printable_ascii_advance(
    face: &IDWriteFontFace3,
    size: f64,
    units_per_em: f64,
) -> bool {
    let Some(expected) = advance_of(face, ' ', size, units_per_em) else {
        return false;
    };
    let tolerance = (expected.abs() * 1e-4).max(1e-6);
    ('!'..='~').all(|c| {
        advance_of(face, c, size, units_per_em)
            .is_some_and(|advance| (advance - expected).abs() <= tolerance)
    })
}
