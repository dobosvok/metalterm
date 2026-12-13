//! macOS Metal device, command queue, and `.metallib` pipeline compilation.

use std::path::PathBuf;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2_foundation::{NSString, NSURL};
use objc2_metal::{
    MTLCommandQueue, MTLCopyAllDevices, MTLCreateSystemDefaultDevice, MTLDevice, MTLLibrary,
    MTLPixelFormat, MTLRenderPipelineDescriptor, MTLRenderPipelineState,
};

use super::{Blend, GpuError};

/// Pixel format of the window drawable on the fast path.
///
/// `_srgb`, deliberately, against the design's own choice — see its fast-path note. The fast path renders
/// glyphs straight into the drawable, so the hardware has to linearize for blending and
/// re-encode on write. The manual encode stays in the composite pass, which targets a
/// linear `rgba16Float` intermediate instead.
pub const DRAWABLE_FORMAT: MTLPixelFormat = MTLPixelFormat::BGRA8Unorm_sRGB;

/// What the Metal layer can see, for a start-up failure report.
///
/// Deliberately **not** a device chooser. Apple documents `MTLCreateSystemDefaultDevice` as
/// returning `nil` on macOS when the process is not linked against CoreGraphics, so a nil
/// default with a non-empty `MTLCopyAllDevices` is a linkage bug in this binary, while an empty
/// list is a machine with no usable Metal device at all. Those want opposite answers, and
/// picking a device off the list would hide which one happened.
///
/// Names only — no serial numbers, no registry IDs, nothing tied to the user.
#[must_use]
pub fn device_report() -> String {
    let default = MTLCreateSystemDefaultDevice();
    let all = MTLCopyAllDevices();
    let names: Vec<String> = all.iter().map(|d| d.name().to_string()).collect();
    format!(
        "MTLCreateSystemDefaultDevice: {}; MTLCopyAllDevices: {} [{}]",
        default.map_or_else(|| "nil".to_owned(), |d| d.name().to_string()),
        names.len(),
        names.join(", ")
    )
}

/// Resolves the `.metallib`, preferring a bundled copy so a shipped `.app` never
/// depends on a build-time path.
pub fn metallib_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        // <App>.app/Contents/MacOS/<exe> → <App>.app/Contents/Resources/default.metallib
        if let Some(resources) = exe.parent().and_then(|p| p.parent()) {
            let bundled = resources.join("Resources/default.metallib");
            if bundled.is_file() {
                return bundled;
            }
        }
    }
    PathBuf::from(env!("MT_METALLIB"))
}

pub struct Gpu {
    pub device: Retained<ProtocolObject<dyn MTLDevice>>,
    pub queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    pub library: Retained<ProtocolObject<dyn MTLLibrary>>,
}

impl Gpu {
    pub fn new() -> Result<Self, GpuError> {
        let device = MTLCreateSystemDefaultDevice().ok_or(GpuError::NoDevice)?;
        let queue = device.newCommandQueue().ok_or(GpuError::NoQueue)?;

        let path = metallib_path();
        if !path.is_file() {
            return Err(GpuError::MetallibMissing(path));
        }
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        let library = device
            .newLibraryWithURL_error(&url)
            .map_err(|e| GpuError::LibraryLoad(e.localizedDescription().to_string()))?;

        Ok(Self {
            device,
            queue,
            library,
        })
    }

    /// Builds a render pipeline from a vertex/fragment pair, with premultiplied-alpha
    /// blending as the design specifies.
    pub fn pipeline(
        &self,
        label: &'static str,
        vertex: &'static str,
        fragment: &'static str,
        format: MTLPixelFormat,
        blending: bool,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>, GpuError> {
        self.pipeline_with(
            label,
            vertex,
            fragment,
            format,
            if blending { Blend::Over } else { Blend::Off },
        )
    }

    /// The same, with the blend spelled out. A small number of alpha-preserving paths
    /// need something other than `Blend::Over`; the `bool` above stays the door used by
    /// everything else.
    pub fn pipeline_blend(
        &self,
        label: &'static str,
        vertex: &'static str,
        fragment: &'static str,
        format: MTLPixelFormat,
        blend: Blend,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>, GpuError> {
        self.pipeline_with(label, vertex, fragment, format, blend)
    }

    fn pipeline_with(
        &self,
        label: &'static str,
        vertex: &'static str,
        fragment: &'static str,
        format: MTLPixelFormat,
        blend: Blend,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>, GpuError> {
        let vfn = self
            .library
            .newFunctionWithName(&NSString::from_str(vertex))
            .ok_or(GpuError::FunctionMissing(vertex))?;
        let ffn = self
            .library
            .newFunctionWithName(&NSString::from_str(fragment))
            .ok_or(GpuError::FunctionMissing(fragment))?;

        let desc = MTLRenderPipelineDescriptor::new();
        desc.setLabel(Some(&NSString::from_str(label)));
        desc.setVertexFunction(Some(&vfn));
        desc.setFragmentFunction(Some(&ffn));

        let att = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
        att.setPixelFormat(format);
        if blend != Blend::Off {
            use objc2_metal::{MTLBlendFactor, MTLBlendOperation};
            att.setBlendingEnabled(true);
            att.setRgbBlendOperation(MTLBlendOperation::Add);
            att.setAlphaBlendOperation(MTLBlendOperation::Add);
            att.setSourceRGBBlendFactor(if blend == Blend::KeepAlphaScaleRgb {
                MTLBlendFactor::DestinationAlpha
            } else {
                MTLBlendFactor::One
            });
            att.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
            // `KeepAlpha` drops the source out of the alpha channel and keeps the
            // destination's whole: `0 * src + 1 * dst`.
            let (src_a, dst_a) = match blend {
                Blend::KeepAlpha | Blend::KeepAlphaScaleRgb => {
                    (MTLBlendFactor::Zero, MTLBlendFactor::One)
                }
                _ => (MTLBlendFactor::One, MTLBlendFactor::OneMinusSourceAlpha),
            };
            att.setSourceAlphaBlendFactor(src_a);
            att.setDestinationAlphaBlendFactor(dst_a);
        }

        self.device
            .newRenderPipelineStateWithDescriptor_error(&desc)
            .map_err(|e| GpuError::PipelineCreate(label, e.localizedDescription().to_string()))
    }
}
