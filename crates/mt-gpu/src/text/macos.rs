//! macOS Metal GPU text, shape, UI-text, and decay resources.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLDevice, MTLOrigin, MTLPixelFormat, MTLPrimitiveType,
    MTLRegion, MTLRenderCommandEncoder, MTLRenderPipelineState, MTLResource, MTLResourceOptions,
    MTLSize, MTLStorageMode, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use mt_atlas::{ATLAS_SIZE, Atlas, ColourUpload, GlyphEntry, Upload};

use super::{CursorQuad, FRAMES_IN_FLIGHT};
use crate::context::Pipelines;
use crate::gpu::{Gpu, GpuError};
use crate::grid::{CellInstance, RULE_INSTANCES_PER_CELL, RowInfo, Uniforms};
use crate::shape::{ShapeInstance, ShapeUniforms};
use crate::uitext::{UiGlyphInstance, UiTextUniforms};

type Buffer = Retained<ProtocolObject<dyn MTLBuffer>>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;

/// One per-frame instance ring, guarded by a generation.
struct InstanceRing {
    buffers: Vec<Buffer>,
    capacity: usize,
    counts: [usize; FRAMES_IN_FLIGHT],
    generations: [u64; FRAMES_IN_FLIGHT],
    label: &'static str,
    stride: usize,
}

impl InstanceRing {
    fn new<T>(gpu: &Gpu, capacity: usize, label: &'static str) -> Result<Self, GpuError> {
        let stride = size_of::<T>();
        let buffers = (0..FRAMES_IN_FLIGHT)
            .map(|slot| make_buffer(gpu, capacity * stride, &format!("{label}.{slot}")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            buffers,
            capacity,
            counts: [0; FRAMES_IN_FLIGHT],
            generations: [u64::MAX; FRAMES_IN_FLIGHT],
            label,
            stride,
        })
    }

    fn sync<T: Copy>(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        data: &[T],
        generation: u64,
    ) -> Result<u32, GpuError> {
        debug_assert_eq!(
            self.stride,
            size_of::<T>(),
            "{} ring got a foreign type",
            self.label
        );
        let slot = slot % FRAMES_IN_FLIGHT;
        if self.generations[slot] == generation {
            return Ok(0);
        }
        if data.len() > self.capacity {
            let capacity = data.len().next_power_of_two();
            for (index, buffer) in self.buffers.iter_mut().enumerate() {
                *buffer = make_buffer(
                    gpu,
                    capacity * self.stride,
                    &format!("{}.{index}", self.label),
                )?;
            }
            self.capacity = capacity;
            self.generations.fill(u64::MAX);
        }
        unsafe {
            std::ptr::copy_nonoverlapping(
                data.as_ptr(),
                self.buffers[slot].contents().as_ptr().cast::<T>(),
                data.len(),
            );
        }
        self.counts[slot] = data.len();
        self.generations[slot] = generation;
        Ok(std::mem::size_of_val(data) as u32)
    }

    #[inline]
    fn count(&self, slot: usize) -> usize {
        self.counts[slot % FRAMES_IN_FLIGHT]
    }

    #[inline]
    fn buffer(&self, slot: usize) -> &Buffer {
        &self.buffers[slot % FRAMES_IN_FLIGHT]
    }
}

pub struct TextResources {
    pub atlas_texture: Texture,
    pub colour_texture: Option<Texture>,
    colour_staging: Vec<Buffer>,
    colour_staging_capacities: [usize; FRAMES_IN_FLIGHT],
    glyph_buffers: Vec<Buffer>,
    glyph_capacities: [usize; FRAMES_IN_FLIGHT],
    glyph_uploaded: [usize; FRAMES_IN_FLIGHT],
    row_buffers: Vec<Buffer>,
    row_capacities: [usize; FRAMES_IN_FLIGHT],
    ul_buffers: Vec<Buffer>,
    ul_capacities: [usize; FRAMES_IN_FLIGHT],
    instances: Vec<Buffer>,
    instance_capacity: usize,
    bg_pipeline: Pipeline,
    rule_pipeline: Pipeline,
    gutter_pipeline: Pipeline,
    glyph_pipeline: Pipeline,
    cursor_pipeline: Pipeline,
    dim_pipeline: Pipeline,
    ui_text_pipeline: Pipeline,
    shape_pipeline: Pipeline,
    shapes: InstanceRing,
    ui_glyphs: InstanceRing,
    top_shapes: InstanceRing,
    top_glyphs: InstanceRing,
    decay_pipeline: Pipeline,
    decay_buffers: Vec<Buffer>,
    decay_generations: [u64; FRAMES_IN_FLIGHT],
    decay_counts: [usize; FRAMES_IN_FLIGHT],
    atlas_staging: Vec<Buffer>,
    atlas_staging_capacities: [usize; FRAMES_IN_FLIGHT],
    bytes_uploaded: u32,
}

