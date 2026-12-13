//! Windows Direct3D 11 device, DXGI reporting, and runtime HLSL pipeline compilation.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CString;
use std::path::PathBuf;

use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
    D3D_SRV_DIMENSION_BUFFER, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_CONSTANT_BUFFER, D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND, D3D11_BLEND_DESC,
    D3D11_BLEND_DEST_ALPHA, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE, D3D11_BLEND_OP_ADD,
    D3D11_BLEND_ZERO, D3D11_BUFFER_DESC, D3D11_BUFFER_SRV, D3D11_BUFFER_SRV_0,
    D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_ALWAYS, D3D11_CPU_ACCESS_WRITE,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_DESC,
    D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR,
    D3D11_FILTER_MIN_MAG_MIP_POINT, D3D11_FLOAT32_MAX, D3D11_MAP_WRITE_DISCARD,
    D3D11_MAPPED_SUBRESOURCE, D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC,
    D3D11_RESOURCE_MISC_BUFFER_STRUCTURED, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SHADER_RESOURCE_VIEW_DESC, D3D11_TEXTURE_ADDRESS_CLAMP, D3D11_TEXTURE_ADDRESS_WRAP,
    D3D11_USAGE_DEFAULT, D3D11_USAGE_DYNAMIC, D3D11CreateDevice, ID3D11BlendState, ID3D11Buffer,
    ID3D11DepthStencilState, ID3D11Device, ID3D11DeviceContext, ID3D11PixelShader,
    ID3D11RasterizerState, ID3D11RenderTargetView, ID3D11SamplerState, ID3D11ShaderResourceView,
    ID3D11Texture2D, ID3D11VertexShader,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, IDXGISwapChain};
use windows_core::PCSTR;

use super::{Blend, GpuError};
use crate::substrate::SubstrateUniforms;

/// Pixel format of the window drawable on the fast path.
pub const DRAWABLE_FORMAT: DXGI_FORMAT = DXGI_FORMAT_B8G8R8A8_UNORM_SRGB;

/// Lists DXGI adapters visible to the process, for start-up failure reports.
#[must_use]
pub fn device_report() -> String {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return "CreateDXGIFactory1 failed".to_owned();
    };
    let mut names = Vec::new();
    let mut idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let end = desc
                .Description
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(desc.Description.len());
            names.push(String::from_utf16_lossy(&desc.Description[..end]));
        }
        idx += 1;
    }
    format!("DXGI adapters ({}): [{}]", names.len(), names.join(", "))
}

/// Unused on Windows; HLSL sources are embedded and compiled at runtime via `D3DCompile`.
pub fn metallib_path() -> PathBuf {
    PathBuf::new()
}

/// Paired D3D11 vertex shader, pixel shader, and blend state representing a Metal pipeline.
#[derive(Clone)]
pub struct Pipeline {
    pub vs: ID3D11VertexShader,
    pub ps: ID3D11PixelShader,
    pub blend: ID3D11BlendState,
}

/// Paired D3D11 2D texture and shader resource view.
#[derive(Clone)]
pub struct Texture2d {
    pub texture: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    pub width: u32,
    pub height: u32,
}

/// Paired D3D11 structured buffer and shader resource view.
#[derive(Clone)]
pub struct StructuredBuffer {
    pub buffer: ID3D11Buffer,
    pub srv: ID3D11ShaderResourceView,
    pub capacity_bytes: usize,
    pub stride: u32,
}

/// Swap-chain backbuffer render target passed into [`crate::Renderer::encode_frame`].
pub struct D3d11Drawable {
    pub rtv: ID3D11RenderTargetView,
    pub width: u32,
    pub height: u32,
    pub swap_chain: Option<IDXGISwapChain>,
    pub sync_interval: u32,
}

pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub rasterizer: ID3D11RasterizerState,
    pub depth_stencil: ID3D11DepthStencilState,
    pub sampler_linear_clamp: ID3D11SamplerState,
    pub sampler_linear_repeat: ID3D11SamplerState,
    pub sampler_point_repeat: ID3D11SamplerState,
    blend_off: ID3D11BlendState,
    blend_over: ID3D11BlendState,
    blend_keep_alpha: ID3D11BlendState,
    blend_keep_alpha_scale_rgb: ID3D11BlendState,
    cb_substrate: ID3D11Buffer,
    shader_cache: RefCell<HashMap<(&'static str, &'static str), (ID3D11VertexShader, ID3D11PixelShader)>>,
}

