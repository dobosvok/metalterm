//! DXGI flip-model swap chain and sRGB backbuffer RTV for a Win32 HWND.

use mt_gpu::gpu::{D3d11Drawable, Gpu};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_RENDER_TARGET_VIEW_DESC, D3D11_RENDER_TARGET_VIEW_DESC_0, D3D11_RTV_DIMENSION_TEXTURE2D,
    D3D11_TEX2D_RTV, ID3D11Device, ID3D11RenderTargetView, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_UNSPECIFIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_MWA_NO_ALT_ENTER, DXGI_SCALING_STRETCH,
    DXGI_SWAP_CHAIN_DESC1, DXGI_SWAP_CHAIN_FLAG, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_SWAP_EFFECT_FLIP_DISCARD, DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
    DXGI_USAGE_RENDER_TARGET_OUTPUT, IDXGIAdapter, IDXGIAdapter1, IDXGIDevice, IDXGIFactory2,
    IDXGISwapChain, IDXGISwapChain1,
};
use windows_core::Interface;

pub struct SwapChainSurface {
    swap_chain: IDXGISwapChain1,
    rtv: Option<ID3D11RenderTargetView>,
    width: u32,
    height: u32,
    flags: DXGI_SWAP_CHAIN_FLAG,
    is_blt: bool,
}

fn is_virtual_or_software_adapter(adapter: &IDXGIAdapter) -> bool {
    let Ok(adapter1) = adapter.cast::<IDXGIAdapter1>() else {
        return false;
    };
    let Ok(desc) = (unsafe { adapter1.GetDesc1() }) else {
        return false;
    };
    if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
        return true;
    }
    if matches!(desc.VendorId, 0x1414 | 0x1AF4 | 0x1B36 | 0x15AD | 0x80EE | 0x1AB8) {
        return true;
    }
    let end = desc
        .Description
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(desc.Description.len());
    let name = String::from_utf16_lossy(&desc.Description[..end]).to_ascii_lowercase();
    [
        "basic render",
        "warp",
        "virtio",
        "red hat",
        "qemu",
        "qxl",
        "vmware",
        "virtualbox",
        "parallels",
        "hyper-v",
        "virtual",
    ]
    .iter()
    .any(|needle| name.contains(needle))
}

fn prefer_blt_swap_effect(adapter: &IDXGIAdapter) -> bool {
    if let Ok(mode) = std::env::var("MT_WIN_SWAP_EFFECT") {
        let lower = mode.trim().to_ascii_lowercase();
        if lower == "blt" || lower == "discard" {
            return true;
        }
        if lower == "flip" {
            return false;
        }
    }
    is_virtual_or_software_adapter(adapter)
}

impl SwapChainSurface {
    pub fn new(gpu: &Gpu, hwnd: HWND, width: u32, height: u32) -> Result<Self, String> {
        let width = width.max(1);
        let height = height.max(1);

        let dxgi_device: IDXGIDevice = gpu
            .device
            .cast()
            .map_err(|e| format!("IDXGIDevice cast: {e}"))?;
        let adapter = unsafe { dxgi_device.GetAdapter() }
            .map_err(|e| format!("IDXGIDevice::GetAdapter: {e}"))?;
        let factory: IDXGIFactory2 = unsafe { adapter.GetParent() }
            .map_err(|e| format!("IDXGIAdapter::GetParent: {e}"))?;

        let blt_attempts = [
            (
                DXGI_SWAP_EFFECT_DISCARD,
                1u32,
                DXGI_SCALING_STRETCH,
                DXGI_ALPHA_MODE_UNSPECIFIED,
                DXGI_SWAP_CHAIN_FLAG(0),
            ),
            (
                DXGI_SWAP_EFFECT_FLIP_DISCARD,
                2,
                DXGI_SCALING_STRETCH,
                DXGI_ALPHA_MODE_UNSPECIFIED,
                DXGI_SWAP_CHAIN_FLAG(0),
            ),
            (
                DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                2,
                DXGI_SCALING_STRETCH,
                DXGI_ALPHA_MODE_UNSPECIFIED,
                DXGI_SWAP_CHAIN_FLAG(0),
            ),
        ];
        let flip_attempts = [
            (
                DXGI_SWAP_EFFECT_FLIP_DISCARD,
                2u32,
                DXGI_SCALING_STRETCH,
                DXGI_ALPHA_MODE_UNSPECIFIED,
                DXGI_SWAP_CHAIN_FLAG(0),
            ),
            (
                DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                2,
                DXGI_SCALING_STRETCH,
                DXGI_ALPHA_MODE_UNSPECIFIED,
                DXGI_SWAP_CHAIN_FLAG(0),
            ),
            (
                DXGI_SWAP_EFFECT_DISCARD,
                1,
                DXGI_SCALING_STRETCH,
                DXGI_ALPHA_MODE_UNSPECIFIED,
                DXGI_SWAP_CHAIN_FLAG(0),
            ),
        ];
        let attempts = if prefer_blt_swap_effect(&adapter) {
            blt_attempts
        } else {
            flip_attempts
        };
        let mut created = None;
        let mut last_err = String::new();
        for (swap_effect, buffer_count, scaling, alpha_mode, flags) in attempts {
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: width,
                Height: height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                Stereo: false.into(),
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: buffer_count,
                Scaling: scaling,
                SwapEffect: swap_effect,
                AlphaMode: alpha_mode,
                Flags: flags.0 as u32,
            };
            match unsafe { factory.CreateSwapChainForHwnd(&gpu.device, hwnd, &desc, None, None) } {
                Ok(sc) => {
                    created = Some((sc, flags, swap_effect == DXGI_SWAP_EFFECT_DISCARD));
                    break;
                }
                Err(e) => {
                    last_err = format!(
                        "CreateSwapChainForHwnd({swap_effect:?}, {buffer_count}, {scaling:?}, {flags:?}): {e}"
                    );
                }
            }
        }
        let (swap_chain, flags, is_blt) = created.ok_or(last_err)?;

