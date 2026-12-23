//! Layout formatting context solvers.

pub mod box_model;

pub use box_model::{
    clamp_content_size, resolve_border, resolve_definite_content_height, resolve_margin_value,
    resolve_padding, resolve_size_to_content, solve_block_horizontal, HorizontalBoxSolution,
};
