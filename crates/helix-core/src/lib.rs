//! Core safe, zero-dependency primitives for Helix Engine.
//!
//! This crate provides foundational data structures shared across all higher-level
//! browser engine subsystems (HTML, DOM, CSS, Style, Layout, Paint, JS, Fetch, Security).

#![forbid(unsafe_code)]

pub mod arena;
pub mod color;
pub mod diagnostics;
pub mod error;
pub mod geometry;
pub mod intern;
pub mod limits;
pub mod origin;

pub use arena::{Arena, Index};
pub use color::Color;
pub use diagnostics::{Diagnostic, DiagnosticSink, Severity, SourcePos, Span, Subsystem};
pub use error::HelixError;
pub use geometry::{EdgeSizes, Point, Rect, Size};
pub use intern::{Atom, StringInterner};
pub use limits::ResourceLimits;
pub use origin::{OriginGenerator, SecurityOrigin};
