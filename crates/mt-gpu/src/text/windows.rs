//! Windows Direct3D 11 text, shape, UI-text, and decay resources.

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP;
use windows::Win32::Graphics::Direct3D::D3D_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_SHADER_RESOURCE_VIEW_DESC_0,
    D3D11_TEX2D_SRV, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Buffer, ID3D11DeviceContext,
    ID3D11SamplerState,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
};

use mt_atlas::{Atlas, ColourUpload, GlyphEntry, Upload};

use super::{CursorQuad, FRAMES_IN_FLIGHT};
use crate::context::Pipelines;
use crate::decay::{DecayUniforms, Particle};
use crate::gpu::{Gpu, GpuError, Pipeline, StructuredBuffer, Texture2d};
use crate::grid::{CellInstance, RULE_INSTANCES_PER_CELL, RowInfo, Uniforms};
use crate::shape::{ShapeInstance, ShapeUniforms};
use crate::uitext::{UiGlyphInstance, UiTextUniforms};

#[repr(C)]
#[derive(Clone, Copy)]
struct DrawOffset {
    base_instance: u32,
    _pad: [u32; 3],
}

struct InstanceRing {
    buffers: Vec<StructuredBuffer>,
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
            .map(|_| gpu.create_structured_buffer(capacity * stride, stride as u32, false))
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
            for buffer in &mut self.buffers {
                *buffer =
                    gpu.create_structured_buffer(capacity * self.stride, self.stride as u32, false)?;
            }
            self.capacity = capacity;
            self.generations.fill(u64::MAX);
        }
        let bytes = std::mem::size_of_val(data);
        if bytes > 0 {
            update_buffer_slice(&gpu.context, &self.buffers[slot].buffer, 0, data);
        }
        self.counts[slot] = data.len();
        self.generations[slot] = generation;
        Ok(bytes as u32)
    }

    #[inline]
    fn count(&self, slot: usize) -> usize {
        self.counts[slot % FRAMES_IN_FLIGHT]
    }

    #[inline]
    fn buffer(&self, slot: usize) -> &StructuredBuffer {
        &self.buffers[slot % FRAMES_IN_FLIGHT]
    }
}

pub struct TextResources {
    pub atlas_texture: Texture2d,
    pub colour_texture: Option<Texture2d>,
    context: ID3D11DeviceContext,
    sampler_linear_clamp: ID3D11SamplerState,
    sampler_point_repeat: ID3D11SamplerState,
    glyph_buffers: Vec<StructuredBuffer>,
    glyph_capacities: [usize; FRAMES_IN_FLIGHT],
    glyph_uploaded: [usize; FRAMES_IN_FLIGHT],
    row_buffers: Vec<StructuredBuffer>,
    row_capacities: [usize; FRAMES_IN_FLIGHT],
    ul_buffers: Vec<StructuredBuffer>,
    ul_capacities: [usize; FRAMES_IN_FLIGHT],
    instances: Vec<StructuredBuffer>,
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
    decay_buffers: Vec<StructuredBuffer>,
    decay_generations: [u64; FRAMES_IN_FLIGHT],
    decay_counts: [usize; FRAMES_IN_FLIGHT],
    quad_buffer: StructuredBuffer,
    cb_uniforms: ID3D11Buffer,
    cb_shape: ID3D11Buffer,
    cb_uitext: ID3D11Buffer,
    cb_decay: ID3D11Buffer,
    cb_quad: ID3D11Buffer,
    cb_draw_offset: ID3D11Buffer,
    bytes_uploaded: u32,
}

