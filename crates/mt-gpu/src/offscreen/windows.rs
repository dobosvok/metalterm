//! Windows Direct3D 11 headless render target.

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING,
    D3D11_VIEWPORT, ID3D11DeviceContext, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB, DXGI_SAMPLE_DESC,
};

use super::Rgba;
use crate::counters::GpuTimer;
use crate::gpu::Gpu;

pub struct Offscreen {
    pub texture: ID3D11Texture2D,
    pub rtv: ID3D11RenderTargetView,
    staging: ID3D11Texture2D,
    context: ID3D11DeviceContext,
    pub width: usize,
    pub height: usize,
    format: DXGI_FORMAT,
}

impl Offscreen {
    pub fn new(gpu: &Gpu, width: usize, height: usize, format: DXGI_FORMAT) -> Option<Self> {
        let desc = D3D11_TEXTURE2D_DESC {
            Width: width as u32,
            Height: height as u32,
            MipLevels: 1,
            ArraySize: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
            CPUAccessFlags: 0,
            MiscFlags: 0,
        };
        let mut texture = None;
        unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut texture)) }.ok()?;
        let texture = texture?;

        let mut rtv = None;
        unsafe {
            gpu.device
                .CreateRenderTargetView(&texture, None, Some(&mut rtv))
        }
        .ok()?;
        let rtv = rtv?;

        let staging_desc = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..desc
        };
        let mut staging = None;
        unsafe {
            gpu.device
                .CreateTexture2D(&staging_desc, None, Some(&mut staging))
        }
        .ok()?;
        let staging = staging?;

        Some(Self {
            texture,
            rtv,
            staging,
            context: gpu.context.clone(),
            width,
            height,
            format,
        })
    }

    pub fn format(&self) -> DXGI_FORMAT {
        self.format
    }

    pub fn render(
        &self,
        gpu: &Gpu,
        clear: [f32; 4],
        encode: impl FnOnce(&ID3D11DeviceContext),
    ) {
        self.render_timed(gpu, clear, None, encode);
    }

    pub fn render_timed(
        &self,
        gpu: &Gpu,
        clear: [f32; 4],
        mut timer: Option<&mut GpuTimer>,
        encode: impl FnOnce(&ID3D11DeviceContext),
    ) {
        let ctx = &gpu.context;
        let viewport = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: self.width as f32,
            Height: self.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        let scissor = RECT {
            left: 0,
            top: 0,
            right: self.width as i32,
            bottom: self.height as i32,
        };
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(self.rtv.clone())]), None);
            ctx.RSSetViewports(Some(&[viewport]));
            ctx.RSSetScissorRects(Some(&[scissor]));
            ctx.RSSetState(&gpu.rasterizer);
            ctx.OMSetDepthStencilState(&gpu.depth_stencil, 0);
            ctx.ClearRenderTargetView(&self.rtv, &clear);
        }
        if let Some(ref mut t) = timer {
            t.begin(ctx);
        }
        encode(ctx);
        if let Some(ref mut t) = timer {
            t.end(ctx);
        }
        unsafe {
            ctx.OMSetRenderTargets(None, None);
            ctx.Flush();
        }
    }

    pub fn read_bgra8(&self) -> Vec<u8> {
        assert!(
            self.format == DXGI_FORMAT_B8G8R8A8_UNORM
                || self.format == DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
            "read_bgra8 called on a non-BGRA8 target"
        );
        unsafe {
            self.context.CopyResource(&self.staging, &self.texture);
        }
        let mut pixels = vec![0u8; self.width * self.height * 4];
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if unsafe {
            self.context
                .Map(&self.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
        }
        .is_ok()
            && !mapped.pData.is_null()
        {
            let row_bytes = self.width * 4;
            let src_pitch = mapped.RowPitch as usize;
            unsafe {
                let base = mapped.pData.cast::<u8>();
                for y in 0..self.height {
                    std::ptr::copy_nonoverlapping(
                        base.add(y * src_pitch),
                        pixels.as_mut_ptr().add(y * row_bytes),
                        row_bytes,
                    );
                }
                self.context.Unmap(&self.staging, 0);
            }
        }
        pixels
    }

    pub fn pixel(&self, pixels: &[u8], x: usize, y: usize) -> Rgba {
        let i = (y * self.width + x) * 4;
        Rgba(pixels[i + 2], pixels[i + 1], pixels[i], pixels[i + 3])
    }
}