impl TextResources {
    pub fn new(gpu: &Gpu, pipelines: &Pipelines, atlas_texture: Texture) -> Result<Self, GpuError> {
        let bg_pipeline = pipelines.bg.clone();
        let rule_pipeline = pipelines.rule.clone();
        let gutter_pipeline = pipelines.gutter.clone();
        let glyph_pipeline = pipelines.glyph.clone();
        let cursor_pipeline = pipelines.cursor.clone();
        let dim_pipeline = pipelines.dim.clone();
        let decay_pipeline = pipelines.decay.clone();
        let ui_text_pipeline = pipelines.ui_text.clone();
        let shape_pipeline = pipelines.shape.clone();
        let shapes = InstanceRing::new::<ShapeInstance>(gpu, 256, "mt.shapes")?;
        let ui_glyphs = InstanceRing::new::<UiGlyphInstance>(gpu, 256, "mt.uitext")?;
        let top_shapes = InstanceRing::new::<ShapeInstance>(gpu, 64, "mt.top.shapes")?;
        let top_glyphs = InstanceRing::new::<UiGlyphInstance>(gpu, 512, "mt.top.uitext")?;
        let mut decay_buffers = Vec::with_capacity(FRAMES_IN_FLIGHT);
        for slot in 0..FRAMES_IN_FLIGHT {
            decay_buffers.push(make_buffer(
                gpu,
                crate::decay::POOL * size_of::<crate::decay::Particle>(),
                &format!("mt.decay.{slot}"),
            )?);
        }
        let atlas_staging_capacity = 64 * 1024;
        let atlas_staging = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                make_buffer(
                    gpu,
                    atlas_staging_capacity,
                    &format!("mt.atlas.staging.{i}"),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;

        let colour_staging = (0..FRAMES_IN_FLIGHT)
            .map(|i| make_buffer(gpu, 0, &format!("mt.colour.staging.{i}")))
            .collect::<Result<Vec<_>, _>>()?;

        let glyph_capacity = 1024;
        let row_capacity = 256;
        let instance_capacity = 8192;

        let glyph_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                make_buffer(
                    gpu,
                    glyph_capacity * size_of::<GlyphEntry>(),
                    &format!("mt.glyphs.{i}"),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let row_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                make_buffer(
                    gpu,
                    row_capacity * size_of::<RowInfo>(),
                    &format!("mt.rows.{i}"),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let ul_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|i| make_buffer(gpu, size_of::<u32>(), &format!("mt.ulcolours.{i}")))
            .collect::<Result<Vec<_>, _>>()?;
        let instances = (0..FRAMES_IN_FLIGHT)
            .map(|i| {
                make_buffer(
                    gpu,
                    instance_capacity * size_of::<CellInstance>(),
                    &format!("mt.cells.{i}"),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            atlas_texture,
            colour_texture: None,
            colour_staging,
            colour_staging_capacities: [0; FRAMES_IN_FLIGHT],
            glyph_buffers,
            glyph_capacities: [glyph_capacity; FRAMES_IN_FLIGHT],
            glyph_uploaded: [0; FRAMES_IN_FLIGHT],
            row_buffers,
            row_capacities: [row_capacity; FRAMES_IN_FLIGHT],
            ul_buffers,
            ul_capacities: [1; FRAMES_IN_FLIGHT],
            instances,
            instance_capacity,
            bg_pipeline,
            rule_pipeline,
            gutter_pipeline,
            glyph_pipeline,
            cursor_pipeline,
            dim_pipeline,
            ui_text_pipeline,
            shape_pipeline,
            shapes,
            ui_glyphs,
            top_shapes,
            top_glyphs,
            decay_pipeline,
            decay_buffers,
            decay_generations: [u64::MAX; FRAMES_IN_FLIGHT],
            decay_counts: [0; FRAMES_IN_FLIGHT],
            atlas_staging,
            atlas_staging_capacities: [atlas_staging_capacity; FRAMES_IN_FLIGHT],
            bytes_uploaded: 0,
        })
    }

    pub fn begin_frame(&mut self) {
        self.bytes_uploaded = 0;
    }

    pub fn bytes_uploaded(&self) -> u32 {
        self.bytes_uploaded
    }

    pub fn upload_atlas(
        &mut self,
        gpu: &Gpu,
        encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
        uploads: &[Upload],
    ) -> bool {
        self.upload_atlas_for_slot(gpu, encoder, 0, uploads)
    }

    pub fn upload_atlas_for_slot(
        &mut self,
        gpu: &Gpu,
        encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
        slot: usize,
        uploads: &[Upload],
    ) -> bool {
        if uploads.is_empty() {
            return false;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        const ALIGNMENT: usize = 256;
        let aligned = |n: usize| (n + ALIGNMENT - 1) & !(ALIGNMENT - 1);
        let needed: usize = uploads
            .iter()
            .map(|upload| aligned(upload.coverage.len()))
            .sum();
        if needed > self.atlas_staging_capacities[slot] {
            let capacity = needed.next_power_of_two();
            let Ok(staging) = make_buffer(gpu, capacity, &format!("mt.atlas.staging.{slot}"))
            else {
                return false;
            };
            self.atlas_staging[slot] = staging;
            self.atlas_staging_capacities[slot] = capacity;
        }

        let staging = &self.atlas_staging[slot];
        let mut offset = 0;
        for upload in uploads {
            let len = upload.coverage.len();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    upload.coverage.as_ptr(),
                    staging.contents().as_ptr().cast::<u8>().add(offset),
                    len,
                );
                encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    staging,
                    offset,
                    upload.width as usize,
                    len,
                    MTLSize { width: upload.width as usize, height: upload.height as usize, depth: 1 },
                    &self.atlas_texture,
                    0,
                    0,
                    MTLOrigin { x: upload.x as usize, y: upload.y as usize, z: 0 },
                );
            }
            self.bytes_uploaded = self.bytes_uploaded.saturating_add(len as u32);
            offset += aligned(len);
        }
        true
    }

    pub fn sync_glyph_table(&mut self, gpu: &Gpu, atlas: &Atlas) -> Result<(), GpuError> {
        self.sync_glyph_table_for_slot(gpu, 0, atlas)
    }

    pub fn sync_glyph_table_for_slot(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        atlas: &Atlas,
    ) -> Result<(), GpuError> {
        let slot = slot % FRAMES_IN_FLIGHT;
        let entries = atlas.entries();
        if entries.len() <= self.glyph_uploaded[slot] {
            return Ok(());
        }
        if entries.len() > self.glyph_capacities[slot] {
            let capacity = entries.len().next_power_of_two();
            self.glyph_buffers[slot] = make_buffer(
                gpu,
                capacity * size_of::<GlyphEntry>(),
                &format!("mt.glyphs.{slot}"),
            )?;
            self.glyph_capacities[slot] = capacity;
            self.glyph_uploaded[slot] = 0;
        }

        let start = self.glyph_uploaded[slot];
        let count = entries.len() - start;
        let bytes = count * size_of::<GlyphEntry>();
        unsafe {
            let dst = self.glyph_buffers[slot]
                .contents()
                .as_ptr()
                .cast::<GlyphEntry>()
                .add(start);
            std::ptr::copy_nonoverlapping(entries[start..].as_ptr(), dst, count);
        }
        self.glyph_uploaded[slot] = entries.len();
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
        Ok(())
    }

    #[must_use]
    pub fn glyph_table_uploaded(&self, slot: usize) -> usize {
        self.glyph_uploaded[slot % FRAMES_IN_FLIGHT]
    }

    pub fn set_atlas_texture(&mut self, texture: Texture) {
        self.atlas_texture = texture;
    }

    fn colour_page(&self) -> &Texture {
        self.colour_texture.as_ref().unwrap_or(&self.atlas_texture)
    }

    pub fn set_colour_texture(&mut self, texture: Option<Texture>) {
        self.colour_texture = texture;
    }

    pub fn upload_colour(
        &mut self,
        gpu: &Gpu,
        encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
        uploads: &[ColourUpload],
    ) -> bool {
        self.upload_colour_for_slot(gpu, encoder, 0, uploads)
    }

    pub fn upload_colour_for_slot(
        &mut self,
        gpu: &Gpu,
        encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
        slot: usize,
        uploads: &[ColourUpload],
    ) -> bool {
        if uploads.is_empty() {
            return false;
        }
        let Some(texture) = self.colour_texture.clone() else {
            return false;
        };
        let slot = slot % FRAMES_IN_FLIGHT;
        const ALIGNMENT: usize = 256;
        let aligned = |n: usize| (n + ALIGNMENT - 1) & !(ALIGNMENT - 1);
        let needed: usize = uploads
            .iter()
            .map(|upload| aligned(upload.pixels.len()))
            .sum();
        if needed > self.colour_staging_capacities[slot] {
            let capacity = needed.next_power_of_two();
            let Ok(staging) = make_buffer(gpu, capacity, &format!("mt.colour.staging.{slot}"))
            else {
                return false;
            };
            self.colour_staging[slot] = staging;
            self.colour_staging_capacities[slot] = capacity;
        }

        let staging = &self.colour_staging[slot];
        let mut offset = 0;
        for upload in uploads {
            let len = upload.pixels.len();
            unsafe {
                std::ptr::copy_nonoverlapping(
                    upload.pixels.as_ptr(),
                    staging.contents().as_ptr().cast::<u8>().add(offset),
                    len,
                );
                encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    staging,
                    offset,
                    upload.width as usize * 4,
                    len,
                    MTLSize { width: upload.width as usize, height: upload.height as usize, depth: 1 },
                    &texture,
                    0,
                    0,
                    MTLOrigin { x: upload.x as usize, y: upload.y as usize, z: 0 },
                );
            }
            self.bytes_uploaded = self.bytes_uploaded.saturating_add(len as u32);
            offset += aligned(len);
        }
        true
    }

