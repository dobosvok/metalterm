//! DirectWrite / Direct2D / WIC single-glyph rasterization for Windows.

use std::cell::OnceCell;

use windows_numerics::Vector2;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1CreateFactory, ID2D1Factory, ID2D1RenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_GLYPH_OFFSET, DWRITE_GLYPH_RUN, DWRITE_MATRIX, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_TEXTURE_CLEARTYPE_3x1, IDWriteFactory,
    IDWriteFactory2, IDWriteFontFace,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPRGBA, IWICImagingFactory,
    WICBitmapCacheOnLoad,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::Interface;

use super::{ColourGlyph, EXTRA_TOP_PAD, PAD, RasterGlyph, SUBPIXEL_BUCKETS};
use crate::font::{Font, dwrite_factory};

struct GlyphBox {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    scale: f64,
}

struct ColourBackend {
    wic: IWICImagingFactory,
    d2d: ID2D1Factory,
}

pub struct Rasterizer {
    colour: OnceCell<Option<ColourBackend>>,
}

impl Default for Rasterizer {
    fn default() -> Self {
        Self::new()
    }
}

impl Rasterizer {
    pub fn new() -> Self {
        Self {
            colour: OnceCell::new(),
        }
    }

    fn colour_backend(&self) -> Option<&ColourBackend> {
        self.colour
            .get_or_init(|| {
                // SAFETY: COM apartment init on first colour glyph; harmless if already initialized.
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                // SAFETY: standard WIC factory creation.
                let wic: IWICImagingFactory = unsafe {
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                }
                .ok()?;
                // SAFETY: single-threaded D2D1 factory for WIC bitmap targets.
                let d2d: ID2D1Factory =
                    unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None) }.ok()?;
                Some(ColourBackend { wic, d2d })
            })
            .as_ref()
    }

    pub fn rasterize(&self, font: &Font, glyph: u16, bucket: u8) -> Option<RasterGlyph> {
        let subpixel = f32::from(bucket % SUBPIXEL_BUCKETS) / f32::from(SUBPIXEL_BUCKETS);
        self.rasterize_single_glyph(font, glyph, subpixel)
    }

    pub fn rasterize_cluster(&self, parts: &[(&Font, u16)], bucket: u8) -> Option<RasterGlyph> {
        if parts.is_empty() {
            return None;
        }
        if parts.len() == 1 {
            return self.rasterize(parts[0].0, parts[0].1, bucket);
        }
        let subpixel = f32::from(bucket % SUBPIXEL_BUCKETS) / f32::from(SUBPIXEL_BUCKETS);
        let mut rasters = Vec::with_capacity(parts.len());
        for &(font, glyph) in parts {
            if let Some(rg) = self.rasterize_single_glyph(font, glyph, subpixel)
                && !rg.is_blank()
            {
                rasters.push(rg);
            }
        }
        composite_coverage(&rasters)
    }

    pub fn rasterize_shaped(&self, font: &Font, text: &[char], bucket: u8) -> Option<RasterGlyph> {
        if text.is_empty() {
            return None;
        }
        let subpixel = f32::from(bucket % SUBPIXEL_BUCKETS) / f32::from(SUBPIXEL_BUCKETS);
        let mut pen_x = 0.0f32;
        let mut rasters = Vec::new();
        for &c in text {
            let Some(glyph) = font.glyph(c) else {
                continue;
            };
            let total_x = pen_x + subpixel;
            let dx_int = total_x.floor() as i32;
            let dx_frac = total_x - dx_int as f32;
            if let Some(mut rg) = self.rasterize_single_glyph(font, glyph, dx_frac)
                && !rg.is_blank()
            {
                rg.left += dx_int;
                rasters.push(rg);
            }
            pen_x += font.glyph_advance_px(glyph);
        }
        composite_coverage(&rasters)
    }

    fn rasterize_single_glyph(
        &self,
        font: &Font,
        glyph: u16,
        subpixel_dx: f32,
    ) -> Option<RasterGlyph> {
        let factory = dwrite_factory().ok()?;
        let base_face: &IDWriteFontFace = font.face();
        let glyph_indices = [glyph];
        let glyph_advances = [0.0f32];
        let glyph_offsets = [DWRITE_GLYPH_OFFSET::default()];
        let mut run = DWRITE_GLYPH_RUN {
            fontFace: std::mem::ManuallyDrop::new(Some(base_face.clone())),
            fontEmSize: font.em_size_px(),
            glyphCount: 1,
            glyphIndices: glyph_indices.as_ptr(),
            glyphAdvances: glyph_advances.as_ptr(),
            glyphOffsets: glyph_offsets.as_ptr(),
            isSideways: false.into(),
            bidiLevel: 0,
        };
        let transform = DWRITE_MATRIX {
            m11: 1.0,
            m12: 0.0,
            m21: 0.0,
            m22: 1.0,
            dx: subpixel_dx,
            dy: 0.0,
        };
        let base_factory: &IDWriteFactory = &factory;
        // SAFETY: `run` references valid stack slices and borrowed `IDWriteFontFace`.
        let analysis = unsafe {
            base_factory.CreateGlyphRunAnalysis(
                &run,
                1.0,
                Some(&transform),
                DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                DWRITE_MEASURING_MODE_NATURAL,
                0.0,
                0.0,
            )
        };
        // SAFETY: `CreateGlyphRunAnalysis` is done reading `run.fontFace`.
        unsafe { std::mem::ManuallyDrop::drop(&mut run.fontFace) };
        let analysis = analysis.ok()?;
        let bounds: RECT = unsafe { analysis.GetAlphaTextureBounds(DWRITE_TEXTURE_CLEARTYPE_3x1) }
            .ok()?;
        let raw_w = bounds.right - bounds.left;
        let raw_h = bounds.bottom - bounds.top;
        if raw_w <= 0 || raw_h <= 0 || raw_w > 4094 || raw_h > 4094 {
            return None;
        }
        let rgb_len = (raw_w as usize) * (raw_h as usize) * 3;
        let mut rgb = vec![0u8; rgb_len];
        // SAFETY: `rgb` matches `bounds` size * 3 bytes for `CLEARTYPE_3x1`.
        unsafe { analysis.CreateAlphaTexture(DWRITE_TEXTURE_CLEARTYPE_3x1, &bounds, &mut rgb) }
            .ok()?;

        let pad_w = (raw_w as u32) + (PAD as u32) * 2;
        let pad_h = (raw_h as u32) + (PAD as u32) * 2;
        let mut coverage = vec![0u8; (pad_w as usize) * (pad_h as usize)];
        for y in 0..raw_h as usize {
            for x in 0..raw_w as usize {
                let src = (y * (raw_w as usize) + x) * 3;
                let avg = ((u16::from(rgb[src])
                    + u16::from(rgb[src + 1])
                    + u16::from(rgb[src + 2])
                    + 1)
                    / 3) as u8;
                let dst = (y + PAD as usize) * (pad_w as usize) + (x + PAD as usize);
                coverage[dst] = avg;
            }
        }
        Some(RasterGlyph {
            coverage,
            width: pad_w,
            height: pad_h,
            left: bounds.left - PAD,
            top: bounds.top - PAD,
        })
    }

    pub fn rasterize_colour(&self, font: &Font, glyph: u16) -> Option<ColourGlyph> {
        self.rasterize_colour_cluster(&[(font, glyph)])
    }

    pub fn rasterize_colour_cluster(&self, parts: &[(&Font, u16)]) -> Option<ColourGlyph> {
        let GlyphBox {
            left,
            top,
            width,
            height,
            scale,
        } = Self::glyph_box(parts)?;
        let items: Vec<(&Font, u16, f32, f32)> = parts
            .iter()
            .map(|&(font, glyph)| (font, glyph, -left as f32, top as f32))
            .collect();
        self.render_colour_items(&items, left, top, width, height, scale)
    }

    pub fn rasterize_colour_shaped(&self, font: &Font, text: &[char]) -> Option<ColourGlyph> {
        if text.is_empty() {
            return None;
        }
        let mut glyphs = Vec::with_capacity(text.len());
        let mut pen_x = 0.0f64;
        let scale = font.scale();
        let (mut min_x, mut min_y) = (f64::MAX, f64::MAX);
        let (mut max_x, mut max_y) = (f64::MIN, f64::MIN);
        for &c in text {
            let Some(glyph) = font.glyph(c) else {
                continue;
            };
            let (gl, gb, gr, gt) = font.glyph_box_pt(glyph)?;
            min_x = min_x.min(gl + pen_x);
            min_y = min_y.min(gb);
            max_x = max_x.max(gr + pen_x);
            max_y = max_y.max(gt);
            glyphs.push((font, glyph, pen_x));
            pen_x += f64::from(font.glyph_advance_px(glyph)) / scale;
        }
        if glyphs.is_empty() {
            return None;
        }
        let left = (min_x * scale).floor() as i32 - PAD;
        let right = (max_x * scale).ceil() as i32 + PAD + 1;
        let bottom = (min_y * scale).floor() as i32 - PAD;
        let top = (max_y * scale).ceil() as i32 + PAD + EXTRA_TOP_PAD;
        let width = (right - left) as u32;
        let height = (top - bottom) as u32;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return None;
        }
        let items: Vec<(&Font, u16, f32, f32)> = glyphs
            .into_iter()
            .map(|(f, g, ox)| (f, g, (ox * scale) as f32 - left as f32, top as f32))
            .collect();
        self.render_colour_items(&items, left, top, width, height, scale)
    }

    fn glyph_box(parts: &[(&Font, u16)]) -> Option<GlyphBox> {
        let (first_font, _) = *parts.first()?;
        let scale = first_font.scale();
        let (mut min_x, mut min_y) = (f64::MAX, f64::MAX);
        let (mut max_x, mut max_y) = (f64::MIN, f64::MIN);
        for &(font, glyph) in parts {
            let (gl, gb, gr, gt) = font.glyph_box_pt(glyph)?;
            min_x = min_x.min(gl);
            min_y = min_y.min(gb);
            max_x = max_x.max(gr);
            max_y = max_y.max(gt);
        }
        let left = (min_x * scale).floor() as i32 - PAD;
        let right = (max_x * scale).ceil() as i32 + PAD + 1;
        let bottom = (min_y * scale).floor() as i32 - PAD;
        let top = (max_y * scale).ceil() as i32 + PAD + EXTRA_TOP_PAD;
        let width = (right - left) as u32;
        let height = (top - bottom) as u32;
        if width == 0 || height == 0 || width > 4096 || height > 4096 {
            return None;
        }
        Some(GlyphBox {
            left,
            top,
            width,
            height,
            scale,
        })
    }

    fn render_colour_items(
        &self,
        items: &[(&Font, u16, f32, f32)],
        left: i32,
        top: i32,
        width: u32,
        height: u32,
        _scale: f64,
    ) -> Option<ColourGlyph> {
        let backend = self.colour_backend()?;
        let factory3 = dwrite_factory().ok()?;
        let factory2 = factory3.cast::<IDWriteFactory2>().ok();

        // SAFETY: creating an offscreen WIC bitmap with 32bpp premultiplied RGBA.
        let bitmap = unsafe {
            backend.wic.CreateBitmap(
                width,
                height,
                &GUID_WICPixelFormat32bppPRGBA,
                WICBitmapCacheOnLoad,
            )
        }
        .ok()?;
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_R8G8B8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: `bitmap` and `props` match `DXGI_FORMAT_R8G8B8A8_UNORM` + premultiplied.
        let rt: ID2D1RenderTarget =
            unsafe { backend.d2d.CreateWicBitmapRenderTarget(&bitmap, &props) }.ok()?;
        let white = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        // SAFETY: creating a default brush on `rt`.
        let default_brush = unsafe { rt.CreateSolidColorBrush(&white, None) }.ok()?;

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }

        for &(font, glyph, ox, oy) in items {
            let base_face: &IDWriteFontFace = font.face();
            let glyph_indices = [glyph];
            let glyph_advances = [0.0f32];
            let glyph_offsets = [DWRITE_GLYPH_OFFSET::default()];
            let mut run = DWRITE_GLYPH_RUN {
                fontFace: std::mem::ManuallyDrop::new(Some(base_face.clone())),
                fontEmSize: font.em_size_px(),
                glyphCount: 1,
                glyphIndices: glyph_indices.as_ptr(),
                glyphAdvances: glyph_advances.as_ptr(),
                glyphOffsets: glyph_offsets.as_ptr(),
                isSideways: false.into(),
                bidiLevel: 0,
            };
            let origin = Vector2 { X: ox, Y: oy };
            let mut drew_colour = false;
            if let Some(ref f2) = factory2
                && let Ok(enumerator) = unsafe {
                    f2.TranslateColorGlyphRun(
                        ox,
                        oy,
                        &run,
                        None,
                        DWRITE_MEASURING_MODE_NATURAL,
                        None,
                        0,
                    )
                }
            {
                while let Ok(has_next) = unsafe { enumerator.MoveNext() } {
                    if !has_next.as_bool() {
                        break;
                    }
                    let Ok(layer_ptr) = (unsafe { enumerator.GetCurrentRun() }) else {
                        continue;
                    };
                    if layer_ptr.is_null() {
                        continue;
                    }
                    // SAFETY: `layer_ptr` is owned by `enumerator` until the next `MoveNext`.
                    let layer = unsafe { &*layer_ptr };
                    let brush = if layer.paletteIndex == 0xFFFF {
                        default_brush.clone()
                    } else {
                        let c = D2D1_COLOR_F {
                            r: layer.runColor.r,
                            g: layer.runColor.g,
                            b: layer.runColor.b,
                            a: layer.runColor.a,
                        };
                        unsafe { rt.CreateSolidColorBrush(&c, None) }
                            .unwrap_or_else(|_| default_brush.clone())
                    };
                    let layer_origin = Vector2 {
                        X: layer.baselineOriginX,
                        Y: layer.baselineOriginY,
                    };
                    // SAFETY: `layer.glyphRun` is a valid DirectWrite glyph run for this step.
                    unsafe {
                        rt.DrawGlyphRun(
                            layer_origin,
                            &layer.glyphRun,
                            &brush,
                            DWRITE_MEASURING_MODE_NATURAL,
                        );
                    }
                    drew_colour = true;
                }
            }
            if !drew_colour {
                // SAFETY: fallback single-layer draw.
                unsafe {
                    rt.DrawGlyphRun(
                        origin,
                        &run,
                        &default_brush,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            // SAFETY: DirectWrite/Direct2D calls using `run` are complete for this item.
            unsafe { std::mem::ManuallyDrop::drop(&mut run.fontFace) };
        }

        if unsafe { rt.EndDraw(None, None) }.is_err() {
            return None;
        }

        let stride = width * 4;
        let mut pixels = vec![0u8; (stride as usize) * (height as usize)];
        // SAFETY: `pixels` holds `stride * height` bytes matching `bitmap` size.
        unsafe { bitmap.CopyPixels(std::ptr::null(), stride, &mut pixels) }.ok()?;

        Some(
            ColourGlyph {
                pixels,
                width,
                height,
                left,
                top: -top,
            }
            .trim_spare_top_guard(),
        )
    }
}

fn composite_coverage(rasters: &[RasterGlyph]) -> Option<RasterGlyph> {
    if rasters.is_empty() {
        return None;
    }
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for r in rasters {
        min_x = min_x.min(r.left);
        min_y = min_y.min(r.top);
        max_x = max_x.max(r.left + r.width as i32);
        max_y = max_y.max(r.top + r.height as i32);
    }
    let width = (max_x - min_x) as u32;
    let height = (max_y - min_y) as u32;
    if width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let mut coverage = vec![0u8; (width as usize) * (height as usize)];
    for r in rasters {
        let dx = (r.left - min_x) as usize;
        let dy = (r.top - min_y) as usize;
        for y in 0..r.height as usize {
            for x in 0..r.width as usize {
                let src = r.coverage[y * (r.width as usize) + x];
                let dst_idx = (dy + y) * (width as usize) + (dx + x);
                coverage[dst_idx] = coverage[dst_idx].max(src);
            }
        }
    }
    Some(
        RasterGlyph {
            coverage,
            width,
            height,
            left: min_x,
            top: min_y,
        }
        .trim_spare_top_guard(),
    )
}
