//! Layout formatting context solvers.

pub mod bfc;
pub mod box_model;
pub mod flex;
pub mod ifc;
pub mod margin_collapse;
pub mod positioned;

pub use box_model::{
    clamp_content_size, resolve_border, resolve_definite_content_height, resolve_margin_value,
    resolve_padding, resolve_size_to_content, solve_block_horizontal, HorizontalBoxSolution,
};
pub use margin_collapse::{BfcFloatExclusion, CollapsibleMargin};