        let _ = unsafe { factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER) };
        let rtv = create_srgb_rtv(&gpu.device, &swap_chain)?;

        Ok(Self {
            swap_chain,
            rtv: Some(rtv),
            width,
            height,
            flags,
            is_blt,
        })
    }

    pub fn resize(&mut self, gpu: &Gpu, width: u32, height: u32) -> Result<(), String> {
        let width = width.max(1);
        let height = height.max(1);
        if self.width == width && self.height == height && self.rtv.is_some() {
            return Ok(());
        }

        // Release all references to backbuffers before resizing a flip-model swap chain.
        self.rtv = None;
        unsafe {
            gpu.context.OMSetRenderTargets(None, None);
            gpu.context.Flush();
            self.swap_chain
                .ResizeBuffers(0, width, height, DXGI_FORMAT_B8G8R8A8_UNORM, self.flags)
                .map_err(|e| format!("ResizeBuffers: {e}"))?;
        }

        self.width = width;
        self.height = height;
        self.rtv = Some(create_srgb_rtv(&gpu.device, &self.swap_chain)?);
        Ok(())
    }

    pub fn drawable(&self, vsync: bool) -> Option<D3d11Drawable> {
        let rtv = self.rtv.as_ref()?.clone();
        let swap_chain: Option<IDXGISwapChain> = self.swap_chain.cast().ok();
        Some(D3d11Drawable {
            rtv,
            width: self.width,
            height: self.height,
            swap_chain,
            sync_interval: if self.is_blt { 0 } else { u32::from(vsync) },
        })
    }
}

fn create_srgb_rtv(
    device: &ID3D11Device,
    swap_chain: &IDXGISwapChain1,
) -> Result<ID3D11RenderTargetView, String> {
    let backbuffer: ID3D11Texture2D = unsafe { swap_chain.GetBuffer(0) }
        .map_err(|e| format!("IDXGISwapChain1::GetBuffer: {e}"))?;
    let rtv_desc = D3D11_RENDER_TARGET_VIEW_DESC {
        Format: DXGI_FORMAT_B8G8R8A8_UNORM_SRGB,
        ViewDimension: D3D11_RTV_DIMENSION_TEXTURE2D,
        Anonymous: D3D11_RENDER_TARGET_VIEW_DESC_0 {
            Texture2D: D3D11_TEX2D_RTV { MipSlice: 0 },
        },
    };
    let mut rtv = None;
    unsafe { device.CreateRenderTargetView(&backbuffer, Some(&rtv_desc), Some(&mut rtv)) }
        .map_err(|e| format!("CreateRenderTargetView: {e}"))?;
    rtv.ok_or_else(|| "CreateRenderTargetView returned None".to_owned())
}
