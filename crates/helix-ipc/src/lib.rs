//! Zero-unsafe typed framed IPC protocol (`HLXI` v1) for Helix Engine (Phase 11).

#![forbid(unsafe_code)]

pub mod channel;
pub mod error;
pub mod limits;
pub mod protocol;

pub use channel::{BrokerCapabilityGate, CorrelationTracker, IpcFrameReader, IpcFrameWriter};
pub use error::IpcError;
pub use limits::IpcLimits;
pub use protocol::{
    parse_frame_header, BrowserToRenderer, RendererToBrowser, IPC_HEADER_BYTES, IPC_MAGIC,
    IPC_VERSION,
};
