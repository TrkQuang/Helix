//! `#![forbid(unsafe_code)]` `WebRender` `ExternalImage` bridge for GPU video frames.
//!
//! Replaces Servo's upstream blocking `GLPlayerExternalImages` handler inside `Painter::new`
//! via `paint::set_custom_media_external_image_handler_factory()`.
//!
//! All D3D11/WGL/COM FFI lives strictly inside `helix-media::WglD3d11VideoPresenter`;
//! this module contains **zero** `unsafe` code and **never** sends raw DXGI handles to
//! `AppContainer` content processes.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use euclid::default::Size2D;
use gleam::gl::{self, Gl};
use helix_media::{GpuFrameRegistry, WglD3d11VideoPresenter};
use media::{GLPlayerMsg, WindowGLContext};
use paint_api::{ExternalImageSource, WebRenderExternalImageApi};
use servo_base::generic_channel::{self, GenericReceiver, GenericSender};

// Bound UI/WebRender-thread wait to one 60 Hz frame budget (~16 ms), which is >200x above
// the measured ~0.081 ms IDXGIKeyedMutex handoff latency while avoiding 100 ms UI freezes.
const GLPLAYER_LOCK_TIMEOUT: Duration = Duration::from_millis(16);
const KEYED_MUTEX_TIMEOUT_MS: u32 = 16;

/// Per-player state cached on the UI/WebRender thread.
struct PlayerGlSlot {
    gl_texture_id: u32,
    gpu_token: u32,
    last_broker_player_id: Option<u64>,
    last_slot_index: Option<u8>,
    last_size: Size2D<i32>,
    fallback_warned: bool,
}

/// `WebRender` `ExternalImage` handler resolving `glplayer_id -> gpu_token -> D3D11 shared texture`.
pub struct HelixMediaExternalImages {
    gl: Rc<dyn Gl>,
    presenter: WglD3d11VideoPresenter,
    registry: GpuFrameRegistry,
    players: HashMap<u64, PlayerGlSlot>,
    active_lock_id: Option<u64>,
    lock_tx: GenericSender<(u32, Size2D<i32>, usize)>,
    lock_rx: GenericReceiver<(u32, Size2D<i32>, usize)>,
}

impl HelixMediaExternalImages {
    /// Constructs a handler bound to the UI/`WebRender` thread's GL context and `GpuFrameRegistry`.
    ///
    /// # Errors
    /// Returns an error string if the internal `GLPlayer` lock channel cannot be initialized.
    pub fn new(
        gl: Rc<dyn Gl>,
        presenter: WglD3d11VideoPresenter,
        registry: GpuFrameRegistry,
    ) -> Result<Self, String> {
        let (lock_tx, lock_rx) = generic_channel::channel()
            .ok_or_else(|| String::from("GLPlayer lock channel unavailable"))?;
        Ok(Self {
            gl,
            presenter,
            registry,
            players: HashMap::new(),
            active_lock_id: None,
            lock_tx,
            lock_rx,
        })
    }

    fn ensure_gl_texture(&self) -> u32 {
        let Some(tex) = self.gl.gen_textures(1).into_iter().next() else {
            return 0;
        };
        if tex == 0 {
            return 0;
        }
        self.gl.bind_texture(gl::TEXTURE_2D, tex);
        self.gl
            .tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::LINEAR as i32);
        self.gl
            .tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::LINEAR as i32);
        self.gl
            .tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
        self.gl
            .tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
        self.gl.bind_texture(gl::TEXTURE_2D, 0);
        tex
    }

    fn query_renderer_token(&self, glplayer_id: u64) -> Option<(u32, Size2D<i32>)> {
        let wgc = WindowGLContext::get();
        let sender = wgc.glplayer_thread_sender.as_ref()?;
        // Drain any stale reply from a previously timed-out Lock so player tokens never cross.
        while self.lock_rx.try_recv().is_ok() {}
        sender
            .send(GLPlayerMsg::Lock(glplayer_id, self.lock_tx.clone()))
            .ok()?;
        let res = self.lock_rx.try_recv_timeout(GLPLAYER_LOCK_TIMEOUT).ok();
        // Always release the Renderer's FrameHolder quickly so new frames can advance.
        let _ = sender.send(GLPlayerMsg::Unlock(glplayer_id));
        res.map(|(tok, sz, _)| (tok, sz))
    }
}

