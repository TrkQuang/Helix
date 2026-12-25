/* This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/. */

#![deny(unsafe_code)]
#![deny(clippy::unwrap_used)]
#![deny(clippy::panic)]

use std::cell::Cell;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use crossbeam_channel::Sender;
use embedder_traits::{EventLoopWaker, ShutdownState};
use paint_api::{
    PaintMessage, PaintProxy, WebRenderExternalImageApi, WebRenderExternalImageIdManager,
};
use profile_traits::{mem, time};
use servo_base::generic_channel::RoutedReceiver;
use servo_constellation_traits::EmbedderToConstellationMessage;

pub use crate::paint::{Paint, WebRenderDebugOption};

/// Factory registered by the embedder (Helix) to install a custom WebRender
/// `ExternalImage` handler for [`WebRenderImageHandlerType::Media`].
pub type MediaExternalImageHandlerFactory = Box<
    dyn Fn(WebRenderExternalImageIdManager) -> Option<Box<dyn WebRenderExternalImageApi>>
        + Send
        + Sync,
>;

static CUSTOM_MEDIA_HANDLER_FACTORY: OnceLock<Mutex<Option<MediaExternalImageHandlerFactory>>> =
    OnceLock::new();

/// Registers a custom [`WebRenderExternalImageApi`] factory for media video frames.
///
/// Replaces the default `GLPlayerExternalImages` handler inside `Painter::new` without
/// modifying upstream `servo-media-thread` or `servo-script`.
pub fn set_custom_media_external_image_handler_factory(
    factory: Option<MediaExternalImageHandlerFactory>,
) {
    let slot = CUSTOM_MEDIA_HANDLER_FACTORY.get_or_init(|| Mutex::new(None));
    if let Ok(mut guard) = slot.lock() {
        *guard = factory;
    }
}

pub(crate) fn create_custom_media_external_image_handler(
    id_manager: WebRenderExternalImageIdManager,
) -> Option<Box<dyn WebRenderExternalImageApi>> {
    let slot = CUSTOM_MEDIA_HANDLER_FACTORY.get()?;
    let guard = slot.lock().ok()?;
    guard.as_ref().and_then(|f| f(id_manager))
}

pub use paint_api::WebRenderImageHandlerType as _HelixKeepHandlerType;

#[macro_use]
mod tracing;

mod paint;
mod painter;
mod pinch_zoom;
mod pipeline_details;
mod refresh_driver;
mod render_notifier;
mod screenshot;
mod touch;
mod web_content_animation;
#[cfg(feature = "webgl")]
mod webrender_external_images;
mod webview_renderer;

/// Data used to initialize the `Paint` subsystem.
pub struct InitialPaintState {
    /// A channel to `Paint`.
    pub paint_proxy: PaintProxy,
    /// A port on which messages inbound to `Paint` can be received.
    pub receiver: RoutedReceiver<PaintMessage>,
    /// A channel to the constellation.
    pub embedder_to_constellation_sender: Sender<EmbedderToConstellationMessage>,
    /// A channel to the time profiler thread.
    pub time_profiler_chan: time::ProfilerChan,
    /// A channel to the memory profiler thread.
    pub mem_profiler_chan: mem::ProfilerChan,
    /// A shared state which tracks whether Servo has started or has finished
    /// shutting down.
    pub shutdown_state: Rc<Cell<ShutdownState>>,
    /// An [`EventLoopWaker`] used in order to wake up the embedder when it is
    /// time to paint.
    pub event_loop_waker: Box<dyn EventLoopWaker>,
}
