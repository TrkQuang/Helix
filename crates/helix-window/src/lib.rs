//! Interactive OS windowing, `winit` event loop (`ControlFlow::Wait`), direct `wgpu`
//! swapchain presentation, and independent `softbuffer` CPU fallback (Phase 8).

#![forbid(unsafe_code)]

pub mod app;
pub mod input_map;
pub mod presenter;

pub use app::{run_browser_window, BrowserWindowConfig, WakeEvent, WindowRunReport};
pub use presenter::{PresentOutcome, WindowPresenter};
