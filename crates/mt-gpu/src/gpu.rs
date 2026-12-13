//! Device, queue, and shader library acquisition.
//!
//! Every failure here is fatal-at-startup and reported as a typed error, never a
//! panic: `mt-shell` turns these into a user alert (spec §6).

use std::fmt;
use std::path::PathBuf;

#[derive(Debug)]
pub enum GpuError {
    NoDevice,
    NoQueue,
    MetallibMissing(PathBuf),
    LibraryLoad(String),
    FunctionMissing(&'static str),
    PipelineCreate(&'static str, String),
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDevice => write!(f, "no GPU device available"),
            Self::NoQueue => write!(f, "could not create a GPU command queue"),
            Self::MetallibMissing(p) => write!(f, "shader library not found at {}", p.display()),
            Self::LibraryLoad(e) => write!(f, "could not load the shader library: {e}"),
            Self::FunctionMissing(n) => write!(f, "shader function `{n}` missing from the library"),
            Self::PipelineCreate(n, e) => write!(f, "could not create pipeline `{n}`: {e}"),
        }
    }
}

impl GpuError {
    /// Which stage of bring-up this is, as a short stable word.
    #[must_use]
    pub fn stage(&self) -> &'static str {
        match self {
            Self::NoDevice => "GPU device creation",
            Self::NoQueue => "command queue creation",
            Self::MetallibMissing(_) => "shader library lookup",
            Self::LibraryLoad(_) => "shader library load",
            Self::FunctionMissing(_) => "shader function lookup",
            Self::PipelineCreate(..) => "pipeline creation",
        }
    }
}

impl std::error::Error for GpuError {}

/// How a pass reaches the drawable.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Blend {
    /// No blend unit at all: the pass owns every pixel it covers.
    Off,
    /// Premultiplied `over`, as the design specifies. Everything that draws on top of something
    /// else uses this.
    Over,
    /// Premultiplied `over` on the colour, with the destination's **alpha** left exactly
    /// as it was found.
    ///
    /// The unfocused split wash uses it. A window with `window.opacity` below 1 carries
    /// that alpha in the drawable, and a plain `over` raises it — the pane that lost focus
    /// would come out *less* transparent than the one that has it.
    KeepAlpha,
    /// As [`Self::KeepAlpha`], but weights source RGB by destination alpha. This lets an
    /// ordinary premultiplied shape remain premultiplied over a translucent drawable
    /// without changing the established wash pipeline's pixel output.
    KeepAlphaScaleRgb,
}

#[cfg(target_os = "macos")]
#[path = "gpu/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "gpu/windows.rs"]
mod platform;

pub use platform::*;
