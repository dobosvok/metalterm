//! macOS Metal headless render target.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_metal::MTLDevice;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLLoadAction, MTLOrigin,
    MTLPixelFormat, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor, MTLSize,
    MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};

use super::Rgba;
use crate::gpu::Gpu;

pub struct Offscreen {
    pub texture: Retained<ProtocolObject<dyn MTLTexture>>,
    pub width: usize,
    pub height: usize,
    format: MTLPixelFormat,
}

impl Offscreen {
    /// `format` should match the pass under test: `BGRA8Unorm_sRGB` for the fast path,
    /// `RGBA16Float` for the linear intermediate at S6.
    pub fn new(gpu: &Gpu, width: usize, height: usize, format: MTLPixelFormat) -> Option<Self> {
        let desc = unsafe {
            MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                format, width, height, false,
            )
        };
        // Shared, so the CPU reads it back without a blit. Not framebuffer-only,
        // because the whole point is to read it.
        desc.setStorageMode(MTLStorageMode::Shared);
        desc.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        let texture = gpu.device.newTextureWithDescriptor(&desc)?;
        Some(Self {
            texture,
            width,
            height,
            format,
        })
    }

    pub fn format(&self) -> MTLPixelFormat {
        self.format
    }

    /// Runs `encode` in a render pass that clears to `clear` and stores the result,
    /// then blocks until the GPU is done. Tests only — never call this on a frame path.
    pub fn render(
        &self,
        gpu: &Gpu,
        clear: MTLClearColor,
        encode: impl FnOnce(&ProtocolObject<dyn MTLRenderCommandEncoder>),
    ) {
        self.render_timed(gpu, clear, None, encode);
    }

    /// As `render`, but attaches `timer` so the pass's GPU timestamps are sampled.
    pub fn render_timed(
        &self,
        gpu: &Gpu,
        clear: MTLClearColor,
        timer: Option<&crate::counters::GpuTimer>,
        encode: impl FnOnce(&ProtocolObject<dyn MTLRenderCommandEncoder>),
    ) {
        let rpd = MTLRenderPassDescriptor::renderPassDescriptor();
        {
            let att = unsafe { rpd.colorAttachments().objectAtIndexedSubscript(0) };
            att.setTexture(Some(&self.texture));
            att.setLoadAction(MTLLoadAction::Clear);
            att.setStoreAction(MTLStoreAction::Store);
            att.setClearColor(clear);
        }
        if let Some(timer) = timer {
            timer.attach(&rpd);
        }

        let cb = gpu.queue.commandBuffer().expect("command buffer");
        let enc = cb
            .renderCommandEncoderWithDescriptor(&rpd)
            .expect("render encoder");
        encode(&enc);
        enc.endEncoding();
        cb.commit();
        cb.waitUntilCompleted();
    }

    /// Reads the target back as BGRA8 bytes. Only valid for 8-bit BGRA formats.
    pub fn read_bgra8(&self) -> Vec<u8> {
        assert!(
            matches!(
                self.format,
                MTLPixelFormat::BGRA8Unorm | MTLPixelFormat::BGRA8Unorm_sRGB
            ),
            "read_bgra8 called on a non-BGRA8 target"
        );
        let mut pixels = vec![0u8; self.width * self.height * 4];
        let region = MTLRegion {
            origin: MTLOrigin { x: 0, y: 0, z: 0 },
            size: MTLSize {
                width: self.width,
                height: self.height,
                depth: 1,
            },
        };
        unsafe {
            self.texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                std::ptr::NonNull::new(pixels.as_mut_ptr().cast()).unwrap(),
                self.width * 4,
                region,
                0,
            );
        }
        pixels
    }

    pub fn pixel(&self, pixels: &[u8], x: usize, y: usize) -> Rgba {
        let i = (y * self.width + x) * 4;
        Rgba(pixels[i + 2], pixels[i + 1], pixels[i], pixels[i + 3])
    }
}