impl TextResources {
    pub fn new(gpu: &Gpu, pipelines: &Pipelines, atlas_texture: Texture2d) -> Result<Self, GpuError> {
        let shapes = InstanceRing::new::<ShapeInstance>(gpu, 256, "mt.shapes")?;
        let ui_glyphs = InstanceRing::new::<UiGlyphInstance>(gpu, 256, "mt.uitext")?;
        let top_shapes = InstanceRing::new::<ShapeInstance>(gpu, 64, "mt.top.shapes")?;
        let top_glyphs = InstanceRing::new::<UiGlyphInstance>(gpu, 512, "mt.top.uitext")?;

        let particle_stride = size_of::<Particle>() as u32;
        let decay_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|_| {
                gpu.create_structured_buffer(
                    crate::decay::POOL * size_of::<Particle>(),
                    particle_stride,
                    false,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;

        let glyph_capacity = 1024;
        let row_capacity = 256;
        let instance_capacity = 8192;

        let glyph_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|_| {
                gpu.create_structured_buffer(
                    glyph_capacity * size_of::<GlyphEntry>(),
                    size_of::<GlyphEntry>() as u32,
                    false,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let row_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|_| {
                gpu.create_structured_buffer(
                    row_capacity * size_of::<RowInfo>(),
                    size_of::<RowInfo>() as u32,
                    false,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let ul_buffers = (0..FRAMES_IN_FLIGHT)
            .map(|_| gpu.create_structured_buffer(size_of::<u32>(), size_of::<u32>() as u32, false))
            .collect::<Result<Vec<_>, _>>()?;
        let instances = (0..FRAMES_IN_FLIGHT)
            .map(|_| {
                gpu.create_structured_buffer(
                    instance_capacity * size_of::<CellInstance>(),
                    size_of::<CellInstance>() as u32,
                    false,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;

        let quad_buffer =
            gpu.create_structured_buffer(size_of::<CursorQuad>(), size_of::<CursorQuad>() as u32, true)?;
        let cb_uniforms = gpu.create_constant_buffer(size_of::<Uniforms>())?;
        let cb_shape = gpu.create_constant_buffer(size_of::<ShapeUniforms>())?;
        let cb_uitext = gpu.create_constant_buffer(size_of::<UiTextUniforms>())?;
        let cb_decay = gpu.create_constant_buffer(size_of::<DecayUniforms>())?;
        let cb_quad = gpu.create_constant_buffer(16)?;
        let cb_draw_offset = gpu.create_constant_buffer(size_of::<DrawOffset>())?;

        Ok(Self {
            atlas_texture,
            colour_texture: None,
            context: gpu.context.clone(),
            sampler_linear_clamp: gpu.sampler_linear_clamp.clone(),
            sampler_point_repeat: gpu.sampler_point_repeat.clone(),
            glyph_buffers,
            glyph_capacities: [glyph_capacity; FRAMES_IN_FLIGHT],
            glyph_uploaded: [0; FRAMES_IN_FLIGHT],
            row_buffers,
            row_capacities: [row_capacity; FRAMES_IN_FLIGHT],
            ul_buffers,
            ul_capacities: [1; FRAMES_IN_FLIGHT],
            instances,
            instance_capacity,
            bg_pipeline: pipelines.bg.clone(),
            rule_pipeline: pipelines.rule.clone(),
            gutter_pipeline: pipelines.gutter.clone(),
            glyph_pipeline: pipelines.glyph.clone(),
            cursor_pipeline: pipelines.cursor.clone(),
            dim_pipeline: pipelines.dim.clone(),
            ui_text_pipeline: pipelines.ui_text.clone(),
            shape_pipeline: pipelines.shape.clone(),
            shapes,
            ui_glyphs,
            top_shapes,
            top_glyphs,
            decay_pipeline: pipelines.decay.clone(),
            decay_buffers,
            decay_generations: [u64::MAX; FRAMES_IN_FLIGHT],
            decay_counts: [0; FRAMES_IN_FLIGHT],
            quad_buffer,
            cb_uniforms,
            cb_shape,
            cb_uitext,
            cb_decay,
            cb_quad,
            cb_draw_offset,
            bytes_uploaded: 0,
        })
    }

    pub fn begin_frame(&mut self) {
        self.bytes_uploaded = 0;
    }

    pub fn bytes_uploaded(&self) -> u32 {
        self.bytes_uploaded
    }

    pub fn upload_atlas(&mut self, gpu: &Gpu, uploads: &[Upload]) -> bool {
        self.upload_atlas_for_slot(gpu, 0, uploads)
    }

    pub fn upload_atlas_for_slot(&mut self, gpu: &Gpu, _slot: usize, uploads: &[Upload]) -> bool {
        if uploads.is_empty() {
            return false;
        }
        for upload in uploads {
            if upload.width == 0 || upload.height == 0 || upload.coverage.is_empty() {
                continue;
            }
            let region = D3D11_BOX {
                left: upload.x,
                top: upload.y,
                front: 0,
                right: upload.x + upload.width,
                bottom: upload.y + upload.height,
                back: 1,
            };
            unsafe {
                gpu.context.UpdateSubresource(
                    &self.atlas_texture.texture,
                    0,
                    Some(&region),
                    upload.coverage.as_ptr().cast(),
                    upload.width,
                    0,
                );
            }
            self.bytes_uploaded = self
                .bytes_uploaded
                .saturating_add(upload.coverage.len() as u32);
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
            self.glyph_buffers[slot] = gpu.create_structured_buffer(
                capacity * size_of::<GlyphEntry>(),
                size_of::<GlyphEntry>() as u32,
                false,
            )?;
            self.glyph_capacities[slot] = capacity;
            self.glyph_uploaded[slot] = 0;
        }
        let start = self.glyph_uploaded[slot];
        let count = entries.len() - start;
        let bytes = count * size_of::<GlyphEntry>();
        if bytes > 0 {
            update_buffer_slice(
                &gpu.context,
                &self.glyph_buffers[slot].buffer,
                start * size_of::<GlyphEntry>(),
                &entries[start..],
            );
        }
        self.glyph_uploaded[slot] = entries.len();
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
        Ok(())
    }

    #[must_use]
    pub fn glyph_table_uploaded(&self, slot: usize) -> usize {
        self.glyph_uploaded[slot % FRAMES_IN_FLIGHT]
    }

    pub fn set_atlas_texture(&mut self, texture: Texture2d) {
        self.atlas_texture = texture;
    }

    fn colour_page(&self) -> &Texture2d {
        self.colour_texture.as_ref().unwrap_or(&self.atlas_texture)
    }

    pub fn set_colour_texture(&mut self, texture: Option<Texture2d>) {
        self.colour_texture = texture;
    }

    pub fn upload_colour(&mut self, gpu: &Gpu, uploads: &[ColourUpload]) -> bool {
        self.upload_colour_for_slot(gpu, 0, uploads)
    }

    pub fn upload_colour_for_slot(
        &mut self,
        gpu: &Gpu,
        _slot: usize,
        uploads: &[ColourUpload],
    ) -> bool {
        if uploads.is_empty() {
            return false;
        }
        let Some(texture) = &self.colour_texture else {
            return false;
        };
        for upload in uploads {
            if upload.width == 0 || upload.height == 0 || upload.pixels.is_empty() {
                continue;
            }
            let region = D3D11_BOX {
                left: upload.x,
                top: upload.y,
                front: 0,
                right: upload.x + upload.width,
                bottom: upload.y + upload.height,
                back: 1,
            };
            unsafe {
                gpu.context.UpdateSubresource(
                    &texture.texture,
                    0,
                    Some(&region),
                    upload.pixels.as_ptr().cast(),
                    upload.width * 4,
                    0,
                );
            }
            self.bytes_uploaded = self
                .bytes_uploaded
                .saturating_add(upload.pixels.len() as u32);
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
            self.row_buffers[slot] = gpu.create_structured_buffer(
                capacity * size_of::<RowInfo>(),
                size_of::<RowInfo>() as u32,
                false,
            )?;
            self.row_capacities[slot] = capacity;
        }
        let bytes = std::mem::size_of_val(rows);
        if bytes > 0 {
            update_buffer_slice(&gpu.context, &self.row_buffers[slot].buffer, 0, rows);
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
            self.ul_buffers[slot] = gpu.create_structured_buffer(
                capacity * size_of::<u32>(),
                size_of::<u32>() as u32,
                false,
            )?;
            self.ul_capacities[slot] = capacity;
        }
        let bytes = std::mem::size_of_val(colours);
        update_buffer_slice(&gpu.context, &self.ul_buffers[slot].buffer, 0, colours);
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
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

        let dst = &self.instances[slot % FRAMES_IN_FLIGHT].buffer;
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
            update_buffer_slice(
                &gpu.context,
                dst,
                start * size_of::<CellInstance>(),
                &cells[start..end],
            );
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
        for buffer in &mut self.instances {
            *buffer = gpu.create_structured_buffer(
                capacity * size_of::<CellInstance>(),
                size_of::<CellInstance>() as u32,
                false,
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
        if bytes > 0 {
            update_buffer_slice(
                &gpu.context,
                &self.instances[slot % FRAMES_IN_FLIGHT].buffer,
                0,
                cells,
            );
        }
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
        Ok(())
    }

    pub fn encode_below_text(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        instance_count: usize,
        uniforms: &Uniforms,
    ) -> u32 {
        if instance_count == 0 {
            return 0;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        let row_count = instance_count.div_ceil(uniforms.cols.max(1) as usize);
        self.bind_cell_buffers(ctx, slot, uniforms);

        unsafe {
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.bind_pipeline(ctx, &self.gutter_pipeline);
            ctx.DrawInstanced(4, row_count as u32, 0, 0);
            self.bind_pipeline(ctx, &self.bg_pipeline);
            ctx.DrawInstanced(4, instance_count as u32, 0, 0);
        }
        2
    }

    pub fn encode_text(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        instance_count: usize,
        uniforms: &Uniforms,
        rules: Option<(u16, u16)>,
    ) -> u32 {
        if instance_count == 0 {
            return 0;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        self.bind_cell_buffers(ctx, slot, uniforms);

        let glyph_instances = if uniforms.keypress_variant == crate::variants::Keypress::Echo.code()
        {
            instance_count * 2
        } else {
            instance_count
        };
        unsafe {
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.bind_pipeline(ctx, &self.glyph_pipeline);
            ctx.DrawInstanced(4, glyph_instances as u32, 0, 0);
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

        let offset = DrawOffset {
            base_instance: (first * cols * RULE_INSTANCES_PER_CELL) as u32,
            _pad: [0; 3],
        };
        upload_cb(ctx, &self.cb_draw_offset, &offset);
        unsafe {
            ctx.VSSetConstantBuffers(1, Some(&[Some(self.cb_draw_offset.clone())]));
            self.bind_pipeline(ctx, &self.rule_pipeline);
            ctx.DrawInstanced(
                4,
                ((last - first + 1) * cols * RULE_INSTANCES_PER_CELL) as u32,
                0,
                0,
            );
        }
        2
    }

    pub fn encode_shapes(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture2d,
    ) -> u32 {
        self.encode_shape_ring(&self.shapes, ctx, slot, uniforms, blue_noise)
    }

    pub fn encode_top_shapes(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture2d,
    ) -> u32 {
        self.encode_shape_ring(&self.top_shapes, ctx, slot, uniforms, blue_noise)
    }

    pub fn encode_top_shapes_with_alpha_prefix(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture2d,
        keep_alpha_pipeline: &Pipeline,
        keep_alpha_count: usize,
    ) -> u32 {
        let total = self.top_shapes.count(slot);
        let keep = keep_alpha_count.min(total);
        if keep == 0 {
            return self.encode_shape_ring(&self.top_shapes, ctx, slot, uniforms, blue_noise);
        }

        self.bind_shape_ring(&self.top_shapes, ctx, slot, uniforms, blue_noise);
        let mut draws = self.draw_shape_range(ctx, keep_alpha_pipeline, 0, keep);
        draws += self.draw_shape_range(ctx, &self.shape_pipeline, keep, total - keep);
        draws
    }

    fn encode_shape_ring(
        &self,
        ring: &InstanceRing,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture2d,
    ) -> u32 {
        let count = ring.count(slot);
        if count == 0 {
            return 0;
        }
        self.bind_shape_ring(ring, ctx, slot, uniforms, blue_noise);
        self.draw_shape_range(ctx, &self.shape_pipeline, 0, count)
    }

    fn bind_shape_ring(
        &self,
        ring: &InstanceRing,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        uniforms: &ShapeUniforms,
        blue_noise: &Texture2d,
    ) {
        upload_cb(ctx, &self.cb_shape, uniforms);
        unsafe {
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShaderResources(0, Some(&[Some(ring.buffer(slot).srv.clone())]));
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb_shape.clone())]));
            ctx.PSSetShaderResources(1, Some(&[Some(blue_noise.srv.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler_point_repeat.clone())]));
        }
    }

    fn draw_shape_range(
        &self,
        ctx: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        first: usize,
        count: usize,
    ) -> u32 {
        if count == 0 {
            return 0;
        }
        let offset = DrawOffset {
            base_instance: first as u32,
            _pad: [0; 3],
        };
        upload_cb(ctx, &self.cb_draw_offset, &offset);
        unsafe {
            ctx.VSSetConstantBuffers(1, Some(&[Some(self.cb_draw_offset.clone())]));
            self.bind_pipeline(ctx, pipeline);
            ctx.DrawInstanced(4, count as u32, 0, 0);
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
        ctx: &ID3D11DeviceContext,
        slot: usize,
        count: usize,
        uniforms: &UiTextUniforms,
    ) -> u32 {
        self.encode_glyph_ring(&self.ui_glyphs, ctx, slot, count, uniforms)
    }

    pub fn encode_top_ui_text(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        count: usize,
        uniforms: &UiTextUniforms,
    ) -> u32 {
        self.encode_glyph_ring(&self.top_glyphs, ctx, slot, count, uniforms)
    }

    fn encode_glyph_ring(
        &self,
        ring: &InstanceRing,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        count: usize,
        uniforms: &UiTextUniforms,
    ) -> u32 {
        let count = count.min(ring.count(slot));
        if count == 0 {
            return 0;
        }
        let slot = slot % FRAMES_IN_FLIGHT;
        upload_cb(ctx, &self.cb_uitext, uniforms);
        unsafe {
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.bind_pipeline(ctx, &self.ui_text_pipeline);
            ctx.VSSetShaderResources(
                0,
                Some(&[
                    Some(ring.buffer(slot).srv.clone()),
                    Some(self.glyph_buffers[slot].srv.clone()),
                ]),
            );
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb_uitext.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb_uitext.clone())]));
            ctx.PSSetShaderResources(
                2,
                Some(&[
                    Some(self.atlas_texture.srv.clone()),
                    Some(self.colour_page().srv.clone()),
                ]),
            );
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler_linear_clamp.clone())]));
            ctx.DrawInstanced(4, count as u32, 0, 0);
        }
        1
    }

    fn bind_cell_buffers(&self, ctx: &ID3D11DeviceContext, slot: usize, uniforms: &Uniforms) {
        upload_cb(ctx, &self.cb_uniforms, uniforms);
        unsafe {
            ctx.VSSetShaderResources(
                0,
                Some(&[
                    Some(self.instances[slot].srv.clone()),
                    Some(self.glyph_buffers[slot].srv.clone()),
                    Some(self.row_buffers[slot].srv.clone()),
                    Some(self.ul_buffers[slot].srv.clone()),
                ]),
            );
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb_uniforms.clone())]));
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.cb_uniforms.clone())]));
            ctx.PSSetShaderResources(
                4,
                Some(&[
                    Some(self.atlas_texture.srv.clone()),
                    Some(self.colour_page().srv.clone()),
                ]),
            );
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler_linear_clamp.clone())]));
        }
    }

    pub fn encode_cursor(
        &self,
        ctx: &ID3D11DeviceContext,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        self.encode_quad(ctx, &self.cursor_pipeline, quad, viewport)
    }

    pub fn encode_wash(
        &self,
        ctx: &ID3D11DeviceContext,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        self.encode_quad(ctx, &self.dim_pipeline, quad, viewport)
    }

    pub fn encode_wash_scaled(
        &self,
        ctx: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        self.encode_quad(ctx, pipeline, quad, viewport)
    }

    fn encode_quad(
        &self,
        ctx: &ID3D11DeviceContext,
        pipeline: &Pipeline,
        quad: CursorQuad,
        viewport: [f32; 2],
    ) -> u32 {
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if unsafe {
            ctx.Map(
                &self.quad_buffer.buffer,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )
        }
        .is_ok()
            && !mapped.pData.is_null()
        {
            unsafe {
                std::ptr::write(mapped.pData.cast::<CursorQuad>(), quad);
                ctx.Unmap(&self.quad_buffer.buffer, 0);
            }
        }
        upload_cb(ctx, &self.cb_quad, &[viewport[0], viewport[1], 0.0, 0.0]);
        unsafe {
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.bind_pipeline(ctx, pipeline);
            ctx.VSSetShaderResources(0, Some(&[Some(self.quad_buffer.srv.clone())]));
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb_quad.clone())]));
            ctx.DrawInstanced(4, 1, 0, 0);
        }
        1
    }

    pub fn sync_particles(&mut self, slot: usize, particles: &[Particle], generation: u64) {
        let slot = slot % FRAMES_IN_FLIGHT;
        if self.decay_generations[slot] == generation {
            return;
        }
        let bytes = std::mem::size_of_val(particles);
        if bytes > 0 {
            update_buffer_slice(&self.context, &self.decay_buffers[slot].buffer, 0, particles);
        }
        self.decay_generations[slot] = generation;
        self.decay_counts[slot] = particles.len();
        self.bytes_uploaded = self.bytes_uploaded.saturating_add(bytes as u32);
    }

    pub fn encode_decay(
        &self,
        ctx: &ID3D11DeviceContext,
        slot: usize,
        uniforms: &DecayUniforms,
    ) -> u32 {
        let slot = slot % FRAMES_IN_FLIGHT;
        let count = self.decay_counts[slot];
        if count == 0 {
            return 0;
        }
        upload_cb(ctx, &self.cb_decay, uniforms);
        unsafe {
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            self.bind_pipeline(ctx, &self.decay_pipeline);
            ctx.VSSetShaderResources(
                0,
                Some(&[
                    Some(self.decay_buffers[slot].srv.clone()),
                    Some(self.glyph_buffers[slot].srv.clone()),
                ]),
            );
            ctx.VSSetConstantBuffers(0, Some(&[Some(self.cb_decay.clone())]));
            ctx.PSSetShaderResources(
                2,
                Some(&[
                    Some(self.atlas_texture.srv.clone()),
                    Some(self.colour_page().srv.clone()),
                ]),
            );
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler_linear_clamp.clone())]));
            ctx.DrawInstanced(4, count as u32, 0, 0);
        }
        1
    }

    fn bind_pipeline(&self, ctx: &ID3D11DeviceContext, pipeline: &Pipeline) {
        unsafe {
            ctx.VSSetShader(&pipeline.vs, None);
            ctx.PSSetShader(&pipeline.ps, None);
            ctx.OMSetBlendState(&pipeline.blend, None, 0xFFFF_FFFF);
        }
    }
}