impl WebRenderExternalImageApi for HelixMediaExternalImages {
    fn lock(&mut self, glplayer_id: u64) -> (ExternalImageSource<'_>, Size2D<i32>) {
        // Resolve the globally unique 32-bit gpu_token from Renderer (bounded timeout, never hangs).
        let fetched = self.query_renderer_token(glplayer_id);
        if !self.players.contains_key(&glplayer_id) {
            let tex = self.ensure_gl_texture();
            if tex == 0 {
                return (ExternalImageSource::NativeTexture(0), Size2D::new(0, 0));
            }
            self.players.insert(
                glplayer_id,
                PlayerGlSlot {
                    gl_texture_id: tex,
                    gpu_token: 0,
                    last_broker_player_id: None,
                    last_slot_index: None,
                    last_size: Size2D::new(0, 0),
                    fallback_warned: false,
                },
            );
        }
        let Some(entry) = self.players.get_mut(&glplayer_id) else {
            return (ExternalImageSource::NativeTexture(0), Size2D::new(0, 0));
        };
        if let Some((tok, sz)) = fetched {
            if tok != 0 {
                entry.gpu_token = tok;
            }
            if sz.width > 0 && sz.height > 0 {
                entry.last_size = sz;
            }
        }

        let gpu_token = entry.gpu_token;
        if gpu_token == 0 {
            return (ExternalImageSource::NativeTexture(0), Size2D::new(0, 0));
        }

        // Drain any skipped mailbox slots immediately so Producer never hits WAIT_TIMEOUT on key=0.
        for skipped in self.registry.drain_superseded_by_token(gpu_token) {
            self.presenter.release_superseded_slot(&skipped);
        }

        let Some(frame) = self.registry.acquire_latest_by_token(gpu_token) else {
            return (
                ExternalImageSource::NativeTexture(entry.gl_texture_id),
                entry.last_size,
            );
        };

        entry.last_broker_player_id = Some(frame.player_id);
        entry.last_slot_index = Some(frame.slot_index);

        match self
            .presenter
            .update_and_lock(&frame, entry.gl_texture_id, KEYED_MUTEX_TIMEOUT_MS)
        {
            Ok((w, h)) => {
                entry.last_size = Size2D::new(w as i32, h as i32);
                self.active_lock_id = Some(glplayer_id);
                (
                    ExternalImageSource::NativeTexture(entry.gl_texture_id),
                    entry.last_size,
                )
            }
            Err(err) => {
                self.registry
                    .release_after_present(frame.player_id, frame.slot_index, false);
                self.registry.record_cpu_fallback();
                if !entry.fallback_warned {
                    entry.fallback_warned = true;
                    eprintln!(
                        "HELIX_WR_EXTERNAL_IMAGE_FALLBACK glplayer={glplayer_id} token={gpu_token}: {err}"
                    );
                }
                (ExternalImageSource::NativeTexture(0), Size2D::new(0, 0))
            }
        }
    }

    fn unlock(&mut self, glplayer_id: u64) {
        self.presenter.unlock();
        if let Some(entry) = self.players.get_mut(&glplayer_id) {
            if let (Some(pid), Some(slot)) = (
                entry.last_broker_player_id.take(),
                entry.last_slot_index.take(),
            ) {
                self.registry.release_after_present(pid, slot, true);
            }
        }
        if self.active_lock_id == Some(glplayer_id) {
            self.active_lock_id = None;
        }
    }
}

impl Drop for HelixMediaExternalImages {
    fn drop(&mut self) {
        self.presenter.release();
        let tex_ids: Vec<u32> = self.players.values().map(|p| p.gl_texture_id).collect();
        if !tex_ids.is_empty() {
            self.gl.delete_textures(&tex_ids);
        }
    }
}

/// Registers the custom `HelixMediaExternalImages` factory into patched `servo-paint-0.9.0`.
///
/// Consumes `owned_d3d11_device_raw` (from `surfman::wgl::Device::native_device()`) **exactly once**
/// using an atomic swap so COM reference counts are never double-freed.
pub fn install_webrender_media_external_image_factory(
    gl: Rc<dyn Gl>,
    owned_d3d11_device_raw: usize,
    gl_dx_interop_device_raw: usize,
    registry: GpuFrameRegistry,
) {
    thread_local! {
        static UI_GL: std::cell::RefCell<Option<Rc<dyn Gl>>> = const { std::cell::RefCell::new(None) };
    }
    UI_GL.with(|slot| {
        *slot.borrow_mut() = Some(gl);
    });

    let d3d_slot = Arc::new(AtomicUsize::new(owned_d3d11_device_raw));
    let installed_once = Arc::new(AtomicBool::new(false));
    let owner_tid = std::thread::current().id();

    paint::set_custom_media_external_image_handler_factory(Some(Box::new(move |_id_mgr| {
        if std::thread::current().id() != owner_tid {
            eprintln!("HELIX_WR_MEDIA_FACTORY: refused cross-thread WGL handler creation");
            return None;
        }
        if installed_once.swap(true, Ordering::AcqRel) {
            return None;
        }
        let d3d_raw = d3d_slot.swap(0, Ordering::AcqRel);
        if d3d_raw == 0 || gl_dx_interop_device_raw == 0 {
            return None;
        }
        let gl_rc = UI_GL.with(|slot| slot.borrow().clone())?;
        let presenter =
            match WglD3d11VideoPresenter::from_surfman_native(d3d_raw, gl_dx_interop_device_raw) {
                Ok(p) => p,
                Err(err) => {
                    eprintln!("HELIX_WR_MEDIA_FACTORY_FAILED: {err}");
                    return None;
                }
            };
        match HelixMediaExternalImages::new(gl_rc, presenter, registry.clone()) {
            Ok(handler) => {
                println!("WEBRENDER_MEDIA_HANDLER=helix-gpu-wgl-d3d11");
                Some(Box::new(handler) as Box<dyn WebRenderExternalImageApi>)
            }
            Err(err) => {
                eprintln!("HELIX_WR_MEDIA_HANDLER_ERR: {err}");
                None
            }
        }
    })));
}