    pub fn reset_glyph_tables(&mut self) {
        self.glyph_uploaded.fill(0);
    }

    pub fn write_rows(&mut self, gpu: &Gpu, rows: &[RowInfo]) -> Result<(), GpuError> {
        self.write_rows_for_slot(gpu, 0, rows)
    }

    pub fn write_rows_for_slot(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        rows: &[RowInfo],
    ) -> Result<(), GpuError> {
        let slot = slot % FRAMES_IN_FLIGHT;
        if rows.len() > self.row_capacities[slot] {
            let capacity = rows.len().next_power_of_two();
            self.row_buffers[slot] = make_buffer(
                gpu,
                capacity * size_of::<RowInfo>(),
                &format!("mt.rows.{slot}"),
            )?;
            self.row_capacities[slot] = capacity;
        }
        let bytes = std::mem::size_of_val(rows);
        unsafe {
            std::ptr::copy_nonoverlapping(
                rows.as_ptr(),
                self.row_buffers[slot].contents().as_ptr().cast::<RowInfo>(),
                rows.len(),
            );
        }
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
        Ok(())
    }

    pub fn write_ul_colours_for_slot(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        colours: &[u32],
    ) -> Result<(), GpuError> {
        if colours.is_empty() {
            return Ok(());
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        if colours.len() > self.ul_capacities[slot] {
            let capacity = colours.len().next_power_of_two();
            self.ul_buffers[slot] = make_buffer(
                gpu,
                capacity * size_of::<u32>(),
                &format!("mt.ulcolours.{slot}"),
            )?;
            self.ul_capacities[slot] = capacity;
        }
        unsafe {
            std::ptr::copy_nonoverlapping(
                colours.as_ptr(),
                self.ul_buffers[slot].contents().as_ptr().cast::<u32>(),
                colours.len(),
            );
        }
        self.bytes_uploaded = self
            .bytes_uploaded
            .saturating_add(std::mem::size_of_val(colours) as u32);
        Ok(())
    }

    pub fn write_instance_rows(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        cells: &[CellInstance],
        cols: u16,
        rows: &mut Vec<u16>,
    ) -> Result<(), GpuError> {
        if rows.is_empty() {
            return Ok(());
        }
        self.ensure_instance_capacity(gpu, cells.len())?;
        let cols = usize::from(cols);
        if cols == 0 {
            return Ok(());
        }

        let base = self.instances[slot % FRAMES_IN_FLIGHT]
            .contents()
            .as_ptr()
            .cast::<CellInstance>();

        rows.sort_unstable();
        rows.dedup();

        let mut i = 0;
        while i < rows.len() {
            let first = rows[i];
            let mut last = first;
            while i + 1 < rows.len() && rows[i + 1] == last + 1 {
                i += 1;
                last = rows[i];
            }
            i += 1;

            let start = usize::from(first) * cols;
            let end = ((usize::from(last) + 1) * cols).min(cells.len());
            if start >= end {
                continue;
            }
            let count = end - start;
            unsafe {
                std::ptr::copy_nonoverlapping(cells[start..].as_ptr(), base.add(start), count);
            }
            self.bytes_uploaded = self
                .bytes_uploaded
                .saturating_add((count * size_of::<CellInstance>()) as u32);
        }
        Ok(())
    }

    fn ensure_instance_capacity(&mut self, gpu: &Gpu, len: usize) -> Result<(), GpuError> {
        if len <= self.instance_capacity {
            return Ok(());
        }
        let capacity = len.next_power_of_two();
        for (i, buffer) in self.instances.iter_mut().enumerate() {
            *buffer = make_buffer(
                gpu,
                capacity * size_of::<CellInstance>(),
                &format!("mt.cells.{i}"),
            )?;
        }
        self.instance_capacity = capacity;
        Ok(())
    }

    pub fn write_instances(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        cells: &[CellInstance],
    ) -> Result<(), GpuError> {
        self.ensure_instance_capacity(gpu, cells.len())?;
        let bytes = std::mem::size_of_val(cells);
        unsafe {
            std::ptr::copy_nonoverlapping(
                cells.as_ptr(),
                self.instances[slot % FRAMES_IN_FLIGHT]
                    .contents()
                    .as_ptr()
                    .cast::<CellInstance>(),
                cells.len(),
            );
        }
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
        Ok(())
    }

    pub fn encode_below_text(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        instance_count: usize,
        uniforms: &Uniforms,
    ) -> u32 {
        if instance_count == 0 {
            return 0;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        let cells = &self.instances[slot];
        let row_count = instance_count.div_ceil(uniforms.cols.max(1) as usize);

        self.bind_cell_buffers(encoder, slot, cells, uniforms);

        encoder.setRenderPipelineState(&self.gutter_pipeline);
        unsafe {
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                row_count,
            );
        }
        encoder.setRenderPipelineState(&self.bg_pipeline);
        unsafe {
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                instance_count,
            );
        }
        2
    }