fn update_buffer_slice<T: Copy>(
    ctx: &ID3D11DeviceContext,
    buffer: &ID3D11Buffer,
    byte_offset: usize,
    data: &[T],
) {
    let bytes = std::mem::size_of_val(data);
    if bytes == 0 {
        return;
    }
    let region = D3D11_BOX {
        left: byte_offset as u32,
        top: 0,
        front: 0,
        right: (byte_offset + bytes) as u32,
        bottom: 1,
        back: 1,
    };
    unsafe {
        ctx.UpdateSubresource(buffer, 0, Some(&region), data.as_ptr().cast(), 0, 0);
    }
}

fn upload_cb<T: Copy>(ctx: &ID3D11DeviceContext, cb: &ID3D11Buffer, data: &T) {
    let size = size_of::<T>();
    let rounded = (size.max(16) + 15) & !15;
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    if unsafe { ctx.Map(cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }.is_ok()
        && !mapped.pData.is_null()
    {
        unsafe {
            let dst = mapped.pData.cast::<u8>();
            std::ptr::copy_nonoverlapping((data as *const T).cast::<u8>(), dst, size);
            if rounded > size {
                std::ptr::write_bytes(dst.add(size), 0, rounded - size);
            }
            ctx.Unmap(cb, 0);
        }
    }
}

pub fn make_atlas_texture_for_test(gpu: &Gpu, size: u32) -> Result<Texture2d, GpuError> {
    make_atlas_texture(gpu, size)
}

pub fn make_colour_texture(gpu: &Gpu, size: u32) -> Result<Texture2d, GpuError> {
    make_rw_texture2d(gpu, size, DXGI_FORMAT_R8G8B8A8_UNORM_SRGB, "colour glyph page")
}

pub(crate) fn make_atlas_texture(gpu: &Gpu, size: u32) -> Result<Texture2d, GpuError> {
    make_rw_texture2d(gpu, size, DXGI_FORMAT_R8_UNORM, "glyph atlas")
}

fn make_rw_texture2d(
    gpu: &Gpu,
    size: u32,
    format: DXGI_FORMAT,
    label: &'static str,
) -> Result<Texture2d, GpuError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: size,
        Height: size,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut texture)) }
        .map_err(|e| GpuError::PipelineCreate(label, e.to_string()))?;
    let texture =
        texture.ok_or_else(|| GpuError::PipelineCreate(label, "CreateTexture2D returned None".into()))?;

    let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
        Format: format,
        ViewDimension: D3D_SRV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_SRV {
                MostDetailedMip: 0,
                MipLevels: 1,
            },
        },
    };
    let mut srv = None;
    unsafe {
        gpu.device
            .CreateShaderResourceView(&texture, Some(&srv_desc), Some(&mut srv))
    }
    .map_err(|e| GpuError::PipelineCreate(label, e.to_string()))?;
    let srv = srv.ok_or_else(|| {
        GpuError::PipelineCreate(label, "CreateShaderResourceView returned None".into())
    })?;

    Ok(Texture2d {
        texture,
        srv,
        width: size,
        height: size,
    })
}

pub fn clear_colour_page(gpu: &Gpu, texture: &Texture2d) {
    clear_rw_texture(gpu, texture);
}

pub fn clear_atlas(gpu: &Gpu, texture: &Texture2d) {
    clear_rw_texture(gpu, texture);
}

fn clear_rw_texture(gpu: &Gpu, texture: &Texture2d) {
    let mut rtv = None;
    if unsafe {
        gpu.device
            .CreateRenderTargetView(&texture.texture, None, Some(&mut rtv))
    }
    .is_ok()
        && let Some(rtv) = rtv
    {
        unsafe {
            gpu.context
                .ClearRenderTargetView(&rtv, &[0.0, 0.0, 0.0, 0.0]);
        }
    }
}