impl Gpu {
    pub fn new() -> Result<Self, GpuError> {
        let levels_11_1 = [D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0];
        let levels_11_0 = [D3D_FEATURE_LEVEL_11_0];
        let attempts = [
            (D3D_DRIVER_TYPE_HARDWARE, levels_11_1.as_slice()),
            (D3D_DRIVER_TYPE_HARDWARE, levels_11_0.as_slice()),
            (D3D_DRIVER_TYPE_WARP, levels_11_1.as_slice()),
            (D3D_DRIVER_TYPE_WARP, levels_11_0.as_slice()),
        ];

        let mut device = None;
        let mut context = None;
        let mut last_err = String::new();
        for (driver_type, levels) in attempts {
            device = None;
            context = None;
            let hr = unsafe {
                D3D11CreateDevice(
                    None,
                    driver_type,
                    HMODULE::default(),
                    D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                    Some(levels),
                    D3D11_SDK_VERSION,
                    Some(&mut device),
                    None,
                    Some(&mut context),
                )
            };
            match hr {
                Ok(()) => break,
                Err(e) => {
                    last_err = format!("{e} (driver={driver_type:?}, levels={})", levels.len());
                }
            }
        }
        if device.is_none() || context.is_none() {
            let err_msg = if last_err.is_empty() {
                "D3D11CreateDevice returned None".to_owned()
            } else {
                last_err
            };
            return Err(GpuError::PipelineCreate("D3D11CreateDevice", err_msg));
        }
        let device = device.ok_or(GpuError::NoDevice)?;
        let context = context.ok_or(GpuError::NoQueue)?;

        // Culling off and depth-clip enabled: all quads synthesize corners analytically and
        // collapse degenerate/blank instances by placing them at z = 2.0 (> w = 1.0).
        let raster_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: true.into(),
            DepthClipEnable: true.into(),
            ..Default::default()
        };
        let mut rasterizer = None;
        unsafe { device.CreateRasterizerState(&raster_desc, Some(&mut rasterizer)) }
            .map_err(|e| GpuError::PipelineCreate("rasterizer", e.to_string()))?;
        let rasterizer = rasterizer.ok_or_else(|| {
            GpuError::PipelineCreate("rasterizer", "CreateRasterizerState returned None".into())
        })?;

