//! macOS Metal material tiles and pass-0 substrate draw encoding.

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::NSString;
use objc2_metal::{
    MTLDevice, MTLOrigin, MTLPixelFormat, MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder,
    MTLRenderPipelineState, MTLResource, MTLSize, MTLStorageMode, MTLTexture, MTLTextureDescriptor,
    MTLTextureUsage,
};

use super::SubstrateUniforms;
use crate::gpu::{Gpu, GpuError};
use crate::tiles;

type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;

/// The seventeen baked tiles as GPU textures. One set per process.
#[derive(Clone)]
pub struct MaterialTiles {
    textures: [Texture; 17],
}

impl MaterialTiles {
    /// Creates and fills the textures. Runs once, at `GpuContext::new`.
    ///
    /// Shared storage and `replaceRegion` rather than private storage and a blit: 2.63 MiB
    /// that is written once and never again does not justify a staging buffer and a
    /// blit encoder, and on unified memory the copy would cost more than the residency.
    ///
    /// All tiles are allocated once per process, whatever the current material, so a
    /// theme switch never stalls on an upload. Forged Carbon v2 keeps only the three
    /// authored fields required by its performance profile; the superseded marble and
    /// optional fleck never enter this set.
    ///
    /// Per *window* this is unchanged: the set is a `Retained` clone of one owned by
    /// `GpuContext`, so a second tab and a second window cost no texture memory at all.
    pub fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let mut made: Vec<Texture> = Vec::with_capacity(tiles::LAYOUT.len());
        for (index, entry) in tiles::LAYOUT.iter().enumerate() {
            // Two channels because §3.2's alpha is its own noise field; four would
            // double the residency to carry two bytes of nothing.
            let format = if entry.channels == 2 {
                MTLPixelFormat::RG8Unorm
            } else {
                MTLPixelFormat::R8Unorm
            };
            let desc = unsafe {
                MTLTextureDescriptor::texture2DDescriptorWithPixelFormat_width_height_mipmapped(
                    format,
                    entry.width as usize,
                    entry.height as usize,
                    false,
                )
            };
            desc.setStorageMode(MTLStorageMode::Shared);
            desc.setUsage(MTLTextureUsage::ShaderRead);
            let texture =
                gpu.device
                    .newTextureWithDescriptor(&desc)
                    .ok_or(GpuError::PipelineCreate(
                        "material tile",
                        "texture allocation failed".into(),
                    ))?;
            texture.setLabel(Some(&NSString::from_str(&format!("mt.tile.{index}"))));

            let bytes = tiles::slice(index);
            let region = MTLRegion {
                origin: MTLOrigin { x: 0, y: 0, z: 0 },
                size: MTLSize {
                    width: entry.width as usize,
                    height: entry.height as usize,
                    depth: 1,
                },
            };
            unsafe {
                texture.replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                    region,
                    0,
                    std::ptr::NonNull::new(bytes.as_ptr().cast_mut().cast()).unwrap(),
                    entry.width as usize * entry.channels as usize,
                );
            }
            made.push(texture);
        }
        let textures: [Texture; 17] = made.try_into().map_err(|_| {
            GpuError::PipelineCreate("material tiles", "the layout is not 17 tiles".into())
        })?;
        Ok(Self { textures })
    }

    pub(super) fn bind(&self, enc: &ProtocolObject<dyn MTLRenderCommandEncoder>) {
        for (index, texture) in self.textures.iter().enumerate() {
            unsafe { enc.setFragmentTexture_atIndex(Some(texture), index) };
        }
    }

    /// The dither tile alone, for callers outside the materials pass — the shape
    /// pipeline's `ANIM_SOFT_SHADOW` path is the one other consumer §2.6's trick has.
    /// The other sixteen tiles stay behind [`Self::bind`], private to this pass.
    pub fn blue_noise(&self) -> &Texture {
        &self.textures[tiles::BLUE_NOISE]
    }
}

pub(super) fn encode_substrate(
    enc: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    pipeline: &Pipeline,
    tiles: &MaterialTiles,
    uniforms: &SubstrateUniforms,
) -> u32 {
    enc.setRenderPipelineState(pipeline);
    unsafe {
        enc.setFragmentBytes_length_atIndex(
            std::ptr::NonNull::from(uniforms).cast(),
            size_of::<SubstrateUniforms>(),
            0,
        );
    }
    tiles.bind(enc);
    unsafe {
        enc.drawPrimitives_vertexStart_vertexCount(MTLPrimitiveType::Triangle, 0, 3);
    }
    1
}
