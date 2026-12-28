//! Isolated Windows Media Foundation (WMF), D3D11/DXVA, and WASAPI multimedia engine
//! for Helix Browser (Phase 14.0).
//!
//! All COM / Win32 / WMF / WASAPI `unsafe` FFI is strictly isolated inside `wmf`, `wasapi`,
//! and `pipe` with audited `// SAFETY:` comments. Protocol, limits, clock, codec parsing,
//! and broker orchestration are 100% safe Rust.

pub mod clock;
pub mod codec;
pub mod error;
pub mod fmp4;
pub mod limits;
pub mod protocol;

#[cfg(windows)]
pub mod broker;
#[cfg(windows)]
pub mod pipe;
#[cfg(windows)]
pub mod sandbox;
#[cfg(windows)]
pub mod utility;
#[cfg(windows)]
pub mod wasapi;
#[cfg(windows)]
pub mod wmf;

pub use clock::{AvSyncClock, SyncDecision};
pub use codec::{CodecCapability, CodecSupportLevel, MediaCapabilities};
pub use error::MediaError;
pub use fmp4::{
    parse_init_segment, parse_media_segment, Fmp4BufferedRange, Fmp4FileType, Fmp4InitSegment,
    Fmp4Limits, Fmp4MdatRange, Fmp4MediaSegment, Fmp4MovieFragment, Fmp4SegmentBuffer,
    Fmp4TrackFragment, Fmp4TrackFragmentHeader, Fmp4TrackInfo, Fmp4TrackKind, Fmp4TrackRun,
    Fmp4TrackSummary, Fmp4TrunSample, FourCc,
};
pub use limits::{
    FrameBufferPool, FrameLifecycleSlot, FrameLifecycleState, FrameSlotRing, MediaLimits,
};
pub use protocol::{
    MediaCommand, MediaEvent, MediaMetadata, MediaPlaybackState, MediaPlayerMetrics,
    AUTH_TOKEN_LEN, PROTOCOL_VERSION,
};

#[cfg(windows)]
pub use broker::{
    GpuFrameRegistry, GpuFrameRegistrySnapshot, GpuReadyFrame, MediaBridgeClient, MediaBroker,
    MediaBrokerStats, MediaPlayerClient,
};
#[cfg(windows)]
pub use sandbox::{
    query_current_logon_sid_string, run_self_security_probe, spawn_sandboxed_media_process,
    SandboxedMediaChild, SelfSecurityReport,
};
#[cfg(windows)]
pub use utility::run_media_utility_process;
#[cfg(windows)]
pub use wmf::d3d11::{enumerate_dxgi_adapters, D3d11VideoContext, DxgiAdapterInfo};
#[cfg(windows)]
pub use wmf::probe::probe_host_codecs;
#[cfg(windows)]
pub use wmf::shared_texture::{
    duplicate_shared_handle_from_process, duplicate_shared_handle_from_self,
    readback_bgra_for_verification, D3d11Nv12Converter, ImportedSharedTexture, SharedFrameMetadata,
    SharedGpuSurface, SharedPixelFormat, VideoColorSpace, VideoNominalRange, WmfNv12GpuDecoder,
};
#[cfg(windows)]
pub use wmf::synth::{generate_test_mp4, generate_test_wav};
#[cfg(windows)]
pub use wmf::wgl_interop::{
    close_interop_device, is_wgl_dx_interop_available, open_interop_device,
    set_resource_share_handle, WglD3d11VideoPresenter, WglInteropTexture,
};