        let depth_desc = D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: false.into(),
            DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
            DepthFunc: D3D11_COMPARISON_ALWAYS,
            ..Default::default()
        };
        let mut depth_stencil = None;
        unsafe { device.CreateDepthStencilState(&depth_desc, Some(&mut depth_stencil)) }
            .map_err(|e| GpuError::PipelineCreate("depth_stencil", e.to_string()))?;
        let depth_stencil = depth_stencil.ok_or_else(|| {
            GpuError::PipelineCreate(
                "depth_stencil",
                "CreateDepthStencilState returned None".into(),
            )
        })?;

        let sampler_linear_clamp = make_sampler(
            &device,
            D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            D3D11_TEXTURE_ADDRESS_CLAMP,
        )?;
        let sampler_linear_repeat = make_sampler(
            &device,
            D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            D3D11_TEXTURE_ADDRESS_WRAP,
        )?;
        let sampler_point_repeat = make_sampler(
            &device,
            D3D11_FILTER_MIN_MAG_MIP_POINT,
            D3D11_TEXTURE_ADDRESS_WRAP,
        )?;

        let blend_off = make_blend(&device, Blend::Off)?;
        let blend_over = make_blend(&device, Blend::Over)?;
        let blend_keep_alpha = make_blend(&device, Blend::KeepAlpha)?;
        let blend_keep_alpha_scale_rgb = make_blend(&device, Blend::KeepAlphaScaleRgb)?;

        let cb_substrate = create_cb_with_device(&device, size_of::<SubstrateUniforms>())?;

        Ok(Self {
            device,
            context,
            rasterizer,
            depth_stencil,
            sampler_linear_clamp,
            sampler_linear_repeat,
            sampler_point_repeat,
            blend_off,
            blend_over,
            blend_keep_alpha,
            blend_keep_alpha_scale_rgb,
            cb_substrate,
            shader_cache: RefCell::new(HashMap::new()),
        })
    }

    pub fn pipeline(
        &self,
        label: &'static str,
        vertex: &'static str,
        fragment: &'static str,
        _format: DXGI_FORMAT,
        blending: bool,
    ) -> Result<Pipeline, GpuError> {
        self.pipeline_blend(
            label,
            vertex,
            fragment,
            _format,
            if blending { Blend::Over } else { Blend::Off },
        )
    }

    pub fn pipeline_blend(
        &self,
        label: &'static str,
        vertex: &'static str,
        fragment: &'static str,
        _format: DXGI_FORMAT,
        blend: Blend,
    ) -> Result<Pipeline, GpuError> {
        let blend = match blend {
            Blend::Off => self.blend_off.clone(),
            Blend::Over => self.blend_over.clone(),
            Blend::KeepAlpha => self.blend_keep_alpha.clone(),
            Blend::KeepAlphaScaleRgb => self.blend_keep_alpha_scale_rgb.clone(),
        };

        if let Some((vs, ps)) = self.shader_cache.borrow().get(&(vertex, fragment)).cloned() {
            return Ok(Pipeline { vs, ps, blend });
        }

        let source = shader_source_for(vertex, fragment)?;
        let vs = create_cached_vertex_shader(&self.device, label, &source, vertex)?;
        let ps = create_cached_pixel_shader(&self.device, label, &source, fragment)?;

        self.shader_cache
            .borrow_mut()
            .insert((vertex, fragment), (vs.clone(), ps.clone()));

        Ok(Pipeline { vs, ps, blend })
    }

    pub fn create_constant_buffer(&self, byte_width: usize) -> Result<ID3D11Buffer, GpuError> {
        create_cb_with_device(&self.device, byte_width)
    }

    pub fn upload_constant_buffer<T: Copy>(&self, cb: &ID3D11Buffer, data: &T) {
        let size = size_of::<T>();
        let rounded = (size.max(16) + 15) & !15;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        if unsafe {
            self.context
                .Map(cb, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))
        }
        .is_ok()
            && !mapped.pData.is_null()
        {
            unsafe {
                let dst = mapped.pData.cast::<u8>();
                std::ptr::copy_nonoverlapping((data as *const T).cast::<u8>(), dst, size);
                if rounded > size {
                    std::ptr::write_bytes(dst.add(size), 0, rounded - size);
                }
                self.context.Unmap(cb, 0);
            }
        }
    }

    pub fn cb_substrate(&self) -> &ID3D11Buffer {
        &self.cb_substrate
    }

    pub fn create_structured_buffer(
        &self,
        byte_width: usize,
        stride: u32,
        dynamic: bool,
    ) -> Result<StructuredBuffer, GpuError> {
        let stride = stride.max(4);
        let stride_usize = stride as usize;
        let capacity_bytes = byte_width.max(stride_usize).next_multiple_of(stride_usize);
        let desc = D3D11_BUFFER_DESC {
            ByteWidth: capacity_bytes as u32,
            Usage: if dynamic {
                D3D11_USAGE_DYNAMIC
            } else {
                D3D11_USAGE_DEFAULT
            },
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: if dynamic {
                D3D11_CPU_ACCESS_WRITE.0 as u32
            } else {
                0
            },
            MiscFlags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED.0 as u32,
            StructureByteStride: stride,
        };
        let mut buffer = None;
        unsafe { self.device.CreateBuffer(&desc, None, Some(&mut buffer)) }
            .map_err(|e| GpuError::PipelineCreate("structured buffer", e.to_string()))?;
        let buffer = buffer.ok_or_else(|| {
            GpuError::PipelineCreate("structured buffer", "CreateBuffer returned None".into())
        })?;

        let srv_desc = D3D11_SHADER_RESOURCE_VIEW_DESC {
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_UNKNOWN,
            ViewDimension: D3D_SRV_DIMENSION_BUFFER,
            Anonymous: windows::Win32::Graphics::Direct3D11::D3D11_SHADER_RESOURCE_VIEW_DESC_0 {
                Buffer: D3D11_BUFFER_SRV {
                    Anonymous1: D3D11_BUFFER_SRV_0 { FirstElement: 0 },
                    Anonymous2:
                        windows::Win32::Graphics::Direct3D11::D3D11_BUFFER_SRV_1 {
                            NumElements: (capacity_bytes / stride_usize) as u32,
                        },
                },
            },
        };
        let mut srv = None;
        unsafe {
            self.device
                .CreateShaderResourceView(&buffer, Some(&srv_desc), Some(&mut srv))
        }
        .map_err(|e| GpuError::PipelineCreate("structured buffer SRV", e.to_string()))?;
        let srv = srv.ok_or_else(|| {
            GpuError::PipelineCreate(
                "structured buffer SRV",
                "CreateShaderResourceView returned None".into(),
            )
        })?;

        Ok(StructuredBuffer {
            buffer,
            srv,
            capacity_bytes,
            stride,
        })
    }
}

