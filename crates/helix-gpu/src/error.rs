//! Structured error types for the `helix-gpu` backend.

use std::fmt;

use helix_core::HelixError;

use crate::adapter::AdapterPreference;

/// Errors returned by GPU initialization, resource management, rendering, and readback.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GpuError {
    /// A defensive [`crate::GpuLimits`] ceiling was exceeded or overflowed.
    LimitExceeded(HelixError),
    /// No compatible GPU adapter satisfied the requested policy and capabilities.
    NoSuitableAdapter {
        /// Requested adapter selection policy.
        preference: AdapterPreference,
        /// Human-readable reason.
        detail: String,
    },
    /// Logical device creation failed.
    DeviceRequestFailed(String),
    /// The GPU device was lost during or before rendering.
    DeviceLost(String),
    /// A GPU out-of-memory error occurred.
    OutOfMemory(String),
    /// A GPU validation error occurred.
    ValidationError(String),
    /// A required texture format is unsupported by the active adapter.
    UnsupportedFormat(String),
    /// Output or texture dimensions are zero or otherwise invalid.
    InvalidDimensions {
        /// Requested width in pixels.
        width: u32,
        /// Requested height in pixels.
        height: u32,
    },
    /// Texture-to-CPU readback or staging buffer mapping failed.
    ReadbackFailed(String),
    /// Window surface configuration, acquisition, or presentation failed.
    SurfaceError(String),
    /// An underlying `helix-paint` operation (e.g. text shaping or limits) failed.
    PaintError(HelixError),
}

impl From<HelixError> for GpuError {
    fn from(err: HelixError) -> Self {
        Self::LimitExceeded(err)
    }
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LimitExceeded(err) => write!(f, "GPU limit exceeded: {err}"),
            Self::NoSuitableAdapter { preference, detail } => {
                write!(f, "no suitable GPU adapter for {preference:?}: {detail}")
            }
            Self::DeviceRequestFailed(msg) => write!(f, "GPU device request failed: {msg}"),
            Self::DeviceLost(msg) => write!(f, "GPU device lost: {msg}"),
            Self::OutOfMemory(msg) => write!(f, "GPU out of memory: {msg}"),
            Self::ValidationError(msg) => write!(f, "GPU validation error: {msg}"),
            Self::UnsupportedFormat(msg) => write!(f, "unsupported GPU texture format: {msg}"),
            Self::InvalidDimensions { width, height } => {
                write!(
                    f,
                    "invalid GPU surface/texture dimensions: {width}x{height}"
                )
            }
            Self::ReadbackFailed(msg) => write!(f, "GPU readback failed: {msg}"),
            Self::SurfaceError(msg) => write!(f, "GPU surface error: {msg}"),
            Self::PaintError(err) => write!(f, "paint error during GPU render: {err}"),
        }
    }
}

impl std::error::Error for GpuError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LimitExceeded(err) | Self::PaintError(err) => Some(err),
            _ => None,
        }
    }
}
