//! Arena-based WHATWG DOM implementation for Helix Engine.
//!
//! Design highlights:
//! - Intrusive doubly-linked sibling pointers inside `helix-core::Arena` (zero per-node child `Vec`).
//! - Side-table `EventTargetState` storage (zero memory overhead on nodes without listeners).
//! - Direct `helix_html::TreeSink` implementation (no intermediate HTML tree copy).
//! - Real `<template>.content` inert `DocumentFragment` owned by an inert template document ID.

#![forbid(unsafe_code)]

pub mod document;
pub mod error;
pub mod events;
pub mod html_integration;
pub mod mutation;
pub mod node;
pub mod traversal;

pub use document::Document;
pub use error::DomError;
pub use html_integration::parse_html_fragment_standalone;
pub use node::{DocumentId, DomAttribute, ElementData, Node, NodeId, NodeKind};