fn create_cb_with_device(device: &ID3D11Device, byte_width: usize) -> Result<ID3D11Buffer, GpuError> {
    let aligned = (byte_width.max(16) + 15) & !15;
    let desc = D3D11_BUFFER_DESC {
        ByteWidth: aligned as u32,
        Usage: D3D11_USAGE_DYNAMIC,
        BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
        CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
        MiscFlags: 0,
        StructureByteStride: 0,
    };
    let mut cb = None;
    unsafe { device.CreateBuffer(&desc, None, Some(&mut cb)) }
        .map_err(|e| GpuError::PipelineCreate("constant buffer", e.to_string()))?;
    cb.ok_or_else(|| {
        GpuError::PipelineCreate("constant buffer", "CreateBuffer returned None".into())
    })
}

fn make_sampler(
    device: &ID3D11Device,
    filter: windows::Win32::Graphics::Direct3D11::D3D11_FILTER,
    address: windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE_ADDRESS_MODE,
) -> Result<ID3D11SamplerState, GpuError> {
    let desc = D3D11_SAMPLER_DESC {
        Filter: filter,
        AddressU: address,
        AddressV: address,
        AddressW: address,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D11_COMPARISON_ALWAYS,
        MaxLOD: D3D11_FLOAT32_MAX,
        ..Default::default()
    };
    let mut smp = None;
    unsafe { device.CreateSamplerState(&desc, Some(&mut smp)) }
        .map_err(|e| GpuError::PipelineCreate("sampler", e.to_string()))?;
    smp.ok_or_else(|| GpuError::PipelineCreate("sampler", "CreateSamplerState returned None".into()))
}

fn make_blend(device: &ID3D11Device, blend: Blend) -> Result<ID3D11BlendState, GpuError> {
    let rt = if blend == Blend::Off {
        D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: false.into(),
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            ..Default::default()
        }
    } else {
        let src_rgb: D3D11_BLEND = if blend == Blend::KeepAlphaScaleRgb {
            D3D11_BLEND_DEST_ALPHA
        } else {
            D3D11_BLEND_ONE
        };
        let (src_a, dst_a) = match blend {
            Blend::KeepAlpha | Blend::KeepAlphaScaleRgb => (D3D11_BLEND_ZERO, D3D11_BLEND_ONE),
            _ => (D3D11_BLEND_ONE, D3D11_BLEND_INV_SRC_ALPHA),
        };
        D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: src_rgb,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: src_a,
            DestBlendAlpha: dst_a,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        }
    };
    let mut desc = D3D11_BLEND_DESC::default();
    desc.RenderTarget[0] = rt;
    let mut state = None;
    unsafe { device.CreateBlendState(&desc, Some(&mut state)) }
        .map_err(|e| GpuError::PipelineCreate("blend state", e.to_string()))?;
    state.ok_or_else(|| {
        GpuError::PipelineCreate("blend state", "CreateBlendState returned None".into())
    })
}

fn shader_source_for(vertex: &'static str, fragment: &'static str) -> Result<String, GpuError> {
    const KEYPRESS: &str = include_str!("../../../../shaders/hlsl/keypress.hlsli");
    const SUBSTRATE: &str = include_str!("../../../../shaders/hlsl/substrate.hlsl");
    const CELL: &str = include_str!("../../../../shaders/hlsl/cell.hlsl");
    const QUAD: &str = include_str!("../../../../shaders/hlsl/quad.hlsl");
    const DECAY: &str = include_str!("../../../../shaders/hlsl/decay.hlsl");
    const UITEXT: &str = include_str!("../../../../shaders/hlsl/uitext.hlsl");
    const SHAPE: &str = include_str!("../../../../shaders/hlsl/shape.hlsl");

    match (vertex, fragment) {
        ("substrate_vertex", "substrate_fragment") => Ok(SUBSTRATE.to_owned()),
        ("cell_bg_vertex", "cell_bg_fragment")
        | ("cell_rule_vertex", "cell_rule_fragment")
        | ("block_gutter_vertex", "block_gutter_fragment")
        | ("cell_vertex", "cell_fragment") => Ok(format!("{KEYPRESS}\n{CELL}")),
        ("quad_vertex", "quad_fragment") => Ok(QUAD.to_owned()),
        ("decay_vertex", "decay_fragment") => Ok(DECAY.to_owned()),
        ("ui_text_vertex", "ui_text_fragment") => Ok(format!("{KEYPRESS}\n{UITEXT}")),
        ("shape_vertex", "shape_fragment") => Ok(SHAPE.to_owned()),
        _ => Err(GpuError::FunctionMissing(vertex)),
    }
}