    pub fn encode_text(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        instance_count: usize,
        uniforms: &Uniforms,
        rules: Option<(u16, u16)>,
    ) -> u32 {
        if instance_count == 0 {
            return 0;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        let cells = &self.instances[slot];
        self.bind_cell_buffers(encoder, slot, cells, uniforms);

        encoder.setRenderPipelineState(&self.glyph_pipeline);
        let glyph_instances = if uniforms.keypress_variant == crate::variants::Keypress::Echo.code()
        {
            instance_count * 2
        } else {
            instance_count
        };
        unsafe {
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                glyph_instances,
            );
        }

        let Some((first, last)) = rules else {
            return 1;
        };
        let cols = uniforms.cols.max(1) as usize;
        let last_row = instance_count.div_ceil(cols).saturating_sub(1);
        let (first, last) = (
            usize::from(first).min(last_row),
            usize::from(last).min(last_row),
        );
        if last < first {
            return 1;
        }

        encoder.setRenderPipelineState(&self.rule_pipeline);
        unsafe {
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                (last - first + 1) * cols * RULE_INSTANCES_PER_CELL,
                first * cols * RULE_INSTANCES_PER_CELL,
            );
        }
        2
    }

    pub fn encode_shapes(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture,
    ) -> u32 {
        self.encode_shape_ring(&self.shapes, encoder, slot, uniforms, blue_noise)
    }

    pub fn encode_top_shapes(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture,
    ) -> u32 {
        self.encode_shape_ring(&self.top_shapes, encoder, slot, uniforms, blue_noise)
    }

    pub fn encode_top_shapes_with_alpha_prefix(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture,
        keep_alpha_pipeline: &Pipeline,
        keep_alpha_count: usize,
    ) -> u32 {
        let total = self.top_shapes.count(slot);
        let keep = keep_alpha_count.min(total);
        if keep == 0 {
            return self.encode_shape_ring(&self.top_shapes, encoder, slot, uniforms, blue_noise);
        }

        self.bind_shape_ring(&self.top_shapes, encoder, slot, uniforms, blue_noise);
        let mut draws = self.draw_shape_range(encoder, keep_alpha_pipeline, 0, keep);
        draws += self.draw_shape_range(encoder, &self.shape_pipeline, keep, total - keep);
        draws
    }

    fn encode_shape_ring(
        &self,
        ring: &InstanceRing,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture,
    ) -> u32 {
        let count = ring.count(slot);
        if count == 0 {
            return 0;
        }
        self.bind_shape_ring(ring, encoder, slot, uniforms, blue_noise);
        self.draw_shape_range(encoder, &self.shape_pipeline, 0, count)
    }

    fn bind_shape_ring(
        &self,
        ring: &InstanceRing,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture,
    ) {
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(ring.buffer(slot)), 0, 0);
            encoder.setVertexBytes_length_atIndex(
                std::ptr::NonNull::from(uniforms).cast(),
                size_of::<ShapeUniforms>(),
                1,
            );
            encoder.setFragmentTexture_atIndex(Some(blue_noise), 0);
        }
    }

    fn draw_shape_range(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        pipeline: &Pipeline,
        first: usize,
        count: usize,
    ) -> u32 {
        if count == 0 {
            return 0;
        }
        encoder.setRenderPipelineState(pipeline);
        unsafe {
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                count,
                first,
            );
        }
        1
    }

    pub fn sync_shapes(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        shapes: &[ShapeInstance],
        generation: u64,
    ) -> Result<(), GpuError> {
        self.bytes_uploaded = self
            .bytes_uploaded
            .saturating_add(self.shapes.sync(gpu, slot, shapes, generation)?);
        Ok(())
    }

    pub fn sync_top_shapes(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        shapes: &[ShapeInstance],
        generation: u64,
    ) -> Result<(), GpuError> {
        self.bytes_uploaded = self
            .bytes_uploaded
            .saturating_add(self.top_shapes.sync(gpu, slot, shapes, generation)?);
        Ok(())
    }

    pub fn sync_ui_glyphs(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        run: &[UiGlyphInstance],
        generation: u64,
    ) -> Result<(), GpuError> {
        self.bytes_uploaded = self
            .bytes_uploaded
            .saturating_add(self.ui_glyphs.sync(gpu, slot, run, generation)?);
        Ok(())
    }

    pub fn sync_top_glyphs(
        &mut self,
        gpu: &Gpu,
        slot: usize,
        run: &[UiGlyphInstance],
        generation: u64,
    ) -> Result<(), GpuError> {
        self.bytes_uploaded = self
            .bytes_uploaded
            .saturating_add(self.top_glyphs.sync(gpu, slot, run, generation)?);
        Ok(())
    }

    pub fn encode_ui_text(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        count: usize,
        uniforms: &UiTextUniforms,
    ) -> u32 {
        self.encode_glyph_ring(&self.ui_glyphs, encoder, slot, count, uniforms)
    }

    pub fn encode_top_ui_text(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        count: usize,
        uniforms: &UiTextUniforms,
    ) -> u32 {
        self.encode_glyph_ring(&self.top_glyphs, encoder, slot, count, uniforms)
    }

    fn encode_glyph_ring(
        &self,
        ring: &InstanceRing,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        count: usize,
        uniforms: &UiTextUniforms,
    ) -> u32 {
        let count = count.min(ring.count(slot));
        if count == 0 {
            return 0;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        encoder.setRenderPipelineState(&self.ui_text_pipeline);
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(ring.buffer(slot)), 0, 0);
            encoder.setVertexBuffer_offset_atIndex(Some(&self.glyph_buffers[slot]), 0, 1);
            encoder.setVertexBytes_length_atIndex(
                std::ptr::NonNull::from(uniforms).cast(),
                size_of::<UiTextUniforms>(),
                2,
            );
            encoder.setFragmentBytes_length_atIndex(
                std::ptr::NonNull::from(uniforms).cast(),
                size_of::<UiTextUniforms>(),
                2,
            );
            encoder.setFragmentTexture_atIndex(Some(&self.atlas_texture), 0);
            encoder.setFragmentTexture_atIndex(Some(self.colour_page()), 1);
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                count,
            );
        }
        1
    }

    fn bind_cell_buffers(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        cells: &Buffer,
        uniforms: &Uniforms,
    ) {
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(cells), 0, 0);
            encoder.setVertexBuffer_offset_atIndex(Some(&self.glyph_buffers[slot]), 0, 1);
            encoder.setVertexBuffer_offset_atIndex(Some(&self.row_buffers[slot]), 0, 2);
            encoder.setVertexBytes_length_atIndex(
                std::ptr::NonNull::from(uniforms).cast(),
                size_of::<Uniforms>(),
                3,
            );
            encoder.setVertexBuffer_offset_atIndex(Some(&self.ul_buffers[slot]), 0, 4);
            encoder.setFragmentBytes_length_atIndex(
                std::ptr::NonNull::from(uniforms).cast(),
                size_of::<Uniforms>(),
                3,
            );
            encoder.setFragmentTexture_atIndex(Some(&self.atlas_texture), 0);
            encoder.setFragmentTexture_atIndex(Some(self.colour_page()), 1);
        }
    }

    pub fn encode_cursor(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        self.encode_quad(encoder, &self.cursor_pipeline, quad, viewport)
    }

    pub fn encode_wash(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        self.encode_quad(encoder, &self.dim_pipeline, quad, viewport)
    }

    pub fn encode_wash_scaled(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        pipeline: &Pipeline,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        self.encode_quad(encoder, pipeline, quad, viewport)
    }

    fn encode_quad(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        pipeline: &Pipeline,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        encoder.setRenderPipelineState(pipeline);
        unsafe {
            encoder.setVertexBytes_length_atIndex(
                std::ptr::NonNull::from(&quad).cast(),
                size_of::<CursorQuad>(),
                0,
            );
            encoder.setVertexBytes_length_atIndex(
                std::ptr::NonNull::from(&viewport).cast(),
                size_of_val(&viewport),
                1,
            );
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                1,
            );
        }
        1
    }

    pub fn sync_particles(
        &mut self,
        slot: usize,
        particles: &[crate::decay::Particle],
        generation: u64,
    ) {
        let slot = slot % FRAMES_IN_FLIGHT;
        if self.decay_generations[slot] == generation {
            return;
        }
        let bytes = std::mem::size_of_val(particles);
        unsafe {
            std::ptr::copy_nonoverlapping(
                particles.as_ptr(),
                self.decay_buffers[slot]
                    .contents()
                    .as_ptr()
                    .cast::<crate::decay::Particle>(),
                particles.len(),
            );
        }
        self.decay_generations[slot] = generation;
        self.decay_counts[slot] = particles.len();
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
    }

    pub fn encode_decay(
        &self,
        encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        slot: usize,
        uniforms: &crate::decay::DecayUniforms,
    ) -> u32 {
        let slot = slot % FRAMES_IN_FLIGHT;
        let count = self.decay_counts[slot];
        if count == 0 {
            return 0;
        }
        encoder.setRenderPipelineState(&self.decay_pipeline);
        unsafe {
            encoder.setVertexBuffer_offset_atIndex(Some(&self.decay_buffers[slot]), 0, 0);
            encoder.setVertexBuffer_offset_atIndex(Some(&self.glyph_buffers[slot]), 0, 1);
            encoder.setVertexBytes_length_atIndex(
                std::ptr::NonNull::from(uniforms).cast(),
                size_of::<crate::decay::DecayUniforms>(),
                2,
            );
            encoder.setFragmentTexture_atIndex(Some(&self.atlas_texture), 0);
            encoder.setFragmentTexture_atIndex(Some(self.colour_page()), 1);
            encoder.drawPrimitives_vertexStart_vertexCount_instanceCount(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                count,
            );
        }
        1
    }
}

