//! Windows Direct3D 11 material tiles and pass-0 substrate draw encoding.

use windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST;
use windows::Win32::Graphics::Direct3D::D3D_SRV_DIMENSION_TEXTURE2D;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_SHADER_RESOURCE, D3D11_SHADER_RESOURCE_VIEW_DESC,
    D3D11_SHADER_RESOURCE_VIEW_DESC_0, D3D11_SUBRESOURCE_DATA, D3D11_TEX2D_SRV,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_IMMUTABLE,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_R8G8_UNORM, DXGI_SAMPLE_DESC,
};

use super::SubstrateUniforms;
use crate::gpu::{Gpu, GpuError, Pipeline, Texture2d};
use crate::tiles;

/// The seventeen baked tiles as immutable D3D11 GPU textures. One set per process.
#[derive(Clone)]
pub struct MaterialTiles {
    textures: [Texture2d; 17],
}

impl MaterialTiles {
    pub fn new(gpu: &Gpu) -> Result<Self, GpuError> {
        let mut made: Vec<Texture2d> = Vec::with_capacity(tiles::LAYOUT.len());
        for (index, entry) in tiles::LAYOUT.iter().enumerate() {
            let format = if entry.channels == 2 {
                DXGI_FORMAT_R8G8_UNORM
            } else {
                DXGI_FORMAT_R8_UNORM
            };
            let desc = D3D11_TEXTURE2D_DESC {
                Width: entry.width,
                Height: entry.height,
                MipLevels: 1,
                ArraySize: 1,
                Format: format,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: D3D11_USAGE_IMMUTABLE,
                BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                CPUAccessFlags: 0,
                MiscFlags: 0,
            };
            let bytes = tiles::slice(index);
            let sub = D3D11_SUBRESOURCE_DATA {
                pSysMem: bytes.as_ptr().cast(),
                SysMemPitch: entry.width * entry.channels,
                SysMemSlicePitch: 0,
            };
            let mut texture = None;
            unsafe {
                gpu.device
                    .CreateTexture2D(&desc, Some(&sub), Some(&mut texture))
            }
            .map_err(|e| GpuError::PipelineCreate("material tile", e.to_string()))?;
            let texture = texture.ok_or_else(|| {
                GpuError::PipelineCreate("material tile", "CreateTexture2D returned None".into())
            })?;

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
            .map_err(|e| GpuError::PipelineCreate("material tile SRV", e.to_string()))?;
            let srv = srv.ok_or_else(|| {
                GpuError::PipelineCreate(
                    "material tile SRV",
                    "CreateShaderResourceView returned None".into(),
                )
            })?;

            made.push(Texture2d {
                texture,
                srv,
                width: entry.width,
                height: entry.height,
            });
        }
        let textures: [Texture2d; 17] = made.try_into().map_err(|_| {
            GpuError::PipelineCreate("material tiles", "the layout is not 17 tiles".into())
        })?;
        Ok(Self { textures })
    }

    pub fn blue_noise(&self) -> &Texture2d {
        &self.textures[tiles::BLUE_NOISE]
    }
}

pub(super) fn encode_substrate(
    gpu: &Gpu,
    pipeline: &Pipeline,
    tiles: &MaterialTiles,
    uniforms: &SubstrateUniforms,
) -> u32 {
    let cb = gpu.cb_substrate();
    gpu.upload_constant_buffer(cb, uniforms);

    let srvs: [Option<windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView>; 17] =
        std::array::from_fn(|i| Some(tiles.textures[i].srv.clone()));
    let samplers = [
        Some(gpu.sampler_linear_clamp.clone()),
        Some(gpu.sampler_linear_repeat.clone()),
        Some(gpu.sampler_point_repeat.clone()),
    ];
    let ctx = &gpu.context;
    unsafe {
        ctx.VSSetShader(&pipeline.vs, None);
        ctx.PSSetShader(&pipeline.ps, None);
        ctx.OMSetBlendState(&pipeline.blend, None, 0xFFFF_FFFF);
        ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
        ctx.PSSetConstantBuffers(0, Some(&[Some(cb.clone())]));
        ctx.PSSetShaderResources(0, Some(&srvs));
        ctx.PSSetSamplers(0, Some(&samplers));
        ctx.Draw(3, 0);
    }
    1
}