fn fnv1a64(parts: &[&[u8]]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for &part in parts {
        for &byte in part {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn shader_cache_path(entry: &str, target: &str, source: &str) -> Option<PathBuf> {
    let local_app_data = std::env::var_os("LOCALAPPDATA").filter(|s| !s.is_empty())?;
    let hash = fnv1a64(&[entry.as_bytes(), target.as_bytes(), source.as_bytes()]);
    Some(
        PathBuf::from(local_app_data)
            .join("metalterm")
            .join("shader-cache")
            .join(format!("{entry}_{target}_{hash:016x}.dxbc")),
    )
}

fn write_cache_best_effort(path: &PathBuf, bytes: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
    unsafe {
        std::slice::from_raw_parts(
            blob.GetBufferPointer().cast::<u8>(),
            blob.GetBufferSize(),
        )
    }
}

fn create_cached_vertex_shader(
    device: &ID3D11Device,
    label: &'static str,
    source: &str,
    entry: &'static str,
) -> Result<ID3D11VertexShader, GpuError> {
    let target = "vs_5_0";
    let cache_path = shader_cache_path(entry, target, source);
    if let Some(ref path) = cache_path
        && let Ok(cached) = std::fs::read(path)
    {
        let mut vs = None;
        if unsafe { device.CreateVertexShader(&cached, None, Some(&mut vs)) }.is_ok()
            && let Some(vs) = vs
        {
            return Ok(vs);
        }
        let _ = std::fs::remove_file(path);
    }

    let blob = compile_hlsl(label, source, entry, target)?;
    let bytes = blob_bytes(&blob);
    let mut vs = None;
    unsafe { device.CreateVertexShader(bytes, None, Some(&mut vs)) }
        .map_err(|e| GpuError::PipelineCreate(label, e.to_string()))?;
    let vs = vs.ok_or_else(|| {
        GpuError::PipelineCreate(label, "CreateVertexShader returned None".into())
    })?;
    if let Some(ref path) = cache_path {
        write_cache_best_effort(path, bytes);
    }
    Ok(vs)
}

fn create_cached_pixel_shader(
    device: &ID3D11Device,
    label: &'static str,
    source: &str,
    entry: &'static str,
) -> Result<ID3D11PixelShader, GpuError> {
    let target = "ps_5_0";
    let cache_path = shader_cache_path(entry, target, source);
    if let Some(ref path) = cache_path
        && let Ok(cached) = std::fs::read(path)
    {
        let mut ps = None;
        if unsafe { device.CreatePixelShader(&cached, None, Some(&mut ps)) }.is_ok()
            && let Some(ps) = ps
        {
            return Ok(ps);
        }
        let _ = std::fs::remove_file(path);
    }

    let blob = compile_hlsl(label, source, entry, target)?;
    let bytes = blob_bytes(&blob);
    let mut ps = None;
    unsafe { device.CreatePixelShader(bytes, None, Some(&mut ps)) }
        .map_err(|e| GpuError::PipelineCreate(label, e.to_string()))?;
    let ps = ps.ok_or_else(|| {
        GpuError::PipelineCreate(label, "CreatePixelShader returned None".into())
    })?;
    if let Some(ref path) = cache_path {
        write_cache_best_effort(path, bytes);
    }
    Ok(ps)
}

fn compile_hlsl(
    label: &'static str,
    source: &str,
    entry: &'static str,
    target: &str,
) -> Result<ID3DBlob, GpuError> {
    let source_name = CString::new(label).unwrap_or_default();
    let entry_c = CString::new(entry).unwrap_or_default();
    let target_c = CString::new(target).unwrap_or_default();
    let mut code = None;
    let mut err = None;
    let hr = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR(source_name.as_ptr().cast()),
            None,
            None,
            PCSTR(entry_c.as_ptr().cast()),
            PCSTR(target_c.as_ptr().cast()),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut err),
        )
    };
    if let Err(e) = hr {
        let msg = err
            .and_then(|blob| unsafe {
                let ptr = blob.GetBufferPointer().cast::<u8>();
                let len = blob.GetBufferSize();
                if ptr.is_null() || len == 0 {
                    None
                } else {
                    Some(String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned())
                }
            })
            .unwrap_or_else(|| e.to_string());
        return Err(GpuError::PipelineCreate(label, msg));
    }
    code.ok_or_else(|| GpuError::FunctionMissing(entry))
}