pub fn make_atlas_texture_for_test(gpu: &Gpu, size: u32) -> Result<Texture, GpuError> {
    make_atlas_texture(gpu, size)
}

pub fn make_colour_texture(gpu: &Gpu, size: u32) -> Result<Texture, GpuError> {
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::RGBA8Unorm_sRGB,
            size as usize,
            size as usize,
            false,
        )
    };
    desc.setStorageMode(MTLStorageMode::Private);
    desc.setUsage(MTLTextureUsage::ShaderRead);
    let texture = gpu
        .device
        .newTextureWithDescriptor(&desc)
        .ok_or(GpuError::PipelineCreate(
            "colour glyph page",
            "texture allocation failed".into(),
        ))?;
    texture.setLabel(Some(&NSString::from_str("mt.atlas.colour")));
    Ok(texture)
}

pub(crate) fn make_atlas_texture(gpu: &Gpu, size: u32) -> Result<Texture, GpuError> {
    let desc = unsafe {
        MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
            MTLPixelFormat::R8Unorm,
            size as usize,
            size as usize,
            false,
        )
    };
    desc.setStorageMode(MTLStorageMode::Private);
    desc.setUsage(MTLTextureUsage::ShaderRead);
    let texture = gpu
        .device
        .newTextureWithDescriptor(&desc)
        .ok_or(GpuError::PipelineCreate(
            "glyph atlas",
            "texture allocation failed".into(),
        ))?;
    texture.setLabel(Some(&NSString::from_str("mt.atlas")));
    Ok(texture)
}

fn make_buffer(gpu: &Gpu, bytes: usize, label: &str) -> Result<Buffer, GpuError> {
    let buffer = gpu
        .device
        .newBufferWithLength_options(bytes.max(16), MTLResourceOptions::StorageModeShared)
        .ok_or(GpuError::PipelineCreate(
            "buffer",
            format!("allocation of {bytes} bytes for {label} failed"),
        ))?;
    buffer.setLabel(Some(&NSString::from_str(label)));
    Ok(buffer)
}

pub fn clear_colour_page(
    encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    gpu: &Gpu,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    let edge = texture.width();
    let row = edge * 4;
    let Some(zeros) = gpu
        .device
        .newBufferWithLength_options(row * edge, MTLResourceOptions::StorageModeShared)
    else {
        return;
    };
    unsafe {
        std::ptr::write_bytes(zeros.contents().as_ptr().cast::<u8>(), 0, row * edge);
        encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
            &zeros,
            0,
            row,
            row * edge,
            MTLSize { width: edge, height: edge, depth: 1 },
            texture,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
        );
    }
}

pub fn clear_atlas(
    encoder: &ProtocolObject<dyn MTLBlitCommandEncoder>,
    gpu: &Gpu,
    texture: &ProtocolObject<dyn MTLTexture>,
) {
    let row = ATLAS_SIZE as usize;
    let Some(zeros) = gpu
        .device
        .newBufferWithLength_options(row * row, MTLResourceOptions::StorageModeShared)
    else {
        return;
    };
    unsafe {
        std::ptr::write_bytes(zeros.contents().as_ptr().cast::<u8>(), 0, row * row);
        encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
            &zeros,
            0,
            row,
            row * row,
            MTLSize { width: row, height: row, depth: 1 },
            texture,
            0,
            0,
            MTLOrigin { x: 0, y: 0, z: 0 },
        );
    }
}

pub fn read_texel(texture: &ProtocolObject<dyn MTLTexture>, x: usize, y: usize) -> u8 {
    let mut byte = [0u8; 1];
    let region = MTLRegion {
        origin: MTLOrigin { x, y, z: 0 },
        size: MTLSize {
            width: 1,
            height: 1,
            depth: 1,
        },
    };
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            std::ptr::NonNull::new(byte.as_mut_ptr().cast()).unwrap(),
            1,
            region,
            0,
        );
    }
    byte[0]
}
