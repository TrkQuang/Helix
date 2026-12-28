//! Single-window Helix Browser Chrome UI + Servo `WebView` presenter & headless runner.

use crate::types::{ServoShellConfig, ServoShellError, ShellRunReport};

/// Returns `true` when this binary was compiled with the real Servo `0.9.0` engine.
pub const fn is_servo_engine_compiled() -> bool {
    cfg!(feature = "servo-engine")
}

#[cfg(not(feature = "servo-engine"))]
fn not_compiled() -> ServoShellError {
    ServoShellError::EngineNotCompiled(String::from(
        "rebuild with MSVC toolchain and `--features servo-engine --target x86_64-pc-windows-msvc`",
    ))
}

/// Launches the interactive Helix browser window powered by Servo `0.9.0`.
///
/// # Errors
/// Returns [`ServoShellError`] if Servo was not compiled in or initialization fails.
#[cfg(not(feature = "servo-engine"))]
pub fn run_servo_browser_window(
    _config: ServoShellConfig,
) -> Result<ShellRunReport, ServoShellError> {
    Err(not_compiled())
}

/// Runs the Servo shell headlessly (multi-tab lifecycle, screenshots, metrics).
///
/// # Errors
/// Returns [`ServoShellError`] if Servo was not compiled in or initialization fails.
#[cfg(not(feature = "servo-engine"))]
pub fn run_servo_headless(_config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
    Err(not_compiled())
}

#[cfg(feature = "servo-engine")]
mod imp {
    mod ui {
        include!("window_ui.rs");
    }
    use std::num::NonZeroU32;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    use dpi::PhysicalSize;
    use gleam::gl::{self, Gl};
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    use servo::{
        DeviceIntPoint, DeviceIntRect, DeviceIntSize, OffscreenRenderingContext, RenderingContext,
        WindowRenderingContext,
    };
    use winit::application::ApplicationHandler;
    use winit::dpi::LogicalSize;
    use winit::event::{ElementState, Ime, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
    use winit::keyboard::{Key, ModifiersState, NamedKey, NativeKey};
    use winit::window::{CursorIcon, Icon, ResizeDirection, Window, WindowId};

    use crate::chrome::devtools::{
        DevToolsAction, DevToolsInputFocus, DevToolsNetworkEntry, DevToolsNetworkStatus,
        DevToolsState, DevToolsTab,
    };
    use crate::chrome::scrollbar::{
        ScrollbarAxis, ScrollbarMetrics, ScrollbarState, STRIP_RESERVE_CSS,
    };
    use crate::chrome::{
        helix_icon_rgba_64, rasterize_chrome_rgba, resolve_omnibox_with_search_base,
        write_png_rgba, ActiveOverlay, BrowserChromeState, ChromeAction, CursorHint, KeyCode,
        Modifiers, ResizeEdge, WindowCommand, DEFAULT_CHROME_HEIGHT, NEW_TAB_URL,
    };
    use crate::downloads::DownloadManager;
    use crate::ime::{
        ImeAction, ImeCompositionState, ImeFocusKind, ImeInputEvent, KeyTextDecision, VK_PACKET,
    };
    use crate::user_data::{
        resolve_profile_dir, resolve_startup_tabs, SessionSnapshot, UserProfileStore,
    };
    use crate::profiles::{
        validate_profile_id, GuestProfileSession, ProfileAccent, ProfileRegistry,
    };
    use crate::vault::{PasswordPromptState, PasswordVault, CSV_EXPORT_SECURITY_WARNING};
    use helix_sandbox::uia::{
        notify_win_a11y_event, HelixA11yNode, HelixA11yRole, HelixA11yTree, EVENT_OBJECT_FOCUS,
        EVENT_OBJECT_STATECHANGE,
    };

    fn load_window_icon() -> Option<Icon> {
        let (w, h, rgba) = helix_icon_rgba_64()?;
        Icon::from_rgba(rgba.clone(), *w, *h).ok()
    }
    use crate::engine::ServoShell;
    use crate::input::{
        route_key_down, route_pointer, BrowserShortcut, FocusTarget, KeyRoute, PointerRoute,
    };
    use crate::types::{
        RenderingMode, ServoShellConfig, ServoShellError, ServoTabEvent, ShellRunReport,
        TabLoadStatus,
    };

    const RESIZE_BORDER_PX: f64 = 6.0;

    /// A single GPU 2D RGBA8 texture cached by exact `(width, height)` to avoid
    /// per-frame reallocations when chrome strips, scrollbars, DevTools, or overlays update.
    struct CachedGpuTex {
        id: u32,
        size: (u32, u32),
    }

    impl CachedGpuTex {
        fn new(gl: &Rc<dyn Gl>) -> Self {
            let id = gl.gen_textures(1)[0];
            gl.bind_texture(gl::TEXTURE_2D, id);
            gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MIN_FILTER, gl::NEAREST as i32);
            gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_MAG_FILTER, gl::NEAREST as i32);
            gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_S, gl::CLAMP_TO_EDGE as i32);
            gl.tex_parameter_i(gl::TEXTURE_2D, gl::TEXTURE_WRAP_T, gl::CLAMP_TO_EDGE as i32);
            gl.bind_texture(gl::TEXTURE_2D, 0);
            Self { id, size: (0, 0) }
        }

        fn invalidate(&mut self) {
            self.size = (0, 0);
        }

        fn upload(&mut self, gl: &Rc<dyn Gl>, rgba: &[u8], tex_w: u32, tex_h: u32) -> bool {
            let needed = (tex_w as usize)
                .saturating_mul(tex_h as usize)
                .saturating_mul(4);
            if tex_w == 0 || tex_h == 0 || rgba.len() < needed {
                return false;
            }
            gl.bind_buffer(gl::PIXEL_UNPACK_BUFFER, 0);
            gl.bind_texture(gl::TEXTURE_2D, self.id);
            if self.size == (tex_w, tex_h) {
                gl.tex_sub_image_2d(
                    gl::TEXTURE_2D,
                    0,
                    0,
                    0,
                    tex_w as i32,
                    tex_h as i32,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    rgba,
                );
            } else {
                gl.tex_image_2d(
                    gl::TEXTURE_2D,
                    0,
                    gl::RGBA as i32,
                    tex_w as i32,
                    tex_h as i32,
                    0,
                    gl::RGBA,
                    gl::UNSIGNED_BYTE,
                    Some(&rgba[..needed]),
                );
                self.size = (tex_w, tex_h);
            }
            gl.bind_texture(gl::TEXTURE_2D, 0);
            true
        }
    }

    /// Minimal premultiplied-alpha textured-quad renderer for compositing scrollbars,
    /// rounded popups, context menus, tooltips, and chrome overlays cleanly over WebRender.
    struct AlphaQuadRenderer {
        program: u32,
        vao: u32,
        vbo: u32,
        u_rect: i32,
        u_uv: i32,
        u_tex: i32,
    }

    impl AlphaQuadRenderer {
        fn try_new(gl: &Rc<dyn Gl>, verbose: bool) -> Option<Self> {
            const VS: &[u8] = b"#version 150 core\n\
                in vec2 a_pos;\n\
                uniform vec4 u_rect;\n\
                uniform vec4 u_uv;\n\
                out vec2 v_uv;\n\
                void main() {\n\
                    vec2 ndc = mix(u_rect.xy, u_rect.zw, a_pos);\n\
                    gl_Position = vec4(ndc, 0.0, 1.0);\n\
                    v_uv = mix(u_uv.xy, u_uv.zw, a_pos);\n\
                }\n";
            const FS: &[u8] = b"#version 150 core\n\
                in vec2 v_uv;\n\
                uniform sampler2D u_tex;\n\
                out vec4 o_color;\n\
                void main() {\n\
                    o_color = texture(u_tex, v_uv);\n\
                }\n";

            let vs = gl.create_shader(gl::VERTEX_SHADER);
            gl.shader_source(vs, &[VS]);
            gl.compile_shader(vs);
            let fs = gl.create_shader(gl::FRAGMENT_SHADER);
            gl.shader_source(fs, &[FS]);
            gl.compile_shader(fs);
            let program = gl.create_program();
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.bind_attrib_location(program, 0, "a_pos");
            gl.link_program(program);
            let u_rect = gl.get_uniform_location(program, "u_rect");
            let u_uv = gl.get_uniform_location(program, "u_uv");
            let u_tex = gl.get_uniform_location(program, "u_tex");
            // Windows GL drivers emit "No errors." / "0 errors, 0 warnings" on success,
            // so never substring-match info logs. Per OpenGL spec, uniforms are < 0 iff
            // compile or link failed.
            if u_rect < 0 || u_uv < 0 || u_tex < 0 {
                if verbose {
                    eprintln!(
                        "ALPHA_QUAD_INIT_FAILED vs_log={} fs_log={} prog_log={}",
                        gl.get_shader_info_log(vs).trim(),
                        gl.get_shader_info_log(fs).trim(),
                        gl.get_program_info_log(program).trim()
                    );
                }
                gl.delete_shader(vs);
                gl.delete_shader(fs);
                gl.delete_program(program);
                return None;
            }
            gl.delete_shader(vs);
            gl.delete_shader(fs);

            let vao = gl.gen_vertex_arrays(1)[0];
            let vbo = gl.gen_buffers(1)[0];
            gl.bind_vertex_array(vao);
            gl.bind_buffer(gl::ARRAY_BUFFER, vbo);
            // Unit quad (two triangles): (0,0)-(1,1)
            let verts: [f32; 12] = [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 0.0, 1.0, 1.0];
            gl::buffer_data(gl.as_ref(), gl::ARRAY_BUFFER, &verts, gl::STATIC_DRAW);
            gl.enable_vertex_attrib_array(0);
            gl.vertex_attrib_pointer_f32(0, 2, false, 8, 0);
            gl.bind_vertex_array(0);
            gl.bind_buffer(gl::ARRAY_BUFFER, 0);

            Some(Self {
                program,
                vao,
                vbo,
                u_rect,
                u_uv,
                u_tex,
            })
        }

        /// Draws a premultiplied-alpha sub-rectangle from top-down texture `tex` onto FBO 0
        /// at top-down window pixel rect `(dx, dy, dw, dh)`, restoring GL state afterward.
        #[allow(clippy::too_many_arguments)]
        fn draw_subrect(
            &self,
            gl: &Rc<dyn Gl>,
            tex: u32,
            tex_w: u32,
            tex_h: u32,
            sx: u32,
            sy: u32,
            sw: u32,
            sh: u32,
            dx: u32,
            dy: u32,
            dw: u32,
            dh: u32,
            win_w: u32,
            win_h: u32,
        ) {
            if tex_w == 0
                || tex_h == 0
                || sw == 0
                || sh == 0
                || dw == 0
                || dh == 0
                || win_w == 0
                || win_h == 0
            {
                return;
            }
            let x0 = (dx as f32 / win_w as f32) * 2.0 - 1.0;
            let x1 = ((dx + dw) as f32 / win_w as f32) * 2.0 - 1.0;
            // Top-down window coords -> OpenGL NDC (y=+1 at top, y=-1 at bottom)
            let y_top = 1.0 - (dy as f32 / win_h as f32) * 2.0;
            let y_bot = 1.0 - ((dy + dh) as f32 / win_h as f32) * 2.0;
            let u0 = sx as f32 / tex_w as f32;
            let u1 = (sx + sw) as f32 / tex_w as f32;
            let v_top = sy as f32 / tex_h as f32;
            let v_bot = (sy + sh) as f32 / tex_h as f32;

            let prev_blend = gl.is_enabled(gl::BLEND) != 0;
            let prev_scissor = gl.is_enabled(gl::SCISSOR_TEST) != 0;
            let prev_depth = gl.is_enabled(gl::DEPTH_TEST) != 0;
            let prev_cull = gl.is_enabled(gl::CULL_FACE) != 0;

            gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
            gl.viewport(0, 0, win_w as i32, win_h as i32);
            gl.disable(gl::SCISSOR_TEST);
            gl.disable(gl::DEPTH_TEST);
            gl.disable(gl::CULL_FACE);
            gl.enable(gl::BLEND);
            gl.blend_func_separate(
                gl::ONE,
                gl::ONE_MINUS_SRC_ALPHA,
                gl::ONE,
                gl::ONE_MINUS_SRC_ALPHA,
            );
            gl.active_texture(gl::TEXTURE0);
            gl.use_program(self.program);
            gl.bind_vertex_array(self.vao);
            gl.bind_texture(gl::TEXTURE_2D, tex);
            gl.uniform_4f(self.u_rect, x0, y_bot, x1, y_top);
            gl.uniform_4f(self.u_uv, u0, v_bot, u1, v_top);
            gl.uniform_1i(self.u_tex, 0);
            gl.draw_arrays(gl::TRIANGLES, 0, 6);

            // Reset window_rc bindings cleanly (safe Rust, `#![forbid(unsafe_code)]`;
            // WebRender renders on its own `offscreen_rc`).
            gl.bind_texture(gl::TEXTURE_2D, 0);
            gl.bind_vertex_array(0);
            gl.bind_buffer(gl::ARRAY_BUFFER, 0);
            gl.use_program(0);
            if !prev_blend {
                gl.disable(gl::BLEND);
            }
            if prev_scissor {
                gl.enable(gl::SCISSOR_TEST);
            }
            if prev_depth {
                gl.enable(gl::DEPTH_TEST);
            }
            if prev_cull {
                gl.enable(gl::CULL_FACE);
            }
            gl.viewport(0, 0, win_w as i32, win_h as i32);
        }

        fn destroy(&mut self, gl: &Rc<dyn Gl>) {
            gl.delete_buffers(&[self.vbo]);
            gl.delete_vertex_arrays(&[self.vao]);
            gl.delete_program(self.program);
        }
    }

    /// Frame overlay descriptor uploaded to its own dedicated texture before the single `present()`.
    struct OverlayLayer<'a> {
        rgba: &'a [u8],
        tex_w: u32,
        tex_h: u32,
        dst_x: u32,
        dst_y: u32,
    }

    struct PresentFrameInput<'a> {
        strip_rgba: &'a [u8],
        win_w: u32,
        win_h: u32,
        chrome_h_px: u32,
        devtools_h_px: u32,
        devtools_rgba: Option<&'a [u8]>,
        vscroll: Option<OverlayLayer<'a>>,
        hscroll: Option<OverlayLayer<'a>>,
        overlay: Option<OverlayLayer<'a>>,
        is_new_tab: bool,
    }

    type DevToolsResultRx = (
        u64,
        &'static str,
        std::sync::mpsc::Receiver<Result<String, String>>,
    );

    /// Safe-Rust GPU presenter combining Servo's `OffscreenRenderingContext` `WebView` FBO
    /// with dedicated cached GL textures for Helix Chrome strip, DevTools drawer, overlay
    /// scrollbars, and alpha-blended popups — composited in a SINGLE `present()` per frame.
    struct GpuWindowPresenter {
        window_rc: Rc<WindowRenderingContext>,
        offscreen_rc: Rc<OffscreenRenderingContext>,
        #[cfg(windows)]
        d3d11_ctx: Option<helix_media::D3d11VideoContext>,
        gl: Rc<dyn Gl>,
        chrome_fbo: u32,
        strip_tex: CachedGpuTex,
        overlay_tex: CachedGpuTex,
        devtools_tex: CachedGpuTex,
        vscroll_tex: CachedGpuTex,
        hscroll_tex: CachedGpuTex,
        quad: Option<AlphaQuadRenderer>,
        #[cfg(windows)]
        adapter_luid: Option<i64>,
        interop_available: bool,
    }

    impl GpuWindowPresenter {
        fn try_new(
            window: &Window,
            win_w: u32,
            win_h: u32,
            content_w: u32,
            content_h: u32,
            verbose: bool,
        ) -> Result<Self, String> {
            let dh = window
                .display_handle()
                .map_err(|e| format!("display_handle: {e}"))?;
            let wh = window
                .window_handle()
                .map_err(|e| format!("window_handle: {e}"))?;
            let win_size = PhysicalSize::new(win_w.max(1), win_h.max(1));
            let window_rc = Rc::new(
                WindowRenderingContext::new(dh, wh, win_size)
                    .map_err(|e| format!("WindowRenderingContext::new: {e:?}"))?,
            );
            let _ = window_rc.make_current();
            let content_size = PhysicalSize::new(content_w.max(1), content_h.max(1));
            let offscreen_rc = Rc::new(window_rc.offscreen_context(content_size));
            let gl = window_rc.gleam_gl_api();

            #[cfg(windows)]
            let (d3d11_ctx, adapter_luid, interop_available) = {
                let (raw_dev, raw_interop) = {
                    let (dev, _ctx) = window_rc.surfman_details();
                    let nd = dev.native_device();
                    (nd.d3d11_device as usize, nd.gl_dx_interop_device as usize)
                };
                let d3d = helix_media::D3d11VideoContext::from_owned_raw_device_ptr(raw_dev).ok();
                let luid = d3d
                    .as_ref()
                    .map(helix_media::D3d11VideoContext::adapter_luid);
                let desc = d3d.as_ref().map_or("unknown", |d| d.adapter_description());
                let interop = helix_media::is_wgl_dx_interop_available() && raw_interop != 0;
                if verbose {
                    println!(
                        "RENDER_BACKEND=gpu-wgl-d3d11 adapter=\"{desc}\" luid={} interop={interop}",
                        luid.map_or_else(|| String::from("none"), |l| format!("0x{l:x}"))
                    );
                }
                if interop {
                    if crate::media_backend::get_global_broker().is_none() {
                        if let Ok(exe) = std::env::current_exe() {
                            crate::media_backend::set_global_broker(helix_media::MediaBroker::new(
                                exe,
                            ));
                        }
                    }
                    if let (Some(target_luid), Some(broker)) =
                        (luid, crate::media_backend::get_global_broker())
                    {
                        broker.configure_gpu_target(target_luid, true);
                        crate::media_backend::set_gpu_media_enabled(true);
                        let raw_dev_for_handler = {
                            let (dev, _ctx) = window_rc.surfman_details();
                            dev.native_device().d3d11_device as usize
                        };
                        servo::Servo::initialize_gl_accelerated_media(
                            servo::MediaNativeDisplay::Headless,
                            servo::MediaGlApi::OpenGL3,
                            servo::MediaGlContext::Egl(1),
                        );
                        crate::gpu_media::install_webrender_media_external_image_factory(
                            Rc::clone(&gl),
                            raw_dev_for_handler,
                            raw_interop,
                            broker.gpu_registry(),
                        );
                    }
                }
                (d3d, luid, interop)
            };
            #[cfg(not(windows))]
            let interop_available = false;

            let chrome_fbo = gl.gen_framebuffers(1)[0];
            let strip_tex = CachedGpuTex::new(&gl);
            let overlay_tex = CachedGpuTex::new(&gl);
            let devtools_tex = CachedGpuTex::new(&gl);
            let vscroll_tex = CachedGpuTex::new(&gl);
            let hscroll_tex = CachedGpuTex::new(&gl);
            let quad = AlphaQuadRenderer::try_new(&gl, verbose);

            Ok(Self {
                window_rc,
                offscreen_rc,
                #[cfg(windows)]
                d3d11_ctx,
                gl,
                chrome_fbo,
                strip_tex,
                overlay_tex,
                devtools_tex,
                vscroll_tex,
                hscroll_tex,
                quad,
                #[cfg(windows)]
                adapter_luid,
                interop_available,
            })
        }

        fn adapter_luid(&self) -> Option<i64> {
            #[cfg(windows)]
            {
                self.adapter_luid
            }
            #[cfg(not(windows))]
            {
                None
            }
        }

        fn adapter_description(&self) -> String {
            #[cfg(windows)]
            {
                self.d3d11_ctx.as_ref().map_or_else(
                    || String::from("GPU (D3D11/WGL)"),
                    |d| d.adapter_description().to_owned(),
                )
            }
            #[cfg(not(windows))]
            {
                String::from("GPU (OpenGL)")
            }
        }

        fn invalidate_chrome_textures(&mut self) {
            self.strip_tex.invalidate();
            self.overlay_tex.invalidate();
            self.devtools_tex.invalidate();
            self.vscroll_tex.invalidate();
            self.hscroll_tex.invalidate();
        }

        fn resize(&self, win_w: u32, win_h: u32) {
            if win_w > 0 && win_h > 0 {
                let _ = self.window_rc.make_current();
                self.window_rc.resize(PhysicalSize::new(win_w, win_h));
            }
        }

        fn blit_tex_opaque(
            &self,
            tex_id: u32,
            tex_size: (u32, u32),
            src_rect: (u32, u32, u32, u32),
            dst_pos: (u32, u32),
            win_h: u32,
        ) {
            let (tex_w, tex_h) = tex_size;
            let (sx, sy, sw, sh) = src_rect;
            let (dx, dy) = dst_pos;
            let sx1 = sx.saturating_add(sw).min(tex_w);
            let sy1 = sy.saturating_add(sh).min(tex_h);
            if sx >= sx1 || sy >= sy1 {
                return;
            }
            let actual_w = sx1 - sx;
            let actual_h = sy1 - sy;
            let dst_y_bottom = win_h.saturating_sub(dy.saturating_add(actual_h)) as i32;
            let dst_y_top = win_h.saturating_sub(dy) as i32;
            self.gl
                .bind_framebuffer(gl::READ_FRAMEBUFFER, self.chrome_fbo);
            self.gl.framebuffer_texture_2d(
                gl::READ_FRAMEBUFFER,
                gl::COLOR_ATTACHMENT0,
                gl::TEXTURE_2D,
                tex_id,
                0,
            );
            self.gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, 0);
            // Flip Y because tiny-skia is top-down while OpenGL FBO 0 is bottom-up.
            self.gl.blit_framebuffer(
                sx as i32,
                sy1 as i32,
                sx1 as i32,
                sy as i32,
                dx as i32,
                dst_y_bottom,
                dx.saturating_add(actual_w) as i32,
                dst_y_top,
                gl::COLOR_BUFFER_BIT,
                gl::NEAREST,
            );
            self.gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
        }

        fn draw_overlay_layer(
            tex: &mut CachedGpuTex,
            quad: Option<&AlphaQuadRenderer>,
            gl: &Rc<dyn Gl>,
            layer: &OverlayLayer<'_>,
            win_w: u32,
            win_h: u32,
            chrome_fbo: u32,
        ) {
            if !tex.upload(gl, layer.rgba, layer.tex_w, layer.tex_h) {
                return;
            }
            if let Some(q) = quad {
                q.draw_subrect(
                    gl,
                    tex.id,
                    layer.tex_w,
                    layer.tex_h,
                    0,
                    0,
                    layer.tex_w,
                    layer.tex_h,
                    layer.dst_x,
                    layer.dst_y,
                    layer.tex_w,
                    layer.tex_h,
                    win_w,
                    win_h,
                );
            } else {
                let dst_y_bottom =
                    win_h.saturating_sub(layer.dst_y.saturating_add(layer.tex_h)) as i32;
                let dst_y_top = win_h.saturating_sub(layer.dst_y) as i32;
                gl.bind_framebuffer(gl::READ_FRAMEBUFFER, chrome_fbo);
                gl.framebuffer_texture_2d(
                    gl::READ_FRAMEBUFFER,
                    gl::COLOR_ATTACHMENT0,
                    gl::TEXTURE_2D,
                    tex.id,
                    0,
                );
                gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, 0);
                gl.blit_framebuffer(
                    0,
                    layer.tex_h as i32,
                    layer.tex_w as i32,
                    0,
                    layer.dst_x as i32,
                    dst_y_bottom,
                    layer.dst_x.saturating_add(layer.tex_w) as i32,
                    dst_y_top,
                    gl::COLOR_BUFFER_BIT,
                    gl::NEAREST,
                );
                gl.bind_framebuffer(gl::FRAMEBUFFER, 0);
            }
        }

        fn present_frame(&mut self, shell: Option<&mut ServoShell>, input: PresentFrameInput<'_>) {
            let PresentFrameInput {
                strip_rgba,
                win_w,
                win_h,
                chrome_h_px,
                devtools_h_px,
                devtools_rgba,
                vscroll,
                hscroll,
                overlay,
                is_new_tab,
            } = input;
            if let Some(sh) = shell {
                if !is_new_tab {
                    let _ = sh.paint_active_only();
                }
            }
            let _ = self.window_rc.make_current();
            self.window_rc.prepare_for_rendering();
            self.gl.clear_color(0.08, 0.08, 0.11, 1.0);
            self.gl.clear(gl::COLOR_BUFFER_BIT);

            let content_h = win_h
                .saturating_sub(chrome_h_px)
                .saturating_sub(devtools_h_px);
            if !is_new_tab && content_h > 0 {
                if let Some(cb) = self.offscreen_rc.render_to_parent_callback() {
                    let glow_gl = self.window_rc.glow_gl_api();
                    // Position webview strictly ABOVE the docked DevTools drawer so content is never stretched.
                    cb(
                        &glow_gl,
                        euclid::default::Rect::new(
                            euclid::Point2D::new(0, devtools_h_px as i32),
                            euclid::Size2D::new(win_w as i32, content_h as i32),
                        ),
                    );
                }
            }

            if is_new_tab {
                if self.strip_tex.upload(&self.gl, strip_rgba, win_w, win_h) {
                    self.blit_tex_opaque(
                        self.strip_tex.id,
                        (win_w, win_h),
                        (0, 0, win_w, win_h),
                        (0, 0),
                        win_h,
                    );
                }
            } else {
                let strip_h = chrome_h_px.min(win_h);
                if strip_h > 0 && self.strip_tex.upload(&self.gl, strip_rgba, win_w, strip_h) {
                    self.blit_tex_opaque(
                        self.strip_tex.id,
                        (win_w, strip_h),
                        (0, 0, win_w, strip_h),
                        (0, 0),
                        win_h,
                    );
                }
            }

            if !is_new_tab {
                if let Some(dt_rgba) = devtools_rgba {
                    if devtools_h_px > 0
                        && self
                            .devtools_tex
                            .upload(&self.gl, dt_rgba, win_w, devtools_h_px)
                    {
                        let dy = win_h.saturating_sub(devtools_h_px);
                        self.blit_tex_opaque(
                            self.devtools_tex.id,
                            (win_w, devtools_h_px),
                            (0, 0, win_w, devtools_h_px),
                            (0, dy),
                            win_h,
                        );
                    }
                }
                if let Some(ref vs) = vscroll {
                    Self::draw_overlay_layer(
                        &mut self.vscroll_tex,
                        self.quad.as_ref(),
                        &self.gl,
                        vs,
                        win_w,
                        win_h,
                        self.chrome_fbo,
                    );
                }
                if let Some(ref hs) = hscroll {
                    Self::draw_overlay_layer(
                        &mut self.hscroll_tex,
                        self.quad.as_ref(),
                        &self.gl,
                        hs,
                        win_w,
                        win_h,
                        self.chrome_fbo,
                    );
                }
            }

            // Floating overlays (popovers, Shields panel, menus, tooltips) composite last with alpha blend.
            if let Some(ref ov) = overlay {
                Self::draw_overlay_layer(
                    &mut self.overlay_tex,
                    self.quad.as_ref(),
                    &self.gl,
                    ov,
                    win_w,
                    win_h,
                    self.chrome_fbo,
                );
            }

            // EXACTLY ONE swap per frame!
            self.window_rc.present();
        }

        fn read_screenshot(&self, w: u32, h: u32) -> Option<(u32, u32, Vec<u8>)> {
            let _ = self.window_rc.make_current();
            let rect = DeviceIntRect::from_origin_and_size(
                DeviceIntPoint::new(0, 0),
                DeviceIntSize::new(w as i32, h as i32),
            );
            let img = self.window_rc.read_to_image(rect)?;
            let (iw, ih) = img.dimensions();
            Some((iw, ih, img.into_raw()))
        }

        #[cfg(windows)]
        fn check_device_ok(&self) -> bool {
            self.d3d11_ctx
                .as_ref()
                .is_none_or(|d| d.check_device_removed().is_ok())
        }

        #[allow(dead_code)]
        const fn interop_available(&self) -> bool {
            self.interop_available
        }
    }

    impl Drop for GpuWindowPresenter {
        fn drop(&mut self) {
            let _ = self.window_rc.make_current();
            if let Some(ref mut quad) = self.quad {
                quad.destroy(&self.gl);
            }
            self.gl.delete_framebuffers(&[self.chrome_fbo]);
            self.gl.delete_textures(&[
                self.strip_tex.id,
                self.overlay_tex.id,
                self.devtools_tex.id,
                self.vscroll_tex.id,
                self.hscroll_tex.id,
            ]);
        }
    }

    #[derive(Debug)]
    enum ShellWakeEvent {
        EngineReady,
        AutoClose,
    }

    struct HelixServoWindowApp {
        config: ServoShellConfig,
        shell: Option<ServoShell>,
        gpu_presenter: Option<GpuWindowPresenter>,
        chrome: BrowserChromeState,
        profile: UserProfileStore,
        window: Option<Arc<Window>>,
        sb_ctx: Option<softbuffer::Context<Arc<Window>>>,
        sb_surface: Option<softbuffer::Surface<Arc<Window>, Arc<Window>>>,
        proxy: EventLoopProxy<ShellWakeEvent>,
        wake_cb: Arc<dyn Fn() + Send + Sync>,
        launch_start: Instant,
        init_ms: f64,
        last_title: String,
        last_cursor_hint: CursorHint,
        cursor_phys: (f64, f64),
        modifiers: ModifiersState,
        focus: FocusTarget,
        last_rgba: Option<(u32, u32, Vec<u8>)>,
        last_composite: Option<(u32, u32, Vec<u8>)>,
        console_lines: Vec<String>,
        denied_navigations: Vec<String>,
        screenshot_saved: Option<PathBuf>,
        init_error: Option<String>,
        timer_spawned: bool,
        last_gpu_frames_ready: u64,
        shields_dirty: bool,
        last_shields_update_status: String,
        system_light: bool,
        press_x: f32,
        hover_start: Instant,
        frame: Vec<u8>,
        find_rx: Option<std::sync::mpsc::Receiver<String>>,
        find_index: usize,
        timing_enabled: bool,
        pending_timing: Option<(&'static str, Instant)>,
        ime: ImeCompositionState,
        scrollbar: ScrollbarState,
        scrollbar_rx: Option<std::sync::mpsc::Receiver<String>>,
        scrollbar_dirty: bool,
        last_scrollbar_poll: Instant,
        devtools: DevToolsState,
        devtools_rx: Option<DevToolsResultRx>,
        downloads: DownloadManager,
        browser_fullscreen: bool,
        dom_fullscreen: bool,
        pre_fullscreen_maximized: bool,
        scrollbar_strip_buf: Vec<u8>,
        hscroll_strip_buf: Vec<u8>,
        devtools_full_buf: Vec<u8>,
        devtools_strip_buf: Vec<u8>,
        overlay_crop_buf: Vec<u8>,
        last_memory_saver_check: Instant,
        active_context_menu_key: Option<u64>,
        active_select_key: Option<u64>,
        active_dialog_key: Option<u64>,
        active_color_key: Option<u64>,
        file_picker_rx: Option<std::sync::mpsc::Receiver<(u64, Vec<std::path::PathBuf>)>>,
        profile_registry: Option<ProfileRegistry>,
        guest_session: Option<GuestProfileSession>,
        vault: PasswordVault,
        a11y_tree: HelixA11yTree,
        vault_revealed_id: Option<u64>,
        vault_export_warning_pending: bool,
        vault_search_query: String,
        single_instance: Option<helix_sandbox::single_instance::SingleInstanceServer>,
        crashed_tabs: std::collections::HashMap<u64, crate::crash_recovery::TabCrashState>,
        update_check_rx: Option<std::sync::mpsc::Receiver<crate::update_check::UpdateCheckResult>>,
        default_browser_registered: bool,
        update_status_text: String,
        gpu_adapter_name: String,
        wmf_hw_decode_label: String,
    }

    impl HelixServoWindowApp {
        fn window_hwnd(&self) -> isize {
            #[cfg(windows)]
            {
                if let Some(ref w) = self.window {
                    if let Ok(wh) = w.window_handle() {
                        if let raw_window_handle::RawWindowHandle::Win32(h) = wh.as_raw() {
                            return h.hwnd.get();
                        }
                    }
                }
            }
            0
        }

        fn sync_a11y_tree_and_notify(&mut self, event_id: u32, child_id: i32) {
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 1,
                role: HelixA11yRole::Window,
                name: self.chrome.window_title.clone(),
                value: String::new(),
                focused: false,
                expanded: None,
            });
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 2,
                role: HelixA11yRole::TabList,
                name: String::from("Tab Strip"),
                value: format!("{} tabs", self.chrome.tabs.len()),
                focused: self.chrome.focus_zone == crate::chrome::FocusZone::TabStrip,
                expanded: None,
            });
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 3,
                role: HelixA11yRole::Edit,
                name: String::from("Address Bar"),
                value: self.chrome.address_text.clone(),
                focused: self.chrome.address_focused
                    || self.chrome.focus_zone == crate::chrome::FocusZone::AddressBar,
                expanded: Some(self.chrome.overlay == ActiveOverlay::Suggestions),
            });
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 4,
                role: HelixA11yRole::ToolBar,
                name: String::from("Bookmarks Bar"),
                value: format!("{} bookmarks", self.chrome.bookmarks_count),
                focused: self.chrome.focus_zone == crate::chrome::FocusZone::BookmarksBar,
                expanded: Some(self.chrome.show_bookmarks_bar),
            });
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 5,
                role: HelixA11yRole::Panel,
                name: String::from("Sidebar"),
                value: self.chrome.sidebar.active_tab.title().to_owned(),
                focused: self.chrome.focus_zone == crate::chrome::FocusZone::Sidebar,
                expanded: Some(self.chrome.sidebar.open),
            });
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 6,
                role: HelixA11yRole::Document,
                name: self.chrome.active_title.clone(),
                value: self.chrome.active_url.clone(),
                focused: self.chrome.focus_zone == crate::chrome::FocusZone::WebContent,
                expanded: None,
            });
            self.a11y_tree.upsert_node(HelixA11yNode {
                id: 7,
                role: HelixA11yRole::Panel,
                name: String::from("Developer Tools"),
                value: String::new(),
                focused: self.chrome.focus_zone == crate::chrome::FocusZone::DevTools,
                expanded: Some(self.devtools.open),
            });
            let focus_node = match self.chrome.focus_zone {
                crate::chrome::FocusZone::TabStrip => 2,
                crate::chrome::FocusZone::AddressBar => 3,
                crate::chrome::FocusZone::BookmarksBar => 4,
                crate::chrome::FocusZone::Sidebar => 5,
                crate::chrome::FocusZone::WebContent => 6,
                crate::chrome::FocusZone::DevTools => 7,
            };
            let _ = self.a11y_tree.set_focus(focus_node);
            let hwnd = self.window_hwnd();
            if hwnd != 0 {
                notify_win_a11y_event(hwnd, event_id, child_id);
            }
        }

        fn sync_profiles_and_vault_views(&mut self) {
            use crate::chrome::settings_panel::{
                PasswordRowView, PasswordVaultPanelView, PendingPasswordPromptView, ProfileRowView,
                ProfilesPanelView,
            };

            let profiles_view = if let Some(ref guest) = self.guest_session {
                let entry = guest.profile_entry();
                ProfilesPanelView {
                    is_guest: true,
                    active_id: entry.id.clone(),
                    profiles: vec![ProfileRowView {
                        id: entry.id,
                        name: entry.name,
                        accent_name: entry.accent.display_name().to_owned(),
                        avatar: entry.avatar,
                        is_active: true,
                        is_guest: true,
                    }],
                }
            } else if let Some(ref reg) = self.profile_registry {
                let active_id = reg.active_id().to_owned();
                let profiles = reg
                    .list()
                    .iter()
                    .map(|p| ProfileRowView {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        accent_name: p.accent.display_name().to_owned(),
                        avatar: p.avatar.clone(),
                        is_active: p.id == active_id,
                        is_guest: p.is_guest,
                    })
                    .collect();
                ProfilesPanelView {
                    is_guest: false,
                    active_id,
                    profiles,
                }
            } else {
                ProfilesPanelView::default()
            };
            self.chrome.profiles_view = profiles_view;

            let q = self.vault_search_query.trim().to_ascii_lowercase();
            let all = self.vault.list_summaries();
            let total_entries = all.len();
            let entries = all
                .into_iter()
                .filter(|s| {
                    q.is_empty()
                        || s.origin.to_ascii_lowercase().contains(&q)
                        || s.username.to_ascii_lowercase().contains(&q)
                })
                .map(|s| {
                    let revealed_password = if self.vault_revealed_id == Some(s.id) {
                        self.vault.reveal_password(s.id, true).ok()
                    } else {
                        None
                    };
                    PasswordRowView {
                        id: s.id,
                        origin: s.origin,
                        username: s.username,
                        revealed_password,
                    }
                })
                .collect();
            let pending_prompt = match self.vault.prompt_state() {
                PasswordPromptState::Idle => None,
                PasswordPromptState::PendingSave {
                    origin, username, ..
                } => Some(PendingPasswordPromptView {
                    origin: origin.clone(),
                    username: username.clone(),
                    is_update: false,
                }),
                PasswordPromptState::PendingUpdate {
                    origin, username, ..
                } => Some(PendingPasswordPromptView {
                    origin: origin.clone(),
                    username: username.clone(),
                    is_update: true,
                }),
            };
            self.chrome.vault_view = PasswordVaultPanelView {
                enabled: self.profile.settings.password_manager_enabled,
                private_or_guest: self.vault.is_private_or_guest(),
                search_query: self.vault_search_query.clone(),
                entries,
                total_entries,
                never_origins: self.vault.never_origins().to_vec(),
                pending_prompt,
                export_warning_pending: self.vault_export_warning_pending,
                revealed_id: self.vault_revealed_id,
            };
        }

        fn rebuild_open_panel(&mut self) {
            if self.chrome.overlay == ActiveOverlay::MainMenu {
                let page = self.chrome.panel.page;
                self.sync_profiles_and_vault_views();
                let can_restore = self
                    .shell
                    .as_ref()
                    .is_some_and(|sh| sh.tabs.closed_tab_count() > 0);
                self.chrome.panel.build_with_views(
                    page,
                    &self.profile,
                    &self.chrome.tabs,
                    self.chrome.active_tab,
                    can_restore,
                    &self.chrome.profiles_view,
                    &self.chrome.vault_view,
                    &self.chrome.settings_input_target,
                    &self.chrome.settings_input_text,
                    self.chrome.settings_preedit.as_deref(),
                );
            }
        }

        fn scale(&self) -> f64 {
            self.window
                .as_ref()
                .map_or(self.config.scale_factor, |w| w.scale_factor())
        }

        fn chrome_height_phys(&self) -> u32 {
            if self.chrome.is_fullscreen {
                0
            } else {
                (f64::from(self.chrome.height) * self.scale()).round() as u32
            }
        }

        fn devtools_height_phys(&self, win_h: u32) -> u32 {
            if self.chrome.is_fullscreen {
                return 0;
            }
            let scale = self.scale() as f32;
            let chrome_css = self.chrome.height;
            let win_h_css = win_h as f32 / scale.max(0.5);
            (self.devtools.effective_height(win_h_css, chrome_css) * scale).round() as u32
        }

        fn content_phys_size(&self, win_w: u32, win_h: u32) -> (u32, u32) {
            let reserved = self
                .chrome_height_phys()
                .saturating_add(self.devtools_height_phys(win_h));
            (win_w.max(1), win_h.saturating_sub(reserved).max(1))
        }

        fn current_ime_focus(&self) -> ImeFocusKind {
            if self.chrome.settings_input_focused {
                ImeFocusKind::SettingsInput
            } else if self.chrome.address_focused {
                ImeFocusKind::AddressBar
            } else if self.chrome.find_bar_open {
                ImeFocusKind::FindBar
            } else if self.devtools.open && self.devtools.focused_input != DevToolsInputFocus::None
            {
                ImeFocusKind::DevToolsConsole
            } else if self.focus == FocusTarget::WebContent && !self.chrome.has_full_content_surface() {
                ImeFocusKind::WebContent
            } else {
                ImeFocusKind::None
            }
        }

        fn sync_ime_focus(&mut self) {
            let next = self.current_ime_focus();
            let actions = self.ime.on_focus_change(next);
            self.apply_ime_actions_no_loop(actions);
            if let Some(ref win) = self.window {
                win.set_ime_allowed(self.ime.should_allow_os_ime());
                let scale = self.scale();
                let (w, h) = self.dimensions();
                match next {
                    ImeFocusKind::WebContent => {
                        if let Some((rx, ry, rw, rh)) = self.ime.web_ime_rect() {
                            let top = f64::from(self.chrome_height_phys());
                            win.set_ime_cursor_area(
                                dpi::PhysicalPosition::new(f64::from(rx), f64::from(ry) + top),
                                dpi::PhysicalSize::new(
                                    f64::from(rw.max(1)),
                                    f64::from(rh.max(16)),
                                ),
                            );
                        }
                    }
                    ImeFocusKind::AddressBar => {
                        let lay = self.chrome.layout_for_viewport(w, h);
                        win.set_ime_cursor_area(
                            dpi::PhysicalPosition::new(
                                (f64::from(lay.address_bar.x + 36.0) * scale).round(),
                                (f64::from(lay.address_bar.y + lay.address_bar.h) * scale).round(),
                            ),
                            dpi::PhysicalSize::new((12.0 * scale).round(), (20.0 * scale).round()),
                        );
                    }
                    ImeFocusKind::FindBar => {
                        let y = self.chrome.height - crate::chrome::FIND_BAR_HEIGHT;
                        win.set_ime_cursor_area(
                            dpi::PhysicalPosition::new(
                                (46.0 * scale).round(),
                                (f64::from(y + crate::chrome::FIND_BAR_HEIGHT) * scale).round(),
                            ),
                            dpi::PhysicalSize::new((12.0 * scale).round(), (20.0 * scale).round()),
                        );
                    }
                    ImeFocusKind::DevToolsConsole => {
                        let dt_h = self.devtools.effective_height(h, self.chrome.height);
                        let dt_bottom = (f64::from(h) * scale).round();
                        let _ = dt_h;
                        win.set_ime_cursor_area(
                            dpi::PhysicalPosition::new(
                                (24.0 * scale).round(),
                                (dt_bottom - 28.0 * scale).max(0.0).round(),
                            ),
                            dpi::PhysicalSize::new((12.0 * scale).round(), (20.0 * scale).round()),
                        );
                    }
                    ImeFocusKind::SettingsInput => {
                        let pr = self.chrome.panel.rect(w, h);
                        win.set_ime_cursor_area(
                            dpi::PhysicalPosition::new(
                                (f64::from(pr.x + 20.0) * scale).round(),
                                (f64::from(pr.y + 84.0) * scale).round(),
                            ),
                            dpi::PhysicalSize::new((12.0 * scale).round(), (20.0 * scale).round()),
                        );
                    }
                    ImeFocusKind::None => {}
                }
            }
        }

        fn apply_ime_actions_no_loop(&mut self, actions: Vec<ImeAction>) {
            let mut need_redraw = false;
            for act in actions {
                match act {
                    ImeAction::ChromePreeditUpdate {
                        target,
                        text,
                        cursor,
                    } => {
                        match target {
                            ImeFocusKind::AddressBar => {
                                self.chrome.address_preedit = Some(text);
                                self.chrome.address_preedit_cursor = cursor;
                            }
                            ImeFocusKind::FindBar => {
                                self.chrome.find_preedit = Some(text);
                            }
                            ImeFocusKind::DevToolsConsole => {
                                let _ = self.devtools.set_preedit(Some(text), cursor);
                            }
                            ImeFocusKind::SettingsInput => {
                                self.chrome.settings_preedit = Some(text);
                                self.chrome.settings_preedit_cursor = cursor;
                                self.rebuild_open_panel();
                            }
                            _ => {}
                        }
                        need_redraw = true;
                    }
                    ImeAction::ChromePreeditClear { target } => {
                        match target {
                            ImeFocusKind::AddressBar => {
                                self.chrome.address_preedit = None;
                                self.chrome.address_preedit_cursor = None;
                            }
                            ImeFocusKind::FindBar => {
                                self.chrome.find_preedit = None;
                            }
                            ImeFocusKind::DevToolsConsole => {
                                let _ = self.devtools.set_preedit(None, None);
                            }
                            ImeFocusKind::SettingsInput => {
                                self.chrome.settings_preedit = None;
                                self.chrome.settings_preedit_cursor = None;
                                self.rebuild_open_panel();
                            }
                            _ => {}
                        }
                        need_redraw = true;
                    }
                    ImeAction::ChromeCommit { target, text } => {
                        match target {
                            ImeFocusKind::AddressBar => {
                                self.chrome.address_preedit = None;
                                self.chrome.address_preedit_cursor = None;
                                let _ = self.chrome.handle_address_key(
                                    &KeyCode::Other,
                                    Some(&text),
                                    Modifiers::default(),
                                );
                            }
                            ImeFocusKind::FindBar => {
                                self.chrome.find_preedit = None;
                                if let Some(crate::ChromeAction::FindQueryChanged(_)) =
                                    self.chrome.handle_find_key(
                                        &KeyCode::Other,
                                        Some(&text),
                                        Modifiers::default(),
                                    )
                                {
                                    self.find_index = 0;
                                    self.start_find();
                                }
                            }
                            ImeFocusKind::DevToolsConsole => {
                                let _ = self.devtools.commit_ime(&text);
                            }
                            ImeFocusKind::SettingsInput => {
                                self.chrome.settings_preedit = None;
                                self.chrome.settings_preedit_cursor = None;
                                if self.chrome.settings_input_text.chars().count()
                                    + text.chars().count()
                                    <= 128
                                {
                                    self.chrome.settings_input_text.push_str(&text);
                                    if matches!(
                                        self.chrome.settings_input_target,
                                        crate::chrome::settings_panel::SettingsInputTarget::VaultSearch
                                    ) {
                                        self.vault_search_query
                                            .clone_from(&self.chrome.settings_input_text);
                                    }
                                }
                                self.rebuild_open_panel();
                            }
                            _ => {}
                        }
                        need_redraw = true;
                    }
                    ImeAction::ServoComposition { state, data } => {
                        if let Some(ref shell) = self.shell {
                            shell.forward_ime_composition(state, data);
                        }
                    }
                    ImeAction::ServoCommit(text) => {
                        if let Some(ref shell) = self.shell {
                            shell.forward_ime_commit(text);
                        }
                    }
                    ImeAction::ServoDismiss => {
                        if let Some(ref shell) = self.shell {
                            shell.forward_ime_dismiss();
                        }
                    }
                    ImeAction::None => {}
                }
            }
            if need_redraw {
                self.redraw();
            }
        }

        fn apply_fullscreen_state(&mut self) {
            let next = self.browser_fullscreen || self.dom_fullscreen;
            if self.chrome.is_fullscreen == next {
                return;
            }
            if next {
                self.pre_fullscreen_maximized =
                    self.window.as_ref().is_some_and(|w| w.is_maximized());
                self.chrome.is_fullscreen = true;
                self.chrome.overlay = ActiveOverlay::None;
                self.chrome.address_focused = false;
                self.chrome.context_menu.close();
                self.chrome.close_shields_panel();
            } else {
                self.chrome.is_fullscreen = false;
            }
            self.chrome.recompute_height();
            if let Some(ref win) = self.window {
                win.set_fullscreen(if next {
                    Some(winit::window::Fullscreen::Borderless(None))
                } else {
                    None
                });
                if !next && self.pre_fullscreen_maximized {
                    win.set_maximized(true);
                }
            }
            self.sync_resize();
            self.redraw();
        }

        fn exit_dom_fullscreen_if_active(&mut self) {
            if self.dom_fullscreen {
                self.dom_fullscreen = false;
                if let Some(ref shell) = self.shell {
                    shell.exit_active_fullscreen();
                }
                self.apply_fullscreen_state();
            }
        }

        fn dispatch_devtools_action(
            &mut self,
            event_loop: &ActiveEventLoop,
            action: DevToolsAction,
        ) {
            match action {
                DevToolsAction::RedrawOnly => self.redraw(),
                DevToolsAction::Close => {
                    self.devtools.close();
                    self.focus = FocusTarget::WebContent;
                    if let Some(ref shell) = self.shell {
                        shell.set_content_focused(true);
                    }
                    self.sync_resize();
                    self.sync_ime_focus();
                    self.redraw();
                }
                DevToolsAction::ReloadPage => {
                    self.apply_chrome_action(event_loop, ChromeAction::Reload);
                }
                DevToolsAction::ClearConsole | DevToolsAction::ClearNetwork => self.redraw(),
                DevToolsAction::EvalJs { tab_id, expression } => {
                    if let Some(ref shell) = self.shell {
                        if let Some(rx) = shell.evaluate_js_async(expression) {
                            self.devtools_rx = Some((tab_id, "eval", rx));
                        }
                    }
                    self.redraw();
                }
                DevToolsAction::RefreshDom { tab_id } => {
                    if let Some(ref shell) = self.shell {
                        if let Some(rx) =
                            shell.evaluate_js_async(DevToolsState::build_snapshot_js())
                        {
                            self.devtools_rx = Some((tab_id, "snapshot", rx));
                        }
                    }
                    self.redraw();
                }
                DevToolsAction::InspectElement { tab_id, selector } => {
                    if let Some(ref shell) = self.shell {
                        if let Some(rx) =
                            shell.evaluate_js_async(DevToolsState::build_inspect_js(&selector))
                        {
                            self.devtools_rx = Some((tab_id, "inspect", rx));
                        }
                    }
                    self.redraw();
                }
                DevToolsAction::ApplyInlineStyle {
                    tab_id,
                    selector,
                    property,
                    value,
                } => {
                    if let Some(ref shell) = self.shell {
                        if let Some(rx) = shell.evaluate_js_async(
                            DevToolsState::build_set_style_js(&selector, &property, &value),
                        ) {
                            self.devtools_rx = Some((tab_id, "style", rx));
                        }
                    }
                    self.redraw();
                }
            }
        }

        fn edge_at_cursor(&self) -> Option<ResizeEdge> {
            let win = self.window.as_ref()?;
            if win.is_maximized() {
                return None;
            }
            let sz = win.inner_size();
            let (x, y) = self.cursor_phys;
            let w = f64::from(sz.width);
            let h = f64::from(sz.height);
            let b = RESIZE_BORDER_PX;
            let left = x < b;
            let right = x >= w - b;
            let top = y < b;
            let bottom = y >= h - b;
            match (left, right, top, bottom) {
                (true, _, true, _) => Some(ResizeEdge::NorthWest),
                (_, true, true, _) => Some(ResizeEdge::NorthEast),
                (true, _, _, true) => Some(ResizeEdge::SouthWest),
                (_, true, _, true) => Some(ResizeEdge::SouthEast),
                (true, _, _, _) => Some(ResizeEdge::West),
                (_, true, _, _) => Some(ResizeEdge::East),
                (_, _, true, _) => Some(ResizeEdge::North),
                (_, _, _, true) => Some(ResizeEdge::South),
                _ => None,
            }
        }

        fn apply_window_command(&mut self, event_loop: &ActiveEventLoop, cmd: WindowCommand) {
            let Some(ref win) = self.window else {
                return;
            };
            match cmd {
                WindowCommand::Minimize => {
                    self.last_rgba = None;
                    self.last_composite = None;
                    win.set_minimized(true);
                }
                WindowCommand::ToggleMaximize => {
                    let next = !win.is_maximized();
                    win.set_maximized(next);
                    self.chrome.is_maximized = next;
                }
                WindowCommand::Close => event_loop.exit(),
                WindowCommand::StartDrag => {
                    let _ = win.drag_window();
                }
                WindowCommand::StartResize(edge) => {
                    let dir = match edge {
                        ResizeEdge::North => ResizeDirection::North,
                        ResizeEdge::South => ResizeDirection::South,
                        ResizeEdge::West => ResizeDirection::West,
                        ResizeEdge::East => ResizeDirection::East,
                        ResizeEdge::NorthWest => ResizeDirection::NorthWest,
                        ResizeEdge::NorthEast => ResizeDirection::NorthEast,
                        ResizeEdge::SouthWest => ResizeDirection::SouthWest,
                        ResizeEdge::SouthEast => ResizeDirection::SouthEast,
                    };
                    let _ = win.drag_resize_window(dir);
                }
            }
        }

        fn sync_cursor_icon(&mut self) {
            let hint = match self.edge_at_cursor() {
                Some(ResizeEdge::North | ResizeEdge::South) => CursorHint::ResizeNS,
                Some(ResizeEdge::West | ResizeEdge::East) => CursorHint::ResizeEW,
                Some(ResizeEdge::NorthEast | ResizeEdge::SouthWest) => CursorHint::ResizeNESW,
                Some(ResizeEdge::NorthWest | ResizeEdge::SouthEast) => CursorHint::ResizeNWSE,
                None if self.focus == FocusTarget::WebContent => self
                    .shell
                    .as_ref()
                    .map_or(CursorHint::Default, ServoShell::cursor_hint),
                None => self.chrome.cursor_hint(),
            };
            if hint != self.last_cursor_hint {
                self.last_cursor_hint = hint;
                if let Some(ref win) = self.window {
                    let icon = match hint {
                        CursorHint::Default => CursorIcon::Default,
                        CursorHint::Pointer => CursorIcon::Pointer,
                        CursorHint::Text => CursorIcon::Text,
                        CursorHint::ResizeNS => CursorIcon::NsResize,
                        CursorHint::ResizeEW => CursorIcon::EwResize,
                        CursorHint::ResizeNESW => CursorIcon::NeswResize,
                        CursorHint::ResizeNWSE => CursorIcon::NwseResize,
                    };
                    win.set_cursor(icon);
                }
            }
        }

        fn sync_shields_panel_snapshot(&mut self) {
            let Some(ref shell) = self.shell else {
                return;
            };
            let shields = shell.shields();
            let cfg = shields.config();
            let stats = shields.stats_snapshot();
            let lists = shields.filter_lists();
            let update_status = shields.update_status();
            let site_host = url::Url::parse(&self.chrome.active_url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .and_then(|u| u.host_str().map(str::to_owned))
                .unwrap_or_default();
            let site_shields_enabled = !cfg.is_host_allowlisted(&site_host);
            let site_blocked_count = shell
                .tabs
                .active_tab_id()
                .map_or(0, |id| shell.tab_blocked_count(id));
            let mut blocked_by_type = stats.blocked_by_type;
            blocked_by_type.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

            let panel = &mut self.chrome.shields_panel;
            panel.global_adblock = cfg.adblock_enabled;
            panel.global_tracking = cfg.tracking_protection_enabled;
            panel.global_cosmetic = cfg.cosmetic_filtering_enabled;
            panel.site_host = site_host;
            panel.site_shields_enabled = site_shields_enabled;
            panel.site_blocked_count = site_blocked_count;
            panel.session_blocked_count = stats.blocked_requests;
            panel.active_rules = stats.active_rule_count;
            panel.blocked_by_type = blocked_by_type;
            panel.filter_lists = lists
                .into_iter()
                .map(|l| crate::chrome::ShieldsFilterListView {
                    name: l.name,
                    rule_count: l.rule_count,
                    enabled: l.enabled,
                    status: l.status,
                })
                .collect();
            self.last_shields_update_status.clone_from(&update_status);
            panel.update_status = update_status;
            self.shields_dirty = false;
        }

        fn dismiss_all_embedder_controls(&mut self) {
            self.chrome.context_menu.close();
            self.chrome.select_dropdown.close();
            self.chrome.simple_dialog.close();
            self.chrome.color_picker.close();
            if let Some(ref shell) = self.shell {
                if let Some(k) = self.active_context_menu_key.take() {
                    shell.dismiss_context_menu(k);
                }
                if let Some(k) = self.active_select_key.take() {
                    shell.dismiss_select(k);
                }
                if let Some(k) = self.active_dialog_key.take() {
                    shell.respond_simple_dialog(k, false, None);
                }
                if let Some(k) = self.active_color_key.take() {
                    shell.respond_color_picker(k, None);
                }
            } else {
                self.active_context_menu_key = None;
                self.active_select_key = None;
                self.active_dialog_key = None;
                self.active_color_key = None;
            }
        }

        fn handle_chrome_clipboard_shortcut(
            &mut self,
            event_loop: &ActiveEventLoop,
            key: &KeyCode,
            mods: Modifiers,
        ) -> bool {
            if !mods.ctrl || mods.alt || mods.logo {
                return false;
            }
            let KeyCode::Character(ch) = key else {
                return false;
            };
            let lower = ch.to_ascii_lowercase();
            // 1. DevTools Console / Style editor clipboard
            if self.devtools.open && self.devtools.focused_input != DevToolsInputFocus::None {
                let input = match self.devtools.focused_input {
                    DevToolsInputFocus::Console => &mut self.devtools.console_input,
                    DevToolsInputFocus::Style => &mut self.devtools.style_input,
                    DevToolsInputFocus::None => return false,
                };
                match lower.as_str() {
                    "c" => {
                        let _ = crate::engine::write_clipboard_text(input.copy_text());
                        return true;
                    }
                    "x" => {
                        let cut = input.cut_text();
                        let _ = crate::engine::write_clipboard_text(&cut);
                        self.redraw();
                        return true;
                    }
                    "v" => {
                        if let Some(txt) = crate::engine::read_clipboard_text() {
                            let clean: String = txt
                                .chars()
                                .filter(|c| *c != '\r' && *c != '\n' && !c.is_control())
                                .collect();
                            let _ = input.insert_text(&clean);
                            self.redraw();
                        }
                        return true;
                    }
                    _ => return false,
                }
            }
            // 2. Find-in-Page bar clipboard
            if self.chrome.find_bar_open && !self.chrome.address_focused {
                match lower.as_str() {
                    "c" => {
                        if !self.chrome.find_query.is_empty() {
                            let _ = crate::engine::write_clipboard_text(&self.chrome.find_query);
                        }
                        return true;
                    }
                    "x" => {
                        if !self.chrome.find_query.is_empty() {
                            let _ = crate::engine::write_clipboard_text(&self.chrome.find_query);
                            self.chrome.find_query.clear();
                            self.find_index = 0;
                            self.start_find();
                        }
                        return true;
                    }
                    "v" => {
                        if let Some(txt) = crate::engine::read_clipboard_text() {
                            let clean: String = txt
                                .chars()
                                .filter(|c| *c != '\r' && *c != '\n' && !c.is_control())
                                .collect();
                            if self.chrome.find_query.len() + clean.len() <= 256 {
                                self.chrome.find_query.push_str(&clean);
                                self.find_index = 0;
                                self.start_find();
                            }
                        }
                        return true;
                    }
                    _ => return false,
                }
            }
            // 3. Address Bar clipboard (handled when Address Bar is focused)
            if self.chrome.address_focused {
                match lower.as_str() {
                    "c" => {
                        if !self.chrome.address_text.is_empty() {
                            let _ = crate::engine::write_clipboard_text(&self.chrome.address_text);
                        }
                        return true;
                    }
                    "x" => {
                        if !self.chrome.address_text.is_empty() {
                            let _ = crate::engine::write_clipboard_text(&self.chrome.address_text);
                            self.chrome.address_text.clear();
                            self.chrome.address_selected_all = false;
                            self.redraw();
                        }
                        return true;
                    }
                    "v" => {
                        if let Some(txt) = crate::engine::read_clipboard_text() {
                            let clean: String = txt
                                .chars()
                                .filter(|c| *c != '\r' && *c != '\n' && !c.is_control())
                                .collect();
                            if self.chrome.address_selected_all {
                                self.chrome.address_text = clean;
                                self.chrome.address_selected_all = false;
                            } else {
                                self.chrome.address_text.push_str(&clean);
                            }
                            if mods.shift {
                                self.chrome.address_focused = false;
                                let target = self.chrome.address_text.clone();
                                self.apply_chrome_action(
                                    event_loop,
                                    ChromeAction::NavigateInput(target),
                                );
                            } else {
                                self.redraw();
                            }
                        }
                        return true;
                    }
                    _ => return false,
                }
            }
            false
        }

        fn dispatch_context_menu_cmd(
            &mut self,
            event_loop: &ActiveEventLoop,
            cmd: crate::chrome::context_menu::ContextMenuCmd,
        ) {
            use crate::chrome::context_menu::ContextMenuCmd;
            let web_key = self.active_context_menu_key.take();
            match cmd {
                ContextMenuCmd::Back => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::GoBack);
                    } else {
                        self.apply_chrome_action(event_loop, ChromeAction::Back);
                    }
                }
                ContextMenuCmd::Forward => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::GoForward);
                    } else {
                        self.apply_chrome_action(event_loop, ChromeAction::Forward);
                    }
                }
                ContextMenuCmd::Reload => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::Reload);
                    } else {
                        self.apply_chrome_action(event_loop, ChromeAction::Reload);
                    }
                }
                ContextMenuCmd::SavePage => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    let url = self.chrome.active_url.clone();
                    if url.starts_with("http://") || url.starts_with("https://") {
                        match self.downloads.start(&url) {
                            Ok(id) => {
                                self.chrome.status_message = Some(format!("Saving page (#{id})"));
                            }
                            Err(err) => {
                                self.chrome.status_message = Some(format!("Save failed: {err}"));
                            }
                        }
                        self.downloads.sync_to_store(&mut self.profile.downloads);
                    }
                }
                ContextMenuCmd::ViewSource => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    let cur = self.chrome.active_url.clone();
                    if cur.starts_with("http://") || cur.starts_with("https://") {
                        if let Some(ref mut shell) = self.shell {
                            let src_url = format!("view-source:{cur}");
                            let _ = shell.open_tab(&src_url, true);
                        }
                    }
                }
                ContextMenuCmd::InspectElement => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    if !self.devtools.open {
                        self.devtools.toggle();
                        self.devtools.active_tab = DevToolsTab::Elements;
                        if let Some(ref shell) = self.shell {
                            shell.set_devtools_network_capture(true);
                        }
                        self.sync_resize();
                    } else {
                        self.devtools.active_tab = DevToolsTab::Elements;
                    }
                    if let (Some(ref shell), Some(tab_id)) = (
                        &self.shell,
                        self.shell.as_ref().and_then(|s| s.tabs.active_tab_id()),
                    ) {
                        let js = DevToolsState::build_snapshot_js();
                        self.devtools_rx = shell
                            .evaluate_js_async(js)
                            .map(|rx| (tab_id.0, "snapshot", rx));
                    }
                }
                ContextMenuCmd::OpenLinkNewTab(url) | ContextMenuCmd::OpenImageNewTab(url) => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    if let Some(ref mut shell) = self.shell {
                        let _ = shell.open_tab(&url, false);
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::OpenLinkPrivate(url) => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    if !crate::chrome::context_menu::is_safe_context_menu_url(&url) {
                        self.chrome.status_message =
                            Some(String::from("Blocked unsafe URL scheme for private window"));
                    } else if let Ok(exe) = std::env::current_exe() {
                        let _ = std::process::Command::new(exe)
                            .arg("--private")
                            .arg("--")
                            .arg(&url)
                            .spawn();
                    }
                }
                ContextMenuCmd::CopyLink(url) | ContextMenuCmd::CopyImageAddress(url) => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    let _ = crate::engine::write_clipboard_text(&url);
                }
                ContextMenuCmd::SaveImageAs(url) => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    match self.downloads.start(&url) {
                        Ok(id) => {
                            self.chrome.status_message = Some(format!("Saving image (#{id})"));
                        }
                        Err(err) => {
                            self.chrome.status_message = Some(format!("Save image failed: {err}"));
                        }
                    }
                    self.downloads.sync_to_store(&mut self.profile.downloads);
                }
                ContextMenuCmd::Cut => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::Cut);
                    } else if self.chrome.address_focused && !self.chrome.address_text.is_empty() {
                        let _ = crate::engine::write_clipboard_text(&self.chrome.address_text);
                        self.chrome.address_text.clear();
                        self.chrome.address_selected_all = false;
                    }
                }
                ContextMenuCmd::Copy => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::Copy);
                    } else if self.chrome.address_focused && !self.chrome.address_text.is_empty() {
                        let _ = crate::engine::write_clipboard_text(&self.chrome.address_text);
                    }
                }
                ContextMenuCmd::Paste => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::Paste);
                    } else if let Some(txt) = crate::engine::read_clipboard_text() {
                        let clean: String =
                            txt.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                        if self.chrome.address_selected_all {
                            self.chrome.address_text = clean;
                            self.chrome.address_selected_all = false;
                        } else {
                            self.chrome.address_text.push_str(&clean);
                        }
                    }
                }
                ContextMenuCmd::PasteAndGo => {
                    if let Some(txt) = crate::engine::read_clipboard_text() {
                        let clean: String =
                            txt.chars().filter(|c| *c != '\r' && *c != '\n').collect();
                        if !clean.trim().is_empty() {
                            self.chrome.address_text = clean;
                            self.chrome.address_focused = false;
                            self.apply_chrome_action(
                                event_loop,
                                ChromeAction::NavigateInput(self.chrome.address_text.clone()),
                            );
                        }
                    }
                }
                ContextMenuCmd::SelectAll => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.respond_context_menu_action(k, servo::ContextMenuAction::SelectAll);
                    } else if self.chrome.address_focused {
                        self.chrome.address_selected_all = true;
                    }
                }
                ContextMenuCmd::SearchSelection(q) => {
                    if let (Some(k), Some(ref shell)) = (web_key, &self.shell) {
                        shell.dismiss_context_menu(k);
                    }
                    let base = self.profile.settings.search_engine.url_prefix();
                    let url = crate::chrome::resolve_omnibox_with_search_base(&q, base);
                    if let Some(ref mut shell) = self.shell {
                        let _ = shell.open_tab(&url, true);
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabReload(i) => {
                    if let (Some(ref mut shell), Some(tab_id)) = (
                        &mut self.shell,
                        self.chrome.tabs.get(i).map(|t| crate::ServoTabId(t.id)),
                    ) {
                        shell.reload(tab_id);
                    }
                }
                ContextMenuCmd::TabDuplicate(i) => {
                    if let (Some(ref mut shell), Some(url)) = (
                        &mut self.shell,
                        self.chrome.tabs.get(i).map(|t| t.url.clone()),
                    ) {
                        let _ = shell.open_tab(&url, true);
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabTogglePin(i) => {
                    if let (Some(ref mut shell), Some(tab_id)) = (
                        &mut self.shell,
                        self.chrome.tabs.get(i).map(|t| crate::ServoTabId(t.id)),
                    ) {
                        shell.tabs.toggle_pin(tab_id);
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabToggleMute(i) => {
                    if let (Some(ref mut shell), Some(tab_id)) = (
                        &mut self.shell,
                        self.chrome.tabs.get(i).map(|t| crate::ServoTabId(t.id)),
                    ) {
                        if shell.tabs.toggle_mute(tab_id).is_some() {
                            let msg = match shell.apply_tab_mute(tab_id) {
                                crate::engine::TabMuteOutcome::Applied {
                                    muted: true,
                                    isolated_pid,
                                    ..
                                } => {
                                    if isolated_pid {
                                        "Tab muted (HTML5 media muted via WASAPI; WebAudio blocked by upstream Servo 0.9.0)"
                                    } else {
                                        "Tab muted (sole-tab WASAPI mute; WebAudio blocked by upstream Servo 0.9.0)"
                                    }
                                }
                                crate::engine::TabMuteOutcome::Applied { muted: false, .. } => {
                                    "Tab unmuted"
                                }
                                crate::engine::TabMuteOutcome::SharedProcess { muted, .. } => {
                                    if muted {
                                        "Tab marked muted (shares content process with another tab; cannot isolate per-tab audio)"
                                    } else {
                                        "Tab unmarked muted (shared content process)"
                                    }
                                }
                                crate::engine::TabMuteOutcome::Deferred { muted, .. } => {
                                    if muted {
                                        "Tab muted (will apply when media session starts)"
                                    } else {
                                        "Tab unmuted"
                                    }
                                }
                            };
                            self.chrome.status_message = Some(String::from(msg));
                        }
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabToggleGroup(i) => {
                    if let (Some(ref mut shell), Some(tab_id)) = (
                        &mut self.shell,
                        self.chrome.tabs.get(i).map(|t| crate::ServoTabId(t.id)),
                    ) {
                        let currently_grouped =
                            shell.tabs.get(tab_id).is_some_and(|t| t.group_id.is_some());
                        if currently_grouped {
                            shell.tabs.assign_tab_group(tab_id, None);
                        } else {
                            let gid = shell.tabs.create_group("Group", None);
                            shell.tabs.assign_tab_group(tab_id, Some(gid));
                        }
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabClose(i) => {
                    self.apply_chrome_action(event_loop, ChromeAction::CloseTab(i));
                }
                ContextMenuCmd::TabCloseOthers(i) => {
                    if let (Some(ref mut shell), Some(keep_id)) = (
                        &mut self.shell,
                        self.chrome.tabs.get(i).map(|t| crate::ServoTabId(t.id)),
                    ) {
                        let to_close: Vec<_> = shell
                            .tabs
                            .tabs()
                            .iter()
                            .filter(|t| t.id != keep_id)
                            .map(|t| t.id)
                            .collect();
                        for cid in to_close {
                            let _ = shell.close_tab(cid);
                        }
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabCloseRight(i) => {
                    if let Some(ref mut shell) = self.shell {
                        let to_close: Vec<_> = shell
                            .tabs
                            .tabs()
                            .iter()
                            .enumerate()
                            .filter(|(idx, _)| *idx > i)
                            .map(|(_, t)| t.id)
                            .collect();
                        for cid in to_close {
                            let _ = shell.close_tab(cid);
                        }
                        shell.tabs.sync_chrome(&mut self.chrome);
                    }
                }
                ContextMenuCmd::TabReopenClosed => {
                    self.apply_shortcut(event_loop, BrowserShortcut::RestoreClosedTab);
                }
            }
            self.redraw();
        }

        fn process_shell_events(&mut self) -> bool {
            let mut needs_redraw = false;
            let mut want_shields_sync = false;
            let mut crash_occurred = false;
            let mut pending_fullscreen: Option<bool> = None;
            let mut pending_mute_sync: Vec<crate::ServoTabId> = Vec::new();
            let chrome_top_px = f64::from(self.chrome_height_phys());
            let scale_f32 = self.scale() as f32;
            {
                let Some(ref mut shell) = self.shell else {
                    return false;
                };
                let events = shell.poll();
                if events.is_empty()
                    && !self.shields_dirty
                    && !self.chrome.shields_panel.open
                    && self.chrome.window_title == self.last_title
                    && (self.chrome.has_full_content_surface() || !shell.has_dirty_frame())
                {
                    return false;
                }
                needs_redraw |= events.iter().any(|ev| {
                    matches!(
                        ev,
                        ServoTabEvent::TitleChanged { .. }
                            | ServoTabEvent::UrlChanged { .. }
                            | ServoTabEvent::LoadStatusChanged { .. }
                            | ServoTabEvent::NavigationDenied { .. }
                            | ServoTabEvent::Crashed { .. }
                            | ServoTabEvent::Closed { .. }
                    )
                });
                for ev in events {
                    match ev {
                        ServoTabEvent::ConsoleMessage {
                            tab_id,
                            level,
                            message,
                        } => {
                            if self.console_lines.len() < 200 {
                                self.console_lines
                                    .push(format!("[{tab_id} console.{level}] {message}"));
                            }
                            self.devtools.record_console(tab_id.0, &level, message);
                            if self.devtools.open {
                                needs_redraw = true;
                            }
                        }
                        ServoTabEvent::NetworkEvent {
                            tab_id,
                            method,
                            url,
                            resource_type,
                            blocked,
                            rule,
                            timestamp_ms,
                        } => {
                            self.devtools.record_network(
                                tab_id.0,
                                DevToolsNetworkEntry {
                                    method,
                                    url,
                                    resource_type,
                                    status: if blocked {
                                        DevToolsNetworkStatus::Blocked
                                    } else {
                                        DevToolsNetworkStatus::Allowed
                                    },
                                    matched_rule: rule,
                                    elapsed_ms: timestamp_ms,
                                },
                            );
                            if self.devtools.open {
                                needs_redraw = true;
                            }
                        }
                        ServoTabEvent::FullscreenChanged {
                            tab_id,
                            is_fullscreen,
                        } => {
                            if Some(tab_id) == shell.tabs.active_tab_id() {
                                pending_fullscreen = Some(is_fullscreen);
                                needs_redraw = true;
                            }
                        }
                        ServoTabEvent::ImeControlChanged { rect, .. } => {
                            self.ime.set_web_ime_rect(rect);
                            if let Some(ref win) = self.window {
                                if let Some((rx, ry, rw, rh)) = rect {
                                    win.set_ime_cursor_area(
                                        dpi::PhysicalPosition::new(
                                            f64::from(rx),
                                            f64::from(ry) + chrome_top_px,
                                        ),
                                        dpi::PhysicalSize::new(
                                            f64::from(rw.max(1)),
                                            f64::from(rh.max(16)),
                                        ),
                                    );
                                }
                            }
                        }
                        ServoTabEvent::DevToolsServerStarted { port } => {
                            self.devtools.set_remote_devtools(Some(port), true);
                            needs_redraw = true;
                        }
                        ServoTabEvent::NavigationDenied {
                            tab_id,
                            url,
                            reason,
                        } => {
                            self.denied_navigations
                                .push(format!("{tab_id} denied '{url}': {reason}"));
                        }
                        ServoTabEvent::Closed { tab_id } => {
                            self.devtools.remove_tab(tab_id.0);
                            shell.close_tab(tab_id);
                            if shell.tabs.is_empty() {
                                let _ = shell.open_tab(NEW_TAB_URL, true);
                            }
                            self.shields_dirty = true;
                        }
                        ServoTabEvent::UrlChanged { .. } => {
                            self.shields_dirty = true;
                            self.scrollbar_dirty = true;
                        }
                        ServoTabEvent::ShieldsBlocked { .. } => {
                            if !self.profile.private_mode {
                                self.profile.shields_stats.record_blocked(1);
                            }
                            self.shields_dirty = true;
                            needs_redraw = true;
                        }
                        ServoTabEvent::HoverUrlChanged { url, .. } => {
                            let next = url.filter(|s| !s.is_empty());
                            if self.chrome.hover_url != next {
                                self.chrome.hover_url = next;
                                needs_redraw = true;
                            }
                        }
                        ServoTabEvent::LoadStatusChanged { tab_id, status } => {
                            if matches!(
                                status,
                                TabLoadStatus::HeadParsed | TabLoadStatus::Complete
                            ) && shell.tabs.get(tab_id).is_some_and(|t| t.muted)
                            {
                                pending_mute_sync.push(tab_id);
                            }
                            if status == TabLoadStatus::Complete {
                                self.scrollbar_dirty = true;
                                if let Some(tab) = shell.tabs.get(tab_id) {
                                    let is_priv = self.profile.private_mode || tab.is_private;
                                    self.profile.history.record_visit(
                                        &tab.nav.url,
                                        &tab.nav.title,
                                        is_priv,
                                    );
                                    if !is_priv {
                                        let _ = self.profile.save_history();
                                    }
                                }
                            }
                        }
                        ServoTabEvent::Crashed { tab_id, reason } => {
                            self.crashed_tabs.insert(
                                tab_id.0,
                                crate::crash_recovery::TabCrashState::new(tab_id.0, &reason),
                            );
                            crash_occurred = true;
                            self.chrome.status_message =
                                Some(format!("Tab {tab_id} gặp sự cố — nhấn Tải lại tab"));
                        }
                        ServoTabEvent::DownloadUnsupported { url, .. } => {
                            match self.downloads.start(&url) {
                                Ok(id) => {
                                    self.chrome.status_message =
                                        Some(format!("Downloading (#{id})"));
                                }
                                Err(err) => {
                                    self.chrome.status_message =
                                        Some(format!("Download blocked: {err}"));
                                }
                            }
                            self.downloads.sync_to_store(&mut self.profile.downloads);
                        }
                        ServoTabEvent::ContextMenuRequested {
                            control_key,
                            pos_phys,
                            is_link,
                            link_url,
                            is_image,
                            image_url,
                            is_editable,
                            has_selection,
                            ..
                        } => {
                            let scale = scale_f32;
                            let x_css = (pos_phys.0 as f32) / scale;
                            let y_css = ((f64::from(pos_phys.1) + chrome_top_px) as f32) / scale;
                            if let Some(old_k) = self.active_context_menu_key.replace(control_key) {
                                shell.dismiss_context_menu(old_k);
                            }
                            let kind = crate::chrome::context_menu::ContextMenuKind::Web {
                                is_link,
                                link_url,
                                is_image,
                                image_url,
                                has_selection,
                                selection_preview: None,
                                is_editable,
                                can_go_back: self.chrome.can_go_back,
                                can_go_forward: self.chrome.can_go_forward,
                            };
                            let eng = self.profile.settings.search_engine.label();
                            self.chrome.context_menu.open_menu(kind, x_css, y_css, eng);
                            needs_redraw = true;
                        }
                        ServoTabEvent::SelectRequested {
                            control_key,
                            rect_phys,
                            rows,
                            ..
                        } => {
                            let scale = scale_f32;
                            let anchor = crate::chrome::UiRect::new(
                                rect_phys.0 as f32 / scale,
                                (f64::from(rect_phys.1) + chrome_top_px) as f32 / scale,
                                rect_phys.2 as f32 / scale,
                                rect_phys.3 as f32 / scale,
                            );
                            if let Some(old_k) = self.active_select_key.replace(control_key) {
                                shell.dismiss_select(old_k);
                            }
                            let mapped = rows
                                .into_iter()
                                .map(|(option_id, label, is_disabled, indented, selected)| {
                                    crate::chrome::context_menu::SelectRow {
                                        option_id,
                                        label,
                                        is_disabled,
                                        indented,
                                        selected,
                                    }
                                })
                                .collect();
                            self.chrome.select_dropdown.open_select(anchor, mapped);
                            needs_redraw = true;
                        }
                        ServoTabEvent::SimpleDialogRequested {
                            control_key,
                            kind,
                            origin,
                            message,
                            default_value,
                            ..
                        } => {
                            if let Some(old_k) = self.active_dialog_key.replace(control_key) {
                                shell.respond_simple_dialog(old_k, false, None);
                            }
                            let sk = match kind {
                                0 => crate::chrome::context_menu::SimpleDialogKind::Alert,
                                1 => crate::chrome::context_menu::SimpleDialogKind::Confirm,
                                _ => crate::chrome::context_menu::SimpleDialogKind::Prompt,
                            };
                            self.chrome
                                .simple_dialog
                                .show(sk, &origin, &message, &default_value);
                            needs_redraw = true;
                        }
                        ServoTabEvent::FilePickerRequested {
                            control_key,
                            multiple,
                            select_directory,
                            extensions,
                            ..
                        } => {
                            if let Some(fp) = shell.take_file_picker(control_key) {
                                let (tx, rx) = std::sync::mpsc::channel();
                                self.file_picker_rx = Some(rx);
                                let wake = Arc::clone(&self.wake_cb);
                                let _ = std::thread::Builder::new()
                                    .name(String::from("helix-file-picker"))
                                    .spawn(move || {
                                        let picked = if select_directory {
                                            None
                                        } else {
                                            let mut filters = Vec::new();
                                            if !extensions.is_empty() {
                                                let pat = extensions
                                                    .iter()
                                                    .map(|e| {
                                                        format!("*.{}", e.trim_start_matches('.'))
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join(";");
                                                filters.push((String::from("Accepted files"), pat));
                                            }
                                            filters.push((
                                                String::from("All files"),
                                                String::from("*.*"),
                                            ));
                                            helix_sandbox::open_file_picker_dialog(
                                                "Select file",
                                                &filters,
                                                multiple,
                                            )
                                        };
                                        if let Some(paths) = picked {
                                            if !paths.is_empty() {
                                                let mut fp = fp;
                                                fp.select(&paths);
                                                fp.submit();
                                                let _ = tx.send((control_key, paths));
                                                wake();
                                                return;
                                            }
                                        }
                                        fp.dismiss();
                                        let _ = tx.send((control_key, Vec::new()));
                                        wake();
                                    });
                            }
                        }
                        ServoTabEvent::ColorPickerRequested {
                            control_key,
                            rect_phys,
                            rgb,
                            ..
                        } => {
                            let scale = scale_f32;
                            let anchor = crate::chrome::UiRect::new(
                                rect_phys.0 as f32 / scale,
                                (f64::from(rect_phys.1) + chrome_top_px) as f32 / scale,
                                rect_phys.2 as f32 / scale,
                                rect_phys.3 as f32 / scale,
                            );
                            if let Some(old_k) = self.active_color_key.replace(control_key) {
                                shell.respond_color_picker(old_k, None);
                            }
                            self.chrome.color_picker.open_picker(anchor, rgb);
                            needs_redraw = true;
                        }
                        ServoTabEvent::TooltipChanged { text, .. } => {
                            let scale = scale_f32;
                            self.chrome.web_tooltip.text = text;
                            self.chrome.web_tooltip.anchor = (
                                self.cursor_phys.0 as f32 / scale,
                                self.cursor_phys.1 as f32 / scale,
                            );
                            needs_redraw = true;
                        }
                        ServoTabEvent::EmbedderControlHidden { control_key, .. } => {
                            if self.active_context_menu_key == Some(control_key) {
                                self.active_context_menu_key = None;
                                self.chrome.context_menu.close();
                                needs_redraw = true;
                            }
                            if self.active_select_key == Some(control_key) {
                                self.active_select_key = None;
                                self.chrome.select_dropdown.close();
                                needs_redraw = true;
                            }
                            if self.active_dialog_key == Some(control_key) {
                                self.active_dialog_key = None;
                                self.chrome.simple_dialog.close();
                                needs_redraw = true;
                            }
                            if self.active_color_key == Some(control_key) {
                                self.active_color_key = None;
                                self.chrome.color_picker.close();
                                needs_redraw = true;
                            }
                        }
                        _ => {}
                    }
                }
                shell.tabs.sync_chrome(&mut self.chrome);
                if !self.shields_dirty && self.chrome.shields_panel.open {
                    let st = shell.shields().update_status();
                    if st != self.last_shields_update_status {
                        self.shields_dirty = true;
                        needs_redraw = true;
                    }
                }
                if !pending_mute_sync.is_empty() {
                    pending_mute_sync.sort_by_key(|id| id.0);
                    pending_mute_sync.dedup();
                    for tid in pending_mute_sync {
                        let _ = shell.apply_tab_mute(tid);
                    }
                }
                if self.shields_dirty {
                    want_shields_sync = true;
                }
            }
            if let Some(is_fs) = pending_fullscreen {
                self.dom_fullscreen = is_fs;
                self.apply_fullscreen_state();
            }
            if want_shields_sync {
                self.sync_shields_panel_snapshot();
            }
            if crash_occurred {
                self.sync_internal_and_crash_view();
            }
            self.chrome.is_bookmarked = self
                .profile
                .bookmarks
                .is_bookmarked(&self.chrome.active_url);
            self.chrome.bookmarks_count = self.profile.bookmarks.len();
            self.chrome.zoom_pct = self.profile.settings.zoom_pct;
            if self.chrome.window_title != self.last_title {
                self.last_title.clone_from(&self.chrome.window_title);
                if let Some(ref w) = self.window {
                    w.set_title(&self.last_title);
                }
            }
            needs_redraw
        }

        #[allow(clippy::too_many_lines)]
        fn apply_chrome_action(&mut self, event_loop: &ActiveEventLoop, action: ChromeAction) {
            if self.shell.is_none() {
                return;
            }
            if matches!(
                action,
                ChromeAction::SelectTab(_) | ChromeAction::CloseTab(_)
            ) {
                self.dismiss_all_embedder_controls();
            }
            let apply_zoom = matches!(
                action,
                ChromeAction::SelectTab(_)
                    | ChromeAction::CloseTab(_)
                    | ChromeAction::NavigateUrl(_)
                    | ChromeAction::NavigateInput(_)
            );
            let mut close_find_resize = false;
            let mut sync_fullscreen_after = false;
            let mut pending_window_cmd = None;
            let mut pending_internal_nav: Option<String> = None;
            let mut pending_phase17_action: Option<ChromeAction> = None;
            {
                let Some(ref mut shell) = self.shell else {
                    return;
                };
                match action {
                    ChromeAction::Run(cmd) => {
                        self.command(event_loop, cmd);
                        return;
                    }
                    ChromeAction::NavigateInput(raw) => {
                        let target = resolve_omnibox_with_search_base(
                            &raw,
                            self.profile.settings.search_engine.url_prefix(),
                        );
                        self.chrome.address_focused = false;
                        self.focus = FocusTarget::WebContent;
                        self.shields_dirty = true;
                        if let Some(id) = shell.tabs.active_tab_id() {
                            self.crashed_tabs.remove(&id.0);
                        }
                        if matches!(
                            crate::diagnostics_page::InternalPageKind::from_url(&target),
                            Some(
                                crate::diagnostics_page::InternalPageKind::About
                                    | crate::diagnostics_page::InternalPageKind::Diagnostics
                            )
                        ) {
                            pending_internal_nav = Some(target);
                        } else if let Some(id) = shell.tabs.active_tab_id() {
                            let _ = shell.navigate(id, &target);
                            shell.set_content_focused(true);
                        }
                    }
                    ChromeAction::NavigateUrl(url) => {
                        self.chrome.address_focused = false;
                        self.focus = FocusTarget::WebContent;
                        self.shields_dirty = true;
                        if let Some(id) = shell.tabs.active_tab_id() {
                            self.crashed_tabs.remove(&id.0);
                        }
                        if matches!(
                            crate::diagnostics_page::InternalPageKind::from_url(&url),
                            Some(
                                crate::diagnostics_page::InternalPageKind::About
                                    | crate::diagnostics_page::InternalPageKind::Diagnostics
                            )
                        ) {
                            pending_internal_nav = Some(url);
                        } else if let Some(id) = shell.tabs.active_tab_id() {
                            let _ = shell.navigate(id, &url);
                            shell.set_content_focused(true);
                        }
                    }
                    ChromeAction::Back => {
                        if let Some(id) = shell.tabs.active_tab_id() {
                            shell.go_back(id);
                        }
                    }
                    ChromeAction::Forward => {
                        if let Some(id) = shell.tabs.active_tab_id() {
                            shell.go_forward(id);
                        }
                    }
                    ChromeAction::Reload => {
                        if let Some(id) = shell.tabs.active_tab_id() {
                            shell.reload(id);
                        }
                    }
                    ChromeAction::Stop => {
                        if let Some(id) = shell.tabs.active_tab_id() {
                            shell.stop(id);
                        }
                    }
                    ChromeAction::NewTab => {
                        let _ = shell.open_tab(NEW_TAB_URL, true);
                        self.focus = FocusTarget::BrowserChrome;
                        self.chrome.set_url(NEW_TAB_URL, true);
                        self.chrome.focus_address_bar();
                        self.shields_dirty = true;
                    }
                    ChromeAction::SelectTab(idx) => {
                        if self.dom_fullscreen {
                            self.dom_fullscreen = false;
                            shell.exit_active_fullscreen();
                            sync_fullscreen_after = true;
                        }
                        self.chrome.address_focused = false;
                        shell.select_index(idx, self.focus == FocusTarget::WebContent);
                        self.last_rgba = None;
                        if shell
                            .tabs
                            .active_tab()
                            .is_some_and(|t| t.nav.is_internal_page)
                        {
                            self.last_composite = None;
                        }
                        if let Some(id) = shell.tabs.active_tab_id() {
                            self.devtools.set_active_tab_id(id.0);
                        }
                        self.scrollbar_dirty = true;
                        self.shields_dirty = true;
                    }
                    ChromeAction::CloseTab(idx) => {
                        if let Some(id) = shell.tabs.tabs().get(idx).map(|t| t.id) {
                            if Some(id) == shell.tabs.active_tab_id() && self.dom_fullscreen {
                                self.dom_fullscreen = false;
                                sync_fullscreen_after = true;
                            }
                            self.devtools.remove_tab(id.0);
                            if shell.close_tab(id).is_none() {
                                let _ = shell.open_tab(NEW_TAB_URL, true);
                            }
                            self.last_rgba = None;
                            self.scrollbar_dirty = true;
                            self.shields_dirty = true;
                        }
                    }
                    ChromeAction::ToggleBookmark => {
                        let url = self.chrome.active_url.clone();
                        let title = self.chrome.active_title.clone();
                        if !url.is_empty() && !url.eq_ignore_ascii_case(NEW_TAB_URL) {
                            let now_saved = self.profile.bookmarks.toggle(&url, &title);
                            self.chrome.is_bookmarked = now_saved;
                            self.chrome.bookmarks_count = self.profile.bookmarks.len();
                            self.chrome.status_message = Some(if now_saved {
                                String::from("Bookmarked")
                            } else {
                                String::from("Bookmark removed")
                            });
                            let _ = self.profile.save_bookmarks();
                            self.appearance();
                        }
                    }
                    ChromeAction::ResetZoom => {
                        let url = self.chrome.active_url.clone();
                        if !url.is_empty() && !url.eq_ignore_ascii_case(NEW_TAB_URL) {
                            self.profile.site_zoom.reset(&url);
                            let _ = self.profile.save_site_zoom();
                        }
                        self.profile.settings.reset_zoom();
                        self.chrome.zoom_pct = self.profile.settings.zoom_pct;
                        shell.set_active_zoom(self.profile.settings.zoom_factor());
                        let _ = self.profile.save_settings();
                        self.chrome.status_message = Some(String::from("Zoom 100%"));
                    }
                    ChromeAction::ToggleShieldsPanel => {
                        if self.chrome.shields_panel.open {
                            self.focus = FocusTarget::BrowserChrome;
                            shell.set_content_focused(false);
                            self.shields_dirty = true;
                        } else {
                            self.focus = FocusTarget::WebContent;
                            shell.set_content_focused(true);
                        }
                    }
                    ChromeAction::ToggleSiteShields => {
                        let url = self.chrome.active_url.clone();
                        if !url.is_empty() && !url.eq_ignore_ascii_case(NEW_TAB_URL) {
                            let shields = shell.shields();
                            match shields.toggle_site_shields(&url) {
                                Ok(enabled) => {
                                    self.chrome.shields_panel.last_error = None;
                                    self.chrome.shields_panel.site_shields_enabled = enabled;
                                    self.chrome.status_message = Some(String::from(if enabled {
                                        "Shields enabled for site"
                                    } else {
                                        "Shields disabled for site"
                                    }));
                                    if let Some(id) = shell.tabs.active_tab_id() {
                                        shell.reload(id);
                                    }
                                }
                                Err(err) => {
                                    self.chrome.shields_panel.last_error = Some(err);
                                }
                            }
                            self.shields_dirty = true;
                        }
                    }
                    ChromeAction::ToggleGlobalAdblock => {
                        let shields = shell.shields();
                        let next = !shields.config().adblock_enabled;
                        match shields.set_adblock_enabled(next) {
                            Ok(()) => self.chrome.shields_panel.last_error = None,
                            Err(err) => self.chrome.shields_panel.last_error = Some(err),
                        }
                        self.shields_dirty = true;
                    }
                    ChromeAction::ToggleGlobalTracking => {
                        let shields = shell.shields();
                        let next = !shields.config().tracking_protection_enabled;
                        match shields.set_tracking_protection_enabled(next) {
                            Ok(()) => self.chrome.shields_panel.last_error = None,
                            Err(err) => self.chrome.shields_panel.last_error = Some(err),
                        }
                        self.shields_dirty = true;
                    }
                    ChromeAction::ToggleGlobalCosmetic => {
                        let shields = shell.shields();
                        let next = !shields.config().cosmetic_filtering_enabled;
                        match shields.set_cosmetic_filtering_enabled(next) {
                            Ok(()) => self.chrome.shields_panel.last_error = None,
                            Err(err) => self.chrome.shields_panel.last_error = Some(err),
                        }
                        self.shields_dirty = true;
                    }
                    ChromeAction::RefreshShieldsLists => {
                        let shields = shell.shields();
                        if shields.trigger_background_update() {
                            self.chrome.shields_panel.last_error = None;
                            self.chrome.status_message =
                                Some(String::from("Updating filter lists..."));
                        } else {
                            self.chrome.shields_panel.last_error = Some(shields.update_status());
                        }
                        self.shields_dirty = true;
                    }
                    ChromeAction::CloseFindBar => {
                        self.chrome.close_find_bar();
                        self.focus = FocusTarget::WebContent;
                        shell.set_content_focused(true);
                        close_find_resize = true;
                    }
                    ChromeAction::FindQueryChanged(_) => {
                        self.find_index = 0;
                        self.start_find();
                    }
                    ChromeAction::RestoreCrashedSession => {
                        pending_phase17_action = Some(ChromeAction::RestoreCrashedSession);
                    }
                    ChromeAction::DismissCrashBanner => {
                        self.chrome.crash_banner.dismiss();
                    }
                    ChromeAction::ReloadCrashedTab => {
                        if let Some(id) = shell.tabs.active_tab_id() {
                            self.crashed_tabs.remove(&id.0);
                            shell.reload(id);
                        }
                    }
                    ChromeAction::SetDefaultBrowser => {
                        pending_phase17_action = Some(ChromeAction::SetDefaultBrowser);
                    }
                    ChromeAction::ToggleCheckUpdatesOptIn => {
                        pending_phase17_action = Some(ChromeAction::ToggleCheckUpdatesOptIn);
                    }
                    ChromeAction::CheckUpdatesNow => {
                        pending_phase17_action = Some(ChromeAction::CheckUpdatesNow);
                    }
                    ChromeAction::ExportDiagnosticsBundle => {
                        pending_phase17_action = Some(ChromeAction::ExportDiagnosticsBundle);
                    }
                    ChromeAction::RedrawOnly => {}
                    ChromeAction::WindowCmd(cmd) => pending_window_cmd = Some(cmd),
                }
            }
            if let Some(url) = pending_internal_nav {
                self.open_internal_page_in_active_tab(&url);
            }
            if let Some(act) = pending_phase17_action {
                match act {
                    ChromeAction::RestoreCrashedSession => {
                        let urls = self.chrome.crash_banner.take_urls_to_restore();
                        if let Some(ref mut shell) = self.shell {
                            for (idx, u) in urls.iter().enumerate() {
                                let _ = shell.open_tab(u, idx + 1 == urls.len());
                            }
                            shell.tabs.sync_chrome(&mut self.chrome);
                        }
                    }
                    ChromeAction::SetDefaultBrowser => self.trigger_set_default_browser(),
                    ChromeAction::ToggleCheckUpdatesOptIn => self.trigger_toggle_check_updates(),
                    ChromeAction::CheckUpdatesNow => self.trigger_check_updates_now(),
                    ChromeAction::ExportDiagnosticsBundle => {
                        self.trigger_export_diagnostics_bundle();
                    }
                    _ => {}
                }
            }
            if apply_zoom {
                if let Some(sh) = &self.shell {
                    let pct = self
                        .profile
                        .site_zoom
                        .get(&self.chrome.active_url, self.profile.settings.zoom_pct);
                    self.chrome.zoom_pct = pct;
                    sh.set_active_zoom(f32::from(pct) / 100.0);
                }
            }
            if let Some(cmd) = pending_window_cmd {
                self.apply_window_command(event_loop, cmd);
            }
            if close_find_resize {
                self.find_rx = None;
                self.sync_resize();
            }
            if sync_fullscreen_after {
                self.apply_fullscreen_state();
            }
            if let Some(ref shell) = self.shell {
                shell.tabs.sync_chrome(&mut self.chrome);
            }
            self.sync_internal_and_crash_view();
            if self.shields_dirty {
                self.sync_shields_panel_snapshot();
            }
            self.chrome.is_bookmarked = self
                .profile
                .bookmarks
                .is_bookmarked(&self.chrome.active_url);
            self.chrome.bookmarks_count = self.profile.bookmarks.len();
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }

        #[allow(clippy::too_many_lines)]
        fn apply_shortcut(&mut self, event_loop: &ActiveEventLoop, sc: BrowserShortcut) {
            if !matches!(
                sc,
                BrowserShortcut::Escape | BrowserShortcut::ToggleShieldsPanel
            ) {
                if self.chrome.find_bar_open && !matches!(sc, BrowserShortcut::FindInPage) {
                    self.chrome.close_find_bar();
                    self.sync_resize();
                }
                self.reset_focus();
            }
            if matches!(
                sc,
                BrowserShortcut::NextTab
                    | BrowserShortcut::PrevTab
                    | BrowserShortcut::SelectTabNumber(_)
            ) {
                self.timing("switch");
            }
            match sc {
                BrowserShortcut::NewTab => {
                    self.apply_chrome_action(event_loop, ChromeAction::NewTab);
                }
                BrowserShortcut::CloseTab => {
                    if let Some(idx) = self.shell.as_ref().map(|s| s.tabs.active_index()) {
                        self.apply_chrome_action(event_loop, ChromeAction::CloseTab(idx));
                    }
                }
                BrowserShortcut::RestoreClosedTab => {
                    if let Some(ref mut shell) = self.shell {
                        if let Some(entry) = shell.tabs.pop_last_closed_tab() {
                            let _ = shell.open_tab(&entry.url, true);
                            self.last_rgba = None;
                            self.shields_dirty = true;
                            self.chrome.status_message =
                                Some(format!("Restored tab: {}", entry.url));
                        }
                    }
                }
                BrowserShortcut::ToggleBookmark => {
                    self.apply_chrome_action(event_loop, ChromeAction::ToggleBookmark);
                }
                BrowserShortcut::NextTab => {
                    self.exit_dom_fullscreen_if_active();
                    if let Some(ref mut shell) = self.shell {
                        shell.cycle_tab(true, self.focus == FocusTarget::WebContent);
                    }
                    self.last_rgba = None;
                    self.shields_dirty = true;
                }
                BrowserShortcut::PrevTab => {
                    self.exit_dom_fullscreen_if_active();
                    if let Some(ref mut shell) = self.shell {
                        shell.cycle_tab(false, self.focus == FocusTarget::WebContent);
                    }
                    self.last_rgba = None;
                    self.shields_dirty = true;
                }
                BrowserShortcut::SelectTabNumber(idx) => {
                    self.exit_dom_fullscreen_if_active();
                    if let Some(ref mut shell) = self.shell {
                        self.chrome.address_focused = false;
                        shell.select_index(idx, self.focus == FocusTarget::WebContent);
                    }
                    self.last_rgba = None;
                    self.shields_dirty = true;
                }
                BrowserShortcut::FocusAddressBar => {
                    self.focus = FocusTarget::BrowserChrome;
                    if let Some(ref shell) = self.shell {
                        shell.set_content_focused(false);
                    }
                    self.chrome.focus_address_bar();
                }
                BrowserShortcut::Back => self.apply_chrome_action(event_loop, ChromeAction::Back),
                BrowserShortcut::Forward => {
                    self.apply_chrome_action(event_loop, ChromeAction::Forward);
                }
                BrowserShortcut::Reload => {
                    self.apply_chrome_action(event_loop, ChromeAction::Reload);
                }
                BrowserShortcut::ToggleBookmarksBar => {
                    self.chrome.toggle_bookmarks_bar();
                    self.profile.settings.bookmarks_bar = self.chrome.show_bookmarks_bar;
                    let _ = self.profile.save_settings();
                    self.chrome.bookmarks_count = self.profile.bookmarks.len();
                    self.sync_resize();
                }
                BrowserShortcut::ZoomIn => {
                    let pct = self.profile.settings.zoom_in();
                    let url = self.chrome.active_url.clone();
                    if !url.is_empty() && !url.eq_ignore_ascii_case(NEW_TAB_URL) {
                        self.profile.site_zoom.set(&url, pct);
                        let _ = self.profile.save_site_zoom();
                    }
                    self.chrome.zoom_pct = pct;
                    if let Some(ref shell) = self.shell {
                        shell.set_active_zoom(self.profile.settings.zoom_factor());
                    }
                    let _ = self.profile.save_settings();
                    self.chrome.status_message = Some(format!("Zoom {pct}%"));
                }
                BrowserShortcut::ZoomOut => {
                    let pct = self.profile.settings.zoom_out();
                    let url = self.chrome.active_url.clone();
                    if !url.is_empty() && !url.eq_ignore_ascii_case(NEW_TAB_URL) {
                        self.profile.site_zoom.set(&url, pct);
                        let _ = self.profile.save_site_zoom();
                    }
                    self.chrome.zoom_pct = pct;
                    if let Some(ref shell) = self.shell {
                        shell.set_active_zoom(self.profile.settings.zoom_factor());
                    }
                    let _ = self.profile.save_settings();
                    self.chrome.status_message = Some(format!("Zoom {pct}%"));
                }
                BrowserShortcut::ResetZoom => {
                    self.apply_chrome_action(event_loop, ChromeAction::ResetZoom);
                }
                BrowserShortcut::FindInPage => {
                    self.focus = FocusTarget::BrowserChrome;
                    if let Some(ref shell) = self.shell {
                        shell.set_content_focused(false);
                    }
                    self.chrome.open_find_bar();
                    self.find_index = 0;
                    self.chrome.find_status.clear();
                    self.sync_resize();
                }
                BrowserShortcut::ToggleFullscreen => {
                    if self.browser_fullscreen {
                        self.browser_fullscreen = false;
                        if self.dom_fullscreen {
                            self.dom_fullscreen = false;
                            if let Some(ref shell) = self.shell {
                                shell.exit_active_fullscreen();
                            }
                        }
                    } else {
                        self.browser_fullscreen = true;
                    }
                    self.apply_fullscreen_state();
                }
                BrowserShortcut::ToggleDevTools => {
                    if let Some(ref shell) = self.shell {
                        if let Some(id) = shell.tabs.active_tab_id() {
                            self.devtools.set_active_tab_id(id.0);
                        }
                    }
                    let opened = self.devtools.toggle();
                    if let Some(ref shell) = self.shell {
                        shell.set_devtools_network_capture(opened);
                    }
                    if opened {
                        self.focus = FocusTarget::BrowserChrome;
                        self.devtools.focused_input = DevToolsInputFocus::Console;
                        if let Some(ref shell) = self.shell {
                            shell.set_content_focused(false);
                        }
                    } else {
                        self.focus = FocusTarget::WebContent;
                        self.devtools.focused_input = DevToolsInputFocus::None;
                        if let Some(ref shell) = self.shell {
                            shell.set_content_focused(true);
                        }
                    }
                    self.sync_resize();
                    self.sync_ime_focus();
                }
                BrowserShortcut::ToggleShieldsPanel => {
                    if self.chrome.find_bar_open {
                        self.chrome.close_find_bar();
                        self.sync_resize();
                    }
                    if !self.chrome.shields_panel.open {
                        self.reset_focus();
                    }
                    if self.chrome.toggle_shields_panel() {
                        self.focus = FocusTarget::BrowserChrome;
                        if let Some(ref shell) = self.shell {
                            shell.set_content_focused(false);
                        }
                        self.shields_dirty = true;
                    } else {
                        self.focus = FocusTarget::WebContent;
                        if let Some(ref shell) = self.shell {
                            shell.set_content_focused(true);
                        }
                    }
                }
                BrowserShortcut::Escape => {
                    if self.ime.is_composing() {
                        let acts = self.ime.on_escape_key();
                        self.apply_ime_actions_no_loop(acts);
                    } else if self.dom_fullscreen {
                        self.exit_dom_fullscreen_if_active();
                    } else if self.browser_fullscreen {
                        self.browser_fullscreen = false;
                        self.apply_fullscreen_state();
                    } else if self.chrome.address_focused
                        || self.chrome.overlay == ActiveOverlay::Suggestions
                    {
                        self.reset_focus();
                    } else if self.chrome.shields_panel.open {
                        self.chrome.close_shields_panel();
                        self.focus = FocusTarget::WebContent;
                        if let Some(ref shell) = self.shell {
                            shell.set_content_focused(true);
                        }
                    } else if self.chrome.find_bar_open {
                        self.chrome.close_find_bar();
                        self.focus = FocusTarget::WebContent;
                        if let Some(ref shell) = self.shell {
                            shell.set_content_focused(true);
                        }
                        self.sync_resize();
                    } else if self.chrome.overlay != ActiveOverlay::None {
                        self.chrome.overlay = ActiveOverlay::None;
                    } else {
                        self.apply_chrome_action(event_loop, ChromeAction::Stop);
                    }
                }
            }
            if let Some(ref shell) = self.shell {
                shell.tabs.sync_chrome(&mut self.chrome);
                if matches!(
                    sc,
                    BrowserShortcut::NextTab
                        | BrowserShortcut::PrevTab
                        | BrowserShortcut::SelectTabNumber(_)
                        | BrowserShortcut::RestoreClosedTab
                ) {
                    shell.set_active_zoom(self.profile.settings.zoom_factor());
                    if let Some(id) = shell.tabs.active_tab_id() {
                        self.devtools.set_active_tab_id(id.0);
                    }
                    self.scrollbar_dirty = true;
                }
            }
            if matches!(
                sc,
                BrowserShortcut::NextTab
                    | BrowserShortcut::PrevTab
                    | BrowserShortcut::SelectTabNumber(_)
                    | BrowserShortcut::RestoreClosedTab
            ) {
                self.dismiss_all_embedder_controls();
                let next = self.current_ime_focus();
                let acts = self.ime.on_tab_switch(next);
                self.apply_ime_actions_no_loop(acts);
            }
            if self.shields_dirty {
                self.sync_shields_panel_snapshot();
            }
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }

        fn sync_resize(&mut self) {
            if let Some(ref w) = self.window {
                let sz = w.inner_size();
                if sz.width > 0 && sz.height > 0 {
                    let (cw, ch) = self.content_phys_size(sz.width, sz.height);
                    if let Some(ref gpu) = self.gpu_presenter {
                        gpu.resize(sz.width, sz.height);
                    }
                    if let Some(ref mut shell) = self.shell {
                        shell.resize_content(cw, ch);
                    }
                    if let Some(ref mut surf) = self.sb_surface {
                        if let (Some(nw), Some(nh)) =
                            (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height))
                        {
                            let _ = surf.resize(nw, nh);
                        }
                    }
                }
            }
        }

        fn composite_and_present(&mut self) {
            let Some(ref win) = self.window else {
                return;
            };
            let sz = win.inner_size();
            let (Some(nw), Some(nh)) = (NonZeroU32::new(sz.width), NonZeroU32::new(sz.height))
            else {
                return;
            };
            let scale = win.scale_factor() as f32;
            let chrome_h_px = self.chrome_height_phys();
            let popup = self
                .chrome
                .popup(sz.width as f32 / scale, sz.height as f32 / scale);
            let full_surface = self.chrome.has_full_content_surface();
            let strip_only = self.gpu_presenter.is_some() && !full_surface && popup.is_none();
            self.chrome
                .render_into(&mut self.frame, sz.width, sz.height, scale, strip_only);
            let overlay_rect = if let Some(r) = popup {
                let ox = (r.x * scale).round().max(0.0) as u32;
                let oy = (r.y * scale).round().max(0.0) as u32;
                let ow = (((r.x + r.w) * scale).round() as u32).saturating_sub(ox);
                let oh = (((r.y + r.h) * scale).round() as u32).saturating_sub(oy);
                let ox = ox.min(sz.width);
                let oy = oy.min(sz.height);
                Some((ox, oy, ow.min(sz.width - ox), oh.min(sz.height - oy)))
            } else {
                None
            };

            let devtools_h_px = self.devtools_height_phys(sz.height);
            if let Some(ref mut gpu) = self.gpu_presenter {
                #[cfg(windows)]
                if !gpu.check_device_ok()
                    && (self.config.verbose || std::env::var_os("HELIX_LOG").is_some())
                {
                    eprintln!("RENDER_GPU_DEVICE_REMOVED: detected device loss during present");
                }
                let content_h_px = sz
                    .height
                    .saturating_sub(chrome_h_px)
                    .saturating_sub(devtools_h_px);
                let dt_rgba = if !full_surface && devtools_h_px > 0 {
                    let full_len = (sz.width as usize)
                        .saturating_mul(sz.height as usize)
                        .saturating_mul(4);
                    self.devtools_full_buf.clear();
                    self.devtools_full_buf.resize(full_len, 0);
                    self.devtools.paint(
                        &mut self.devtools_full_buf,
                        sz.width,
                        sz.height,
                        scale,
                        self.chrome.light,
                        if self.chrome.is_fullscreen {
                            0.0
                        } else {
                            self.chrome.height
                        },
                    );
                    let dy = sz.height.saturating_sub(devtools_h_px);
                    let start = (dy as usize)
                        .saturating_mul(sz.width as usize)
                        .saturating_mul(4);
                    let len = (devtools_h_px as usize)
                        .saturating_mul(sz.width as usize)
                        .saturating_mul(4);
                    if start + len <= self.devtools_full_buf.len() {
                        self.devtools_strip_buf.clear();
                        self.devtools_strip_buf
                            .extend_from_slice(&self.devtools_full_buf[start..start + len]);
                        Some(self.devtools_strip_buf.as_slice())
                    } else {
                        None
                    }
                } else {
                    None
                };

                let vscroll_layer = if !full_surface
                    && content_h_px > 0
                    && self.scrollbar.is_visible(ScrollbarAxis::Vertical)
                {
                    let sw = ((STRIP_RESERVE_CSS * scale).ceil().max(1.0) as u32).min(sz.width);
                    let buf_len = (sw as usize)
                        .saturating_mul(content_h_px as usize)
                        .saturating_mul(4);
                    self.scrollbar_strip_buf.clear();
                    self.scrollbar_strip_buf.resize(buf_len, 0);
                    if self.scrollbar.paint_vertical_strip(
                        &mut self.scrollbar_strip_buf,
                        sw,
                        content_h_px,
                        scale,
                        self.chrome.light,
                    ) {
                        Some(OverlayLayer {
                            rgba: &self.scrollbar_strip_buf,
                            tex_w: sw,
                            tex_h: content_h_px,
                            dst_x: sz.width.saturating_sub(sw),
                            dst_y: chrome_h_px,
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };

                let hscroll_layer = if !full_surface
                    && content_h_px > 0
                    && self.scrollbar.is_visible(ScrollbarAxis::Horizontal)
                {
                    let sh = ((STRIP_RESERVE_CSS * scale).ceil().max(1.0) as u32).min(content_h_px);
                    let buf_len = (sz.width as usize)
                        .saturating_mul(sh as usize)
                        .saturating_mul(4);
                    self.hscroll_strip_buf.clear();
                    self.hscroll_strip_buf.resize(buf_len, 0);
                    if self.scrollbar.paint_horizontal_strip(
                        &mut self.hscroll_strip_buf,
                        sz.width,
                        sh,
                        scale,
                        self.chrome.light,
                    ) {
                        Some(OverlayLayer {
                            rgba: &self.hscroll_strip_buf,
                            tex_w: sz.width,
                            tex_h: sh,
                            dst_x: 0,
                            dst_y: chrome_h_px.saturating_add(content_h_px.saturating_sub(sh)),
                        })
                    } else {
                        None
                    }
                } else {
                    None
                };

                let overlay_layer = if full_surface {
                    None
                } else {
                    overlay_rect.and_then(|(ox, oy, ow, oh)| {
                        if ow == 0 || oh == 0 {
                            return None;
                        }
                        let row_bytes = (ow as usize).saturating_mul(4);
                        let stride = (sz.width as usize).saturating_mul(4);
                        let col_off = (ox as usize).saturating_mul(4);
                        self.overlay_crop_buf.clear();
                        self.overlay_crop_buf
                            .reserve(row_bytes.saturating_mul(oh as usize));
                        for row in oy..oy.saturating_add(oh).min(sz.height) {
                            let start = (row as usize).saturating_mul(stride) + col_off;
                            let end = start + row_bytes;
                            if end <= self.frame.len() {
                                self.overlay_crop_buf
                                    .extend_from_slice(&self.frame[start..end]);
                            }
                        }
                        if self.overlay_crop_buf.len() == row_bytes.saturating_mul(oh as usize) {
                            Some(OverlayLayer {
                                rgba: self.overlay_crop_buf.as_slice(),
                                tex_w: ow,
                                tex_h: oh,
                                dst_x: ox,
                                dst_y: oy,
                            })
                        } else {
                            None
                        }
                    })
                };

                let strip_slice = if full_surface {
                    &self.frame[..]
                } else {
                    let strip_bytes = (sz.width as usize)
                        .saturating_mul(chrome_h_px.min(sz.height) as usize)
                        .saturating_mul(4);
                    &self.frame[..strip_bytes.min(self.frame.len())]
                };

                gpu.present_frame(
                    self.shell.as_mut(),
                    PresentFrameInput {
                        strip_rgba: strip_slice,
                        win_w: sz.width,
                        win_h: sz.height,
                        chrome_h_px,
                        devtools_h_px,
                        devtools_rgba: dt_rgba,
                        vscroll: vscroll_layer,
                        hscroll: hscroll_layer,
                        overlay: overlay_layer,
                        is_new_tab: full_surface,
                    },
                );
                if let Some(ref mut shell) = self.shell {
                    shell.record_gpu_frame_presented();
                }
                return;
            }

            // Explicit CPU fallback path (softbuffer + SoftwareRenderingContext).
            if !full_surface {
                if let Some(ref mut shell) = self.shell {
                    if let Some(rgba) = shell.paint_active_to_rgba() {
                        self.last_rgba = Some(rgba);
                    }
                }
            }

            let frame_rgba = &self.frame;
            let mut cpu_frame = frame_rgba.clone();
            if !full_surface {
                if let Some((src_w, src_h, ref src_rgba)) = self.last_rgba {
                    let dst_w = src_w.min(sz.width);
                    let dst_h = src_h.min(sz.height.saturating_sub(chrome_h_px));
                    let dst_stride = (sz.width as usize) * 4;
                    let src_stride = (src_w as usize) * 4;
                    let copy_len = (dst_w as usize) * 4;
                    for row in 0..dst_h as usize {
                        let dst_start = (chrome_h_px as usize + row) * dst_stride;
                        let src_start = row * src_stride;
                        if dst_start + copy_len <= cpu_frame.len()
                            && src_start + copy_len <= src_rgba.len()
                        {
                            cpu_frame[dst_start..dst_start + copy_len]
                                .copy_from_slice(&src_rgba[src_start..src_start + copy_len]);
                        }
                    }
                }
                if let Some((ox, oy, ow, oh)) = overlay_rect {
                    let stride = (sz.width as usize) * 4;
                    let row_bytes = (ow as usize) * 4;
                    let col_off = (ox as usize) * 4;
                    for row in oy..oy.saturating_add(oh).min(sz.height) {
                        let start = (row as usize) * stride + col_off;
                        let end = start + row_bytes;
                        if end <= cpu_frame.len() && end <= frame_rgba.len() {
                            cpu_frame[start..end].copy_from_slice(&frame_rgba[start..end]);
                        }
                    }
                }
                let devtools_h_px = self.devtools_height_phys(sz.height);
                let content_h_px = sz
                    .height
                    .saturating_sub(chrome_h_px)
                    .saturating_sub(devtools_h_px);
                if content_h_px > 0
                    && (self.scrollbar.is_visible(ScrollbarAxis::Vertical)
                        || self.scrollbar.is_visible(ScrollbarAxis::Horizontal))
                {
                    let start = (chrome_h_px as usize) * (sz.width as usize) * 4;
                    let len = (content_h_px as usize) * (sz.width as usize) * 4;
                    if start + len <= cpu_frame.len() {
                        self.scrollbar.paint_overlay(
                            &mut cpu_frame[start..start + len],
                            sz.width,
                            content_h_px,
                            scale,
                            self.chrome.light,
                        );
                    }
                }
                if devtools_h_px > 0 {
                    self.devtools.paint(
                        &mut cpu_frame,
                        sz.width,
                        sz.height,
                        scale,
                        self.chrome.light,
                        if self.chrome.is_fullscreen {
                            0.0
                        } else {
                            self.chrome.height
                        },
                    );
                }
            }

            if let Some(ref mut surf) = self.sb_surface {
                let _ = surf.resize(nw, nh);
                if let Ok(mut buffer) = surf.buffer_mut() {
                    rgba8_to_xrgb32(&cpu_frame, &mut buffer);
                    let _ = buffer.present();
                }
            }
            self.last_composite = Some((sz.width, sz.height, cpu_frame));
        }

        fn save_screenshot_if_requested(&mut self) {
            let Some(ref path) = self.config.screenshot_path else {
                return;
            };
            if self.screenshot_saved.is_some() {
                return;
            }
            if let Some(ref gpu) = self.gpu_presenter {
                if let Some(ref win) = self.window {
                    let sz = win.inner_size();
                    if let Some((w, h, rgba)) = gpu.read_screenshot(sz.width, sz.height) {
                        if write_png_rgba(path, w, h, &rgba).is_ok() {
                            println!(
                                "GUI_SCREENSHOT_META={{\"backend\":\"gpu-wgl-d3d11\",\"width\":{w},\"height\":{h},\"path\":\"{}\"}}",
                                path.display().to_string().replace('\\', "/")
                            );
                            self.screenshot_saved = Some(path.clone());
                        }
                        return;
                    }
                }
            }
            let Some((w, h, ref rgba)) = self.last_composite else {
                return;
            };
            if write_png_rgba(path, w, h, rgba).is_ok() {
                println!(
                    "GUI_SCREENSHOT_META={{\"backend\":\"cpu-software\",\"width\":{w},\"height\":{h},\"path\":\"{}\"}}",
                    path.display().to_string().replace('\\', "/")
                );
                self.screenshot_saved = Some(path.clone());
            }
        }

        fn spawn_auto_close_if_needed(&mut self) {
            if self.timer_spawned {
                return;
            }
            if let Some(ms) = self.config.auto_close_after_ms {
                self.timer_spawned = true;
                let proxy = self.proxy.clone();
                let _ = thread::Builder::new()
                    .name(String::from("helix-servo-autoclose"))
                    .spawn(move || {
                        thread::sleep(Duration::from_millis(ms));
                        let _ = proxy.send_event(ShellWakeEvent::AutoClose);
                    });
            }
        }
    }

    impl ApplicationHandler<ShellWakeEvent> for HelixServoWindowApp {
        #[allow(clippy::too_many_lines)]
        fn resumed(&mut self, event_loop: &ActiveEventLoop) {
            if self.window.is_some() {
                return;
            }
            self.appearance();
            let mut attrs = Window::default_attributes()
                .with_min_inner_size(LogicalSize::new(360, 320))
                .with_decorations(false)
                .with_title("Helix Browser")
                .with_inner_size(LogicalSize::new(self.config.width, self.config.height));
            if let Some(icon) = load_window_icon() {
                #[cfg(target_os = "windows")]
                {
                    use winit::platform::windows::WindowAttributesExtWindows;
                    attrs = attrs.with_taskbar_icon(Some(icon.clone()));
                }
                attrs = attrs.with_window_icon(Some(icon));
            }
            let window = match event_loop.create_window(attrs) {
                Ok(w) => Arc::new(w),
                Err(err) => {
                    self.init_error = Some(format!("window creation failed: {err}"));
                    event_loop.exit();
                    return;
                }
            };

            let sz = window.inner_size();
            let scale = window.scale_factor();
            self.config.scale_factor = scale;
            self.system_light = window.theme() == Some(winit::window::Theme::Light);
            self.appearance();
            self.window = Some(Arc::clone(&window));
            let (cw, ch) = self.content_phys_size(sz.width, sz.height);

            // Try native GPU presentation (`surfman::wgl` + `D3D11`) unless CPU mode requested.
            let mut gpu_opt = None;
            let verbose_log = self.config.verbose || std::env::var_os("HELIX_LOG").is_some();
            if self.config.rendering_mode == RenderingMode::GpuNativeWindow {
                match GpuWindowPresenter::try_new(&window, sz.width, sz.height, cw, ch, verbose_log)
                {
                    Ok(gpu) => gpu_opt = Some(gpu),
                    Err(err) => {
                        if verbose_log {
                            println!("RENDER_BACKEND=cpu-software-fallback reason={err}");
                        }
                    }
                }
            } else if verbose_log {
                println!("RENDER_BACKEND=cpu-software reason=explicit");
            }

            let shell = if let Some(gpu) = gpu_opt {
                let rc_dyn: Rc<dyn RenderingContext> = gpu.offscreen_rc.clone();
                let luid = gpu.adapter_luid();
                self.gpu_adapter_name = gpu.adapter_description();
                self.wmf_hw_decode_label = if gpu.interop_available {
                    String::from("D3D11 + WGL_NV_DX_interop sẵn sàng")
                } else {
                    String::from("Software / không có interop")
                };
                match ServoShell::new_with_rendering_context(
                    &self.config,
                    cw,
                    ch,
                    rc_dyn,
                    "gpu-wgl-d3d11",
                    luid,
                    Some(Arc::clone(&self.wake_cb)),
                ) {
                    Ok(sh) => {
                        self.gpu_presenter = Some(gpu);
                        sh
                    }
                    Err(err) => {
                        self.init_error = Some(format!("ServoShell GPU init failed: {err}"));
                        event_loop.exit();
                        return;
                    }
                }
            } else {
                let ctx = match softbuffer::Context::new(Arc::clone(&window)) {
                    Ok(c) => c,
                    Err(err) => {
                        self.init_error = Some(format!("softbuffer context failed: {err}"));
                        event_loop.exit();
                        return;
                    }
                };
                let surf = match softbuffer::Surface::new(&ctx, Arc::clone(&window)) {
                    Ok(s) => s,
                    Err(err) => {
                        self.init_error = Some(format!("softbuffer surface failed: {err}"));
                        event_loop.exit();
                        return;
                    }
                };
                self.sb_ctx = Some(ctx);
                self.sb_surface = Some(surf);
                match ServoShell::new(&self.config, cw, ch, Some(Arc::clone(&self.wake_cb))) {
                    Ok(sh) => sh,
                    Err(err) => {
                        self.init_error = Some(format!("ServoShell CPU init failed: {err}"));
                        event_loop.exit();
                        return;
                    }
                }
            };

            let mut shell = shell;
            shell.set_hidpi_scale_factor(scale);
            shell.resize_content(cw, ch);
            window.set_ime_allowed(true);
            self.window = Some(window);

            let (urls, target_active) = resolve_startup_tabs(&self.config, &self.profile);
            for (i, u) in urls.iter().enumerate() {
                if matches!(
                    crate::diagnostics_page::InternalPageKind::from_url(u),
                    Some(
                        crate::diagnostics_page::InternalPageKind::About
                            | crate::diagnostics_page::InternalPageKind::Diagnostics
                    )
                ) {
                    let _ = shell.open_tab(NEW_TAB_URL, i == target_active);
                    if let Some(id) = shell.tabs.active_tab_id() {
                        if let Some(tab) = shell.tabs.get_mut(id) {
                            if let Some(kind) =
                                crate::diagnostics_page::InternalPageKind::from_url(u)
                            {
                                tab.nav.url = String::from(kind.url());
                                tab.nav.title = String::from(kind.title());
                                tab.nav.is_internal_page = true;
                            }
                        }
                    }
                } else {
                    let _ = shell.open_tab(u, i == target_active);
                }
            }
            shell.tabs.sync_chrome(&mut self.chrome);
            self.chrome.bookmarks_count = self.profile.bookmarks.len();
            self.chrome.is_bookmarked = self
                .profile
                .bookmarks
                .is_bookmarked(&self.chrome.active_url);
            self.chrome.zoom_pct = self.profile.settings.zoom_pct;
            shell.set_active_zoom(self.profile.settings.zoom_factor());
            self.shell = Some(shell);
            self.sync_internal_and_crash_view();
            self.shields_dirty = true;
            self.sync_shields_panel_snapshot();
            self.init_ms = self.launch_start.elapsed().as_secs_f64() * 1000.0;
            self.spawn_auto_close_if_needed();
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
        }

        fn user_event(&mut self, event_loop: &ActiveEventLoop, event: ShellWakeEvent) {
            match event {
                ShellWakeEvent::EngineReady => {
                    let changed = self.process_shell_events();
                    let dirty = !self.chrome.is_new_tab
                        && self.shell.as_ref().is_some_and(ServoShell::has_dirty_frame);
                    if changed || dirty {
                        if let Some(ref w) = self.window {
                            w.request_redraw();
                        }
                    }
                }
                ShellWakeEvent::AutoClose => {
                    self.process_shell_events();
                    self.composite_and_present();
                    self.save_screenshot_if_requested();
                    event_loop.exit();
                }
            }
        }

        #[allow(clippy::too_many_lines)]
        fn window_event(
            &mut self,
            event_loop: &ActiveEventLoop,
            _window_id: WindowId,
            event: WindowEvent,
        ) {
            match event {
                WindowEvent::CloseRequested => {
                    self.process_shell_events();
                    self.composite_and_present();
                    self.save_screenshot_if_requested();
                    event_loop.exit();
                }
                WindowEvent::ThemeChanged(theme) => {
                    self.system_light = theme == winit::window::Theme::Light;
                    self.appearance();
                    self.redraw();
                }
                WindowEvent::Focused(false) => {
                    self.chrome.pressed = None;
                    self.modifiers = ModifiersState::empty();
                    self.reset_focus();
                }
                WindowEvent::Resized(_) => {
                    self.scrollbar_dirty = true;
                    self.chrome.is_maximized =
                        self.window.as_ref().is_some_and(|w| w.is_maximized());
                    self.timing("resize");
                    self.sync_resize();
                    if let Some(ref w) = self.window {
                        w.request_redraw();
                    }
                }
                WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                    let changed = (self.config.scale_factor - scale_factor).abs() > 1e-6;
                    self.config.scale_factor = scale_factor;
                    if let Some(ref mut shell) = self.shell {
                        shell.set_hidpi_scale_factor(scale_factor);
                    }
                    self.scrollbar_dirty = true;
                    self.chrome.recompute_height();
                    if changed {
                        self.last_rgba = None;
                        if let Some(ref mut gpu) = self.gpu_presenter {
                            gpu.invalidate_chrome_textures();
                        }
                    }
                    self.sync_resize();
                    self.sync_ime_focus();
                    if let Some(ref w) = self.window {
                        w.request_redraw();
                    }
                }
                WindowEvent::CursorMoved { position, .. } => {
                    self.cursor_phys = (position.x, position.y);
                    let win_sz = self.window.as_ref().map_or((1280, 760), |w| {
                        let s = w.inner_size();
                        (s.width, s.height)
                    });
                    let scale = self.scale();
                    let win_w_css = win_sz.0 as f32 / scale as f32;
                    let win_h_css = win_sz.1 as f32 / scale as f32;
                    let px_css = (position.x / scale) as f32;
                    let py_css = (position.y / scale) as f32;
                    let chrome_css = if self.chrome.is_fullscreen {
                        0.0
                    } else {
                        self.chrome.height
                    };
                    if self.chrome.context_menu.open
                        && self
                            .chrome
                            .context_menu
                            .on_pointer_move(win_w_css, win_h_css, px_css, py_css)
                    {
                        self.redraw();
                        return;
                    }
                    if self.devtools.open
                        && !self.chrome.is_fullscreen
                        && self
                            .devtools
                            .handle_pointer_move(win_w_css, win_h_css, chrome_css, px_css, py_css)
                    {
                        if self.devtools.resizing {
                            self.sync_resize();
                        }
                        self.redraw();
                        return;
                    }
                    let devtools_h_px = self.devtools_height_phys(win_sz.1);
                    let content_h_css = (win_sz
                        .1
                        .saturating_sub(self.chrome_height_phys())
                        .saturating_sub(devtools_h_px))
                        as f32
                        / scale as f32;
                    if !self.chrome.has_full_content_surface() && content_h_css > 0.0 {
                        let local_y_css =
                            ((position.y - f64::from(self.chrome_height_phys())) / scale) as f32;
                        if let Some((tx, ty)) = self.scrollbar.on_pointer_move(
                            win_w_css,
                            content_h_css,
                            px_css,
                            local_y_css,
                        ) {
                            if let Some(ref shell) = self.shell {
                                shell.scroll_active_to(tx, ty);
                            }
                            self.redraw();
                            return;
                        }
                    }
                    let banner_h_px = if self.chrome.crash_banner.visible {
                        (40.0 * scale).round() as u32
                    } else {
                        0
                    };
                    match route_pointer(
                        position.x,
                        position.y,
                        win_sz.0,
                        self.chrome_height_phys().saturating_add(banner_h_px),
                        0,
                        self.chrome.overlay,
                        self.chrome.has_full_content_surface(),
                    ) {
                        PointerRoute::Chrome => {
                            let hit = self.chrome.hit_test(
                                win_sz.0 as f32 / scale as f32,
                                win_sz.1 as f32 / scale as f32,
                                (position.x / scale) as f32,
                                (position.y / scale) as f32,
                            );
                            self.drag(
                                (position.x / scale) as f32,
                                hit,
                                win_sz.0 as f32 / scale as f32,
                            );
                            if hit != self.chrome.hovered {
                                self.hover_start = Instant::now();
                                self.chrome.tooltip = false;
                                self.chrome.hovered = hit;
                                if let Some(ref w) = self.window {
                                    w.request_redraw();
                                }
                            }
                            if let Some(ref shell) = self.shell {
                                shell.forward_mouse_leave();
                            }
                        }
                        PointerRoute::WebContent { local_x, local_y } => {
                            if self.chrome.hovered.take().is_some() {
                                self.chrome.tooltip = false;
                                self.redraw();
                            }
                            if let Some(ref shell) = self.shell {
                                shell.forward_mouse_move(local_x, local_y);
                            }
                        }
                    }
                    self.sync_cursor_icon();
                }
                WindowEvent::CursorLeft { .. } => {
                    self.chrome.tooltip = false;
                    self.redraw();
                    self.chrome.hovered = None;
                    if let Some(ref shell) = self.shell {
                        shell.forward_mouse_leave();
                    }
                }
                WindowEvent::MouseInput { state, button, .. } => {
                    if state == ElementState::Released {
                        self.scrollbar.on_pointer_up();
                        self.devtools.handle_pointer_up();
                        if self.chrome.pressed.take().is_some() {
                            self.redraw();
                            return;
                        }
                    }
                    if state == ElementState::Pressed && button == winit::event::MouseButton::Left {
                        if let Some(edge) = self.edge_at_cursor() {
                            self.apply_window_command(event_loop, WindowCommand::StartResize(edge));
                            return;
                        }
                    }
                    let win_sz = self.window.as_ref().map_or((1280, 760), |w| {
                        let s = w.inner_size();
                        (s.width, s.height)
                    });
                    let scale = self.scale();
                    let win_w_css = win_sz.0 as f32 / scale as f32;
                    let win_h_css = win_sz.1 as f32 / scale as f32;
                    let px_css = (self.cursor_phys.0 / scale) as f32;
                    let py_css = (self.cursor_phys.1 / scale) as f32;
                    let chrome_css = if self.chrome.is_fullscreen {
                        0.0
                    } else {
                        self.chrome.height
                    };
                    // Intercept clicks on active modal dialogs, context menus, <select>, color picker first.
                    if state == ElementState::Pressed {
                        if button == winit::event::MouseButton::Back {
                            self.apply_chrome_action(event_loop, ChromeAction::Back);
                            return;
                        }
                        if button == winit::event::MouseButton::Forward {
                            self.apply_chrome_action(event_loop, ChromeAction::Forward);
                            return;
                        }
                        if self.chrome.simple_dialog.open
                            && button == winit::event::MouseButton::Left
                        {
                            if let Some(accepted) = self
                                .chrome
                                .simple_dialog
                                .on_click(win_w_css, win_h_css, px_css, py_css)
                            {
                                let prompt_val = self.chrome.simple_dialog.input.clone();
                                self.chrome.simple_dialog.close();
                                if let (Some(k), Some(ref shell)) =
                                    (self.active_dialog_key.take(), &self.shell)
                                {
                                    shell.respond_simple_dialog(k, accepted, Some(&prompt_val));
                                }
                                self.redraw();
                            }
                            return;
                        }
                        if self.chrome.context_menu.open {
                            if button == winit::event::MouseButton::Left {
                                let (inside, cmd) = self
                                    .chrome
                                    .context_menu
                                    .on_click(win_w_css, win_h_css, px_css, py_css);
                                if let Some(cmd) = cmd {
                                    self.dispatch_context_menu_cmd(event_loop, cmd);
                                    return;
                                }
                                if inside {
                                    return;
                                }
                                if let (Some(k), Some(ref shell)) =
                                    (self.active_context_menu_key.take(), &self.shell)
                                {
                                    shell.dismiss_context_menu(k);
                                }
                                self.redraw();
                            } else {
                                self.chrome.context_menu.close();
                                if let (Some(k), Some(ref shell)) =
                                    (self.active_context_menu_key.take(), &self.shell)
                                {
                                    shell.dismiss_context_menu(k);
                                }
                                self.redraw();
                            }
                        }
                        if self.chrome.select_dropdown.open
                            && button == winit::event::MouseButton::Left
                        {
                            let (_consumed, opt) = self
                                .chrome
                                .select_dropdown
                                .on_click(win_w_css, win_h_css, px_css, py_css);
                            if let (Some(k), Some(ref shell)) =
                                (self.active_select_key.take(), &self.shell)
                            {
                                if let Some(opt_id) = opt {
                                    shell.respond_select(k, opt_id);
                                } else {
                                    shell.dismiss_select(k);
                                }
                            }
                            self.redraw();
                            return;
                        }
                        if self.chrome.color_picker.open
                            && button == winit::event::MouseButton::Left
                        {
                            if let Some(choice) = self
                                .chrome
                                .color_picker
                                .on_click(win_w_css, win_h_css, px_css, py_css)
                            {
                                if let (Some(k), Some(ref shell)) =
                                    (self.active_color_key.take(), &self.shell)
                                {
                                    shell.respond_color_picker(k, choice);
                                }
                                self.redraw();
                                return;
                            }
                        }
                    }
                    if state == ElementState::Pressed
                        && button == winit::event::MouseButton::Left
                        && self.chrome.sidebar.open
                        && !self.chrome.is_fullscreen
                    {
                        if let Some(act) = self.chrome.sidebar.on_click(
                            win_w_css,
                            win_h_css,
                            chrome_css,
                            px_css,
                            py_css,
                            &self.profile,
                        ) {
                            match act {
                                crate::chrome::sidebar::SidebarAction::SwitchTab(_) => {
                                    self.chrome.sidebar.sync_from_profile(&self.profile);
                                }
                                crate::chrome::sidebar::SidebarAction::Navigate(url) => {
                                    self.apply_chrome_action(
                                        event_loop,
                                        ChromeAction::NavigateUrl(url),
                                    );
                                }
                                crate::chrome::sidebar::SidebarAction::Close
                                | crate::chrome::sidebar::SidebarAction::RedrawOnly => {}
                            }
                            if self.chrome.sidebar.open {
                                self.chrome.focus_zone = crate::chrome::FocusZone::Sidebar;
                            } else {
                                self.chrome.focus_zone = crate::chrome::FocusZone::WebContent;
                            }
                            self.redraw();
                            return;
                        }
                    }
                    // Contain ALL mouse buttons (incl. right/middle) inside open DevTools drawer
                    // so they never leak into the web page underneath.
                    if self.devtools.open && !self.chrome.is_fullscreen {
                        let dt_top =
                            win_h_css - self.devtools.effective_height(win_h_css, chrome_css);
                        if py_css >= dt_top {
                            if state == ElementState::Pressed
                                && button == winit::event::MouseButton::Left
                            {
                                if let Some(act) = self
                                    .devtools
                                    .handle_click(win_w_css, win_h_css, chrome_css, px_css, py_css)
                                {
                                    self.focus = FocusTarget::BrowserChrome;
                                    self.chrome.focus_zone = crate::chrome::FocusZone::DevTools;
                                    self.chrome.address_focused = false;
                                    if let Some(ref shell) = self.shell {
                                        shell.set_content_focused(false);
                                    }
                                    self.dispatch_devtools_action(event_loop, act);
                                    self.sync_ime_focus();
                                }
                            }
                            return;
                        }
                    }
                    let devtools_h_px = self.devtools_height_phys(win_sz.1);
                    let content_h_css = (win_sz
                        .1
                        .saturating_sub(self.chrome_height_phys())
                        .saturating_sub(devtools_h_px))
                        as f32
                        / scale as f32;
                    if state == ElementState::Pressed
                        && button == winit::event::MouseButton::Left
                        && !self.chrome.is_new_tab
                        && self.chrome.overlay == ActiveOverlay::None
                        && content_h_css > 0.0
                    {
                        let local_y_css = ((self.cursor_phys.1
                            - f64::from(self.chrome_height_phys()))
                            / scale) as f32;
                        if self
                            .scrollbar
                            .hit_test_physical(
                                win_sz.0,
                                (content_h_css * scale as f32).round() as u32,
                                self.cursor_phys.0,
                                self.cursor_phys.1 - f64::from(self.chrome_height_phys()),
                                scale,
                            )
                            .is_some()
                        {
                            if let Some((tx, ty)) = self.scrollbar.on_pointer_down(
                                win_w_css,
                                content_h_css,
                                px_css,
                                local_y_css,
                            ) {
                                if let Some(ref shell) = self.shell {
                                    shell.scroll_active_to(tx, ty);
                                }
                            }
                            self.redraw();
                            return;
                        }
                    }

                    let banner_h_px = if self.chrome.crash_banner.visible {
                        (40.0 * scale).round() as u32
                    } else {
                        0
                    };
                    match route_pointer(
                        self.cursor_phys.0,
                        self.cursor_phys.1,
                        win_sz.0,
                        self.chrome_height_phys().saturating_add(banner_h_px),
                        0,
                        self.chrome.overlay,
                        self.chrome.has_full_content_surface(),
                    ) {
                        PointerRoute::Chrome => {
                            if state == ElementState::Pressed {
                                self.chrome_click(event_loop, button);
                            }
                        }
                        PointerRoute::WebContent { local_x, local_y } => {
                            if state == ElementState::Pressed {
                                let open_bg = button == winit::event::MouseButton::Middle
                                    || (button == winit::event::MouseButton::Left
                                        && self.modifiers.control_key());
                                if open_bg {
                                    if let Some(url) = self.chrome.hover_url.clone() {
                                        if url.starts_with("http://") || url.starts_with("https://")
                                        {
                                            if let Some(ref mut shell) = self.shell {
                                                let _ = shell.open_tab(&url, false);
                                                shell.tabs.sync_chrome(&mut self.chrome);
                                            }
                                            self.redraw();
                                            return;
                                        }
                                    }
                                }
                                self.focus = FocusTarget::WebContent;
                                self.chrome.focus_zone = crate::chrome::FocusZone::WebContent;
                                self.chrome.address_focused = false;
                                if let Some(ref shell) = self.shell {
                                    shell.set_content_focused(true);
                                }
                            }
                            if let Some(ref shell) = self.shell {
                                shell.forward_mouse_button(button, state, local_x, local_y);
                            }
                        }
                    }
                }
                WindowEvent::MouseWheel { delta, .. } => {
                    let down = match delta {
                        winit::event::MouseScrollDelta::LineDelta(_, y) => y < 0.,
                        winit::event::MouseScrollDelta::PixelDelta(p) => p.y < 0.,
                    };
                    if self.modifiers.control_key() && !self.chrome.has_full_content_surface() {
                        self.apply_shortcut(
                            event_loop,
                            if down {
                                BrowserShortcut::ZoomOut
                            } else {
                                BrowserShortcut::ZoomIn
                            },
                        );
                        return;
                    }
                    if self.chrome.overlay == ActiveOverlay::MainMenu {
                        let (w, h) = self.dimensions();
                        self.chrome.panel.scroll(down, w, h);
                        self.redraw();
                        return;
                    }
                    let win_sz = self.window.as_ref().map_or((1280, 760), |w| {
                        let s = w.inner_size();
                        (s.width, s.height)
                    });
                    let scale = self.scale();
                    if self.devtools.open
                        && !self.chrome.is_fullscreen
                        && self.devtools.handle_scroll(
                            win_sz.0 as f32 / scale as f32,
                            win_sz.1 as f32 / scale as f32,
                            if self.chrome.is_fullscreen {
                                0.0
                            } else {
                                self.chrome.height
                            },
                            (self.cursor_phys.0 / scale) as f32,
                            (self.cursor_phys.1 / scale) as f32,
                            if down { 3 } else { -3 },
                        )
                    {
                        self.redraw();
                        return;
                    }
                    if let PointerRoute::WebContent { local_x, local_y } = route_pointer(
                        self.cursor_phys.0,
                        self.cursor_phys.1,
                        win_sz.0,
                        self.chrome_height_phys(),
                        0,
                        self.chrome.overlay,
                        self.chrome.has_full_content_surface(),
                    ) {
                        if let Some(ref shell) = self.shell {
                            shell.forward_wheel(delta, self.modifiers, local_x, local_y);
                            self.scrollbar_dirty = true;
                        }
                    }
                }
                WindowEvent::ModifiersChanged(mods) => {
                    self.modifiers = mods.state();
                }
                WindowEvent::Ime(ime_ev) => {
                    let mapped = match ime_ev {
                        Ime::Enabled => ImeInputEvent::Enabled,
                        Ime::Preedit(text, cursor) => ImeInputEvent::Preedit { text, cursor },
                        Ime::Commit(text) => ImeInputEvent::Commit(text),
                        Ime::Disabled => ImeInputEvent::Disabled,
                    };
                    let next_focus = self.current_ime_focus();
                    let _ = self.ime.on_focus_change(next_focus);
                    let actions = self.ime.handle_ime_event(mapped);
                    self.apply_ime_actions_no_loop(actions);
                }
                WindowEvent::KeyboardInput { event, .. } => {
                    let mods = map_runtime_modifiers(self.modifiers);
                    let key = map_runtime_key(&event.logical_key);
                    let native_vk = match &event.logical_key {
                        Key::Unidentified(NativeKey::Windows(vk)) => Some(*vk),
                        _ => None,
                    };
                    if event.state == ElementState::Pressed {
                        self.ime.clear_commit_guard();
                        if self.chrome.context_menu.open {
                            match key {
                                KeyCode::ArrowDown => {
                                    self.chrome.context_menu.move_selection(1);
                                    self.redraw();
                                    return;
                                }
                                KeyCode::ArrowUp => {
                                    self.chrome.context_menu.move_selection(-1);
                                    self.redraw();
                                    return;
                                }
                                KeyCode::Enter => {
                                    if let Some(cmd) = self.chrome.context_menu.activate_selected()
                                    {
                                        self.dispatch_context_menu_cmd(event_loop, cmd);
                                    }
                                    return;
                                }
                                KeyCode::Escape => {
                                    self.chrome.context_menu.close();
                                    if let (Some(k), Some(ref shell)) =
                                        (self.active_context_menu_key.take(), &self.shell)
                                    {
                                        shell.dismiss_context_menu(k);
                                    }
                                    self.redraw();
                                    return;
                                }
                                _ => {}
                            }
                        }
                        if self.chrome.select_dropdown.open {
                            match key {
                                KeyCode::ArrowDown => {
                                    self.chrome.select_dropdown.move_selection(1);
                                    self.redraw();
                                    return;
                                }
                                KeyCode::ArrowUp => {
                                    self.chrome.select_dropdown.move_selection(-1);
                                    self.redraw();
                                    return;
                                }
                                KeyCode::Enter => {
                                    let opt_id = self
                                        .chrome
                                        .select_dropdown
                                        .highlighted
                                        .and_then(|i| self.chrome.select_dropdown.rows.get(i))
                                        .and_then(|r| r.option_id);
                                    self.chrome.select_dropdown.close();
                                    if let (Some(k), Some(ref shell)) =
                                        (self.active_select_key.take(), &self.shell)
                                    {
                                        if let Some(id) = opt_id {
                                            shell.respond_select(k, id);
                                        } else {
                                            shell.dismiss_select(k);
                                        }
                                    }
                                    self.redraw();
                                    return;
                                }
                                KeyCode::Escape => {
                                    self.chrome.select_dropdown.close();
                                    if let (Some(k), Some(ref shell)) =
                                        (self.active_select_key.take(), &self.shell)
                                    {
                                        shell.dismiss_select(k);
                                    }
                                    self.redraw();
                                    return;
                                }
                                _ => {}
                            }
                        }
                        if self.chrome.simple_dialog.open {
                            match key {
                                KeyCode::Enter => {
                                    let val = self.chrome.simple_dialog.input.clone();
                                    self.chrome.simple_dialog.close();
                                    if let (Some(k), Some(ref shell)) =
                                        (self.active_dialog_key.take(), &self.shell)
                                    {
                                        shell.respond_simple_dialog(k, true, Some(&val));
                                    }
                                    self.redraw();
                                    return;
                                }
                                KeyCode::Escape => {
                                    self.chrome.simple_dialog.close();
                                    if let (Some(k), Some(ref shell)) =
                                        (self.active_dialog_key.take(), &self.shell)
                                    {
                                        shell.respond_simple_dialog(k, false, None);
                                    }
                                    self.redraw();
                                    return;
                                }
                                KeyCode::Backspace
                                    if self.chrome.simple_dialog.kind
                                        == Some(
                                            crate::chrome::context_menu::SimpleDialogKind::Prompt,
                                        ) =>
                                {
                                    self.chrome.simple_dialog.input.pop();
                                    self.redraw();
                                    return;
                                }
                                KeyCode::Character(_)
                                    if self.chrome.simple_dialog.kind
                                        == Some(
                                            crate::chrome::context_menu::SimpleDialogKind::Prompt,
                                        )
                                        && !mods.ctrl
                                        && !mods.alt =>
                                {
                                    if let Some(txt) = event.text.as_deref() {
                                        let sanitized = crate::ime::normalize_input_text(txt);
                                        if !sanitized.is_empty()
                                            && self.chrome.simple_dialog.input.chars().count()
                                                + sanitized.chars().count()
                                                <= 500
                                        {
                                            self.chrome.simple_dialog.input.push_str(&sanitized);
                                        }
                                        self.redraw();
                                    }
                                    return;
                                }
                                _ => return,
                            }
                        }
                        if self.ime.is_composing() && key == KeyCode::Escape {
                            let acts = self.ime.on_escape_key();
                            self.apply_ime_actions_no_loop(acts);
                            return;
                        }
                        if self.handle_chrome_clipboard_shortcut(event_loop, &key, mods) {
                            return;
                        }
                        if self.devtools.open
                            && self.devtools.focused_input != DevToolsInputFocus::None
                            && crate::match_browser_shortcut(&key, mods).is_none()
                        {
                            if let KeyTextDecision::ForwardText(txt) =
                                self.ime.resolve_key_text_fallback(
                                    matches!(event.logical_key, Key::Character(_)),
                                    native_vk,
                                    event.text.as_deref(),
                                    true,
                                    mods.ctrl,
                                    mods.alt,
                                    mods.logo,
                                )
                            {
                                let _ = self.devtools.commit_ime(&txt);
                                self.redraw();
                                return;
                            }
                            if let Some(act) =
                                self.devtools.handle_key(&key, event.text.as_deref(), mods)
                            {
                                self.dispatch_devtools_action(event_loop, act);
                                return;
                            }
                        }
                        if self.chrome_key(event_loop, &key, &event.logical_key, mods) {
                            self.sync_ime_focus();
                            return;
                        }
                        let vk_decision = if native_vk == Some(VK_PACKET)
                            || native_vk == Some(crate::ime::VK_PROCESSKEY)
                        {
                            self.ime.resolve_key_text_fallback(
                                matches!(event.logical_key, Key::Character(_)),
                                native_vk,
                                event.text.as_deref(),
                                true,
                                mods.ctrl,
                                mods.alt,
                                mods.logo,
                            )
                        } else {
                            KeyTextDecision::ForwardKey
                        };
                        match vk_decision {
                            KeyTextDecision::Suppress => return,
                            KeyTextDecision::ForwardText(txt) => {
                                let target = self.current_ime_focus();
                                self.apply_ime_actions_no_loop(vec![if target
                                    == ImeFocusKind::WebContent
                                {
                                    ImeAction::ServoCommit(txt)
                                } else {
                                    ImeAction::ChromeCommit { target, text: txt }
                                }]);
                                return;
                            }
                            KeyTextDecision::ForwardKey => {}
                        }
                        match route_key_down(
                            &key,
                            mods,
                            self.focus,
                            self.chrome.address_focused || self.chrome.find_bar_open,
                            false,
                            self.chrome.has_full_content_surface(),
                        ) {
                            KeyRoute::Shortcut(sc) => {
                                self.apply_shortcut(event_loop, sc);
                                self.sync_ime_focus();
                            }
                            KeyRoute::Chrome => {
                                let act = if self.chrome.find_bar_open
                                    && !self.chrome.address_focused
                                {
                                    self.chrome
                                        .handle_find_key(&key, event.text.as_deref(), mods)
                                } else {
                                    self.chrome.handle_address_key(
                                        &key,
                                        event.text.as_deref(),
                                        mods,
                                    )
                                };
                                if let Some(act) = act {
                                    self.apply_chrome_action(event_loop, act);
                                }
                                self.sync_ime_focus();
                            }
                            KeyRoute::WebContent => {
                                if let Some(ref shell) = self.shell {
                                    if let Some(txt) = event.text.as_deref().filter(|s| {
                                        !s.is_empty()
                                            && !mods.ctrl
                                            && !mods.alt
                                            && !mods.logo
                                            && s.chars().any(|c| !c.is_ascii() && !c.is_control())
                                    }) {
                                        shell.forward_ime_commit(txt.to_owned());
                                    } else {
                                        if matches!(
                                            &event.logical_key,
                                            Key::Named(
                                                NamedKey::PageUp
                                                    | NamedKey::PageDown
                                                    | NamedKey::Home
                                                    | NamedKey::End
                                                    | NamedKey::ArrowUp
                                                    | NamedKey::ArrowDown
                                                    | NamedKey::Space
                                            )
                                        ) {
                                            self.scrollbar_dirty = true;
                                        }
                                        shell.forward_key_with_code(
                                            &event.logical_key,
                                            event.physical_key,
                                            event.state,
                                            self.modifiers,
                                            event.repeat,
                                        );
                                    }
                                }
                            }
                        }
                    } else if self.focus == FocusTarget::WebContent
                        && !self.chrome.address_focused
                        && !self.chrome.has_full_content_surface()
                        && native_vk != Some(VK_PACKET)
                        && native_vk != Some(crate::ime::VK_PROCESSKEY)
                        && crate::match_browser_shortcut(&key, mods).is_none()
                    {
                        if let Some(ref shell) = self.shell {
                            shell.forward_key_with_code(
                                &event.logical_key,
                                event.physical_key,
                                event.state,
                                self.modifiers,
                                event.repeat,
                            );
                        }
                    }
                }
                WindowEvent::RedrawRequested => {
                    self.process_shell_events();
                    self.composite_and_present();
                    if let Some((kind, start)) = self.pending_timing.take() {
                        println!(
                            "UI_PRESENT kind={kind} elapsed_us={}",
                            start.elapsed().as_micros()
                        );
                    }
                }
                _ => {}
            }
        }

        fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
            let mut want_redraw = self.process_shell_events();
            if let Some(reqs) = self
                .single_instance
                .as_ref()
                .map(helix_sandbox::single_instance::SingleInstanceServer::poll_requests)
            {
                if !reqs.is_empty() {
                    for req in reqs {
                        if let Some(ref mut shell) = self.shell {
                            for u in &req.urls {
                                let _ = shell.open_tab(u, true);
                            }
                            shell.tabs.sync_chrome(&mut self.chrome);
                        }
                        if req.activate {
                            if let Some(ref win) = self.window {
                                win.set_minimized(false);
                                win.focus_window();
                            }
                        }
                    }
                    self.sync_internal_and_crash_view();
                    want_redraw = true;
                }
            }
            if let Some(res) = self
                .update_check_rx
                .as_ref()
                .and_then(|rx| rx.try_recv().ok())
            {
                self.update_check_rx = None;
                self.update_status_text = match res {
                    crate::update_check::UpdateCheckResult::UpToDate => {
                        String::from("Đã ở phiên bản mới nhất")
                    }
                    crate::update_check::UpdateCheckResult::UpdateAvailable(m) => {
                        format!("Có bản mới: {} ({})", m.version, m.release_url)
                    }
                    crate::update_check::UpdateCheckResult::Error(e) => {
                        format!("Lỗi kiểm tra cập nhật: {e}")
                    }
                };
                self.chrome.status_message = Some(self.update_status_text.clone());
                self.sync_internal_and_crash_view();
                want_redraw = true;
            }
            let (_, h) = self.dimensions();
            want_redraw |= self.chrome.update_suggestions(&self.profile, h);
            if self.downloads.poll_updates() {
                self.downloads.sync_to_store(&mut self.profile.downloads);
                want_redraw = true;
            }
            if let Some(Ok(json)) = self
                .scrollbar_rx
                .as_ref()
                .and_then(|rx| rx.try_recv().ok())
                .map(Ok::<String, ()>)
            {
                if let Some(metrics) = ScrollbarMetrics::from_json(&json) {
                    // Only redraw when scroll geometry actually changed (eliminates idle redraws).
                    if self.scrollbar.update_metrics(metrics) {
                        want_redraw = true;
                    }
                }
                self.scrollbar_rx = None;
            }
            // Event-driven scrollbar metrics query ONLY after real scroll/resize/load/tab events
            // (debounced to >= 60ms during continuous wheel/drag; ZERO polling when idle!).
            if !self.chrome.has_full_content_surface()
                && self.scrollbar_rx.is_none()
                && self.scrollbar_dirty
                && self.last_scrollbar_poll.elapsed() >= Duration::from_millis(60)
            {
                if let Some(ref shell) = self.shell {
                    self.scrollbar_rx = shell.query_scrollbar_metrics();
                }
                self.scrollbar_dirty = false;
                self.last_scrollbar_poll = Instant::now();
            }
            if let Some((tab_id, kind, res)) = self
                .devtools_rx
                .as_ref()
                .and_then(|(id, k, rx)| rx.try_recv().ok().map(|r| (*id, *k, r)))
            {
                match (kind, res) {
                    ("eval", Ok(val)) => self.devtools.record_console(tab_id, "result", val),
                    ("eval", Err(err)) => self.devtools.record_console(tab_id, "error", err),
                    ("snapshot", Ok(json)) => {
                        let _ = self.devtools.apply_dom_snapshot_json(tab_id, &json);
                    }
                    ("inspect", Ok(json)) => {
                        let _ = self.devtools.apply_element_details_json(tab_id, &json);
                    }
                    ("style", Err(err)) => self.devtools.record_console(tab_id, "error", err),
                    _ => {}
                }
                self.devtools_rx = None;
                want_redraw = true;
            }
            if let Some(status) = self.find_rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
                self.chrome.find_status = status;
                self.find_rx = None;
                want_redraw = true;
            }
            if let Some((_key, paths)) = self
                .file_picker_rx
                .as_ref()
                .and_then(|rx| rx.try_recv().ok())
            {
                self.file_picker_rx = None;
                if !paths.is_empty() {
                    self.chrome.status_message = Some(format!("Selected {} file(s)", paths.len()));
                }
                want_redraw = true;
            }
            let mut next_deadline: Option<Duration> = None;
            let mut schedule = |d: Duration| {
                next_deadline = Some(match next_deadline {
                    Some(prev) => prev.min(d),
                    None => d,
                });
            };
            if self.chrome.hovered.is_some() && !self.chrome.tooltip {
                let target = Duration::from_millis(crate::chrome::TOOLTIP_DELAY_MS);
                let elapsed = self.hover_start.elapsed();
                if elapsed >= target {
                    self.chrome.tooltip = true;
                    want_redraw = true;
                } else {
                    schedule(target.saturating_sub(elapsed));
                }
            }
            want_redraw |= !self.chrome.has_full_content_surface()
                && self.shell.as_ref().is_some_and(ServoShell::has_dirty_frame);

            // Check active GPU video frames ONLY while at least one video pool is live.
            let mut active_media = false;
            if self.gpu_presenter.is_some() {
                if let Some(broker) = crate::media_backend::get_global_broker() {
                    let snap = broker.gpu_registry().snapshot();
                    if snap.active_pools > 0 {
                        active_media = true;
                    }
                    if snap.gpu_frames_ready != self.last_gpu_frames_ready {
                        self.last_gpu_frames_ready = snap.gpu_frames_ready;
                        want_redraw = true;
                    }
                }
            }
            if active_media
                || self
                    .shell
                    .as_ref()
                    .is_some_and(ServoShell::has_active_animations)
            {
                schedule(Duration::from_millis(16));
            }
            if self.scrollbar_dirty {
                let elapsed = self.last_scrollbar_poll.elapsed();
                let wait = Duration::from_millis(60).saturating_sub(elapsed);
                schedule(wait.max(Duration::from_millis(16)));
            }
            if self.downloads.active_worker_count() > 0 {
                schedule(Duration::from_millis(100));
            }

            // Periodic Brave-style Memory Saver sweep (every 15s when background tabs are live).
            let has_bg = self
                .shell
                .as_ref()
                .is_some_and(ServoShell::has_background_live_tabs);
            if has_bg && self.profile.settings.memory_saver_enabled {
                if self.last_memory_saver_check.elapsed() >= Duration::from_secs(15) {
                    self.last_memory_saver_check = Instant::now();
                    if let Some(ref mut shell) = self.shell {
                        let priv_bytes = {
                            let b_pid = helix_sandbox::current_pid();
                            let mut total = helix_sandbox::query_process_memory_detailed(b_pid)
                                .map_or(0, |m| m.private_bytes);
                            for cpid in helix_sandbox::enumerate_child_pids(b_pid) {
                                total = total.saturating_add(
                                    helix_sandbox::query_process_memory_detailed(cpid)
                                        .map_or(0, |m| m.private_bytes),
                                );
                            }
                            total
                        };
                        let threshold = self
                            .profile
                            .settings
                            .memory_saver_threshold_mb
                            .saturating_mul(1024 * 1024);
                        if shell.maybe_discard_idle_tabs(
                            true,
                            self.profile.settings.memory_saver_idle_secs,
                            threshold,
                            priv_bytes,
                        ) > 0
                        {
                            shell.tabs.sync_chrome(&mut self.chrome);
                            want_redraw = true;
                        }
                    }
                }
                schedule(Duration::from_secs(15));
            }

            if want_redraw {
                if let Some(ref w) = self.window {
                    w.request_redraw();
                }
            }
            // True event-driven sleep when idle (CPU idle < 1–2%).
            if let Some(dur) = next_deadline {
                event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + dur));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }
    }

    #[allow(clippy::needless_pass_by_value)]
    pub fn run_window(config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
        let launch_start = Instant::now();
        let event_loop = EventLoop::<ShellWakeEvent>::with_user_event()
            .build()
            .map_err(|e| ServoShellError::WindowInit(format!("event loop: {e}")))?;
        let proxy = event_loop.create_proxy();
        let wake_proxy = proxy.clone();
        let wake_cb: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = wake_proxy.send_event(ShellWakeEvent::EngineReady);
        });

        let (profile_dir, profile, profile_registry, guest_session, vault) = if config.guest_mode {
            let guest = GuestProfileSession::start().map_err(|e| {
                ServoShellError::WindowInit(format!("guest profile init failed: {e}"))
            })?;
            let dir = guest.dir().to_path_buf();
            let store = UserProfileStore::open(dir.clone(), true);
            let vault = PasswordVault::new_ephemeral(guest.id());
            (dir, store, None, Some(guest), vault)
        } else if config.private_browsing {
            let dir = resolve_profile_dir(config.user_data_dir.as_deref());
            let store = UserProfileStore::open(dir.clone(), true);
            let vault = PasswordVault::new_ephemeral("private");
            (dir, store, None, None, vault)
        } else {
            let root_dir = resolve_profile_dir(config.user_data_dir.as_deref());
            let mut reg = ProfileRegistry::load_or_init(root_dir.clone()).ok();
            let active_id = if let Some(ref requested) = config.profile_id {
                validate_profile_id(requested).map_err(|e| {
                    ServoShellError::WindowInit(format!("invalid --profile '{requested}': {e}"))
                })?;
                if let Some(ref mut r) = reg {
                    if r.get(requested).is_none() {
                        let _ = r.create_profile(
                            requested,
                            requested,
                            ProfileAccent::HelixPurple,
                            "H",
                        );
                    }
                    let _ = r.set_active(requested);
                }
                requested.clone()
            } else {
                reg.as_ref()
                    .map_or_else(|| String::from("default"), |r| r.active_id().to_owned())
            };
            let (dir, vault_path) = if let Some(ref r) = reg {
                match r.profile_paths(&active_id) {
                    Ok(paths) => (paths.dir, paths.vault),
                    Err(_) => (root_dir.clone(), root_dir.join("vault.enc")),
                }
            } else {
                (root_dir.clone(), root_dir.join("vault.enc"))
            };
            let store = UserProfileStore::open(dir.clone(), false);
            let vault = PasswordVault::open(&active_id, vault_path, false)
                .unwrap_or_else(|_| PasswordVault::new_ephemeral(&active_id));
            (dir, store, reg, None, vault)
        };
        let previous_dirty = crate::crash_recovery::SessionHealthMarker::check_and_mark_running(
            &profile_dir,
            helix_sandbox::current_pid(),
            config.private_browsing,
            config.guest_mode,
        )
        .ok()
        .flatten()
        .is_some();
        let crash_banner = crate::crash_recovery::CrashRecoveryBanner::from_startup(
            previous_dirty,
            config.private_browsing,
            config.guest_mode,
            &profile.session,
        );
        let single_instance = if !config.private_browsing
            && !config.guest_mode
            && !config.headless
            && !config.new_window
        {
            let root_dir = resolve_profile_dir(config.user_data_dir.as_deref());
            let key = crate::types::single_instance_key(&root_dir, config.profile_id.as_deref());
            helix_sandbox::single_instance::SingleInstanceServer::try_bind(&key)
                .ok()
                .flatten()
        } else {
            None
        };
        if !config.private_browsing && !config.guest_mode && !config.headless {
            if let Ok(exe) = std::env::current_exe() {
                let _ = helix_sandbox::os_integration::register_taskbar_jump_list(
                    &exe,
                    helix_sandbox::os_integration::HELIX_APP_USER_MODEL_ID,
                );
            }
        }
        let default_dl_dir = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .map_or_else(std::env::temp_dir, |h| h.join("Downloads"));
        let mut downloads = DownloadManager::new(
            profile_dir,
            default_dl_dir,
            config.private_browsing || config.guest_mode,
        );
        let _ = downloads.load_from_profile_dir();
        let updates_opt_in = profile.settings.check_updates_opt_in;
        let mut initial_chrome = BrowserChromeState::new(DEFAULT_CHROME_HEIGHT);
        initial_chrome.crash_banner = crash_banner;
        let mut app = HelixServoWindowApp {
            config: config.clone(),
            shell: None,
            gpu_presenter: None,
            chrome: initial_chrome,
            profile,
            window: None,
            sb_ctx: None,
            sb_surface: None,
            proxy,
            wake_cb,
            launch_start,
            init_ms: 0.0,
            last_title: String::new(),
            last_cursor_hint: CursorHint::Default,
            cursor_phys: (0.0, 0.0),
            modifiers: ModifiersState::empty(),
            focus: FocusTarget::WebContent,
            last_rgba: None,
            last_composite: None,
            console_lines: Vec::new(),
            denied_navigations: Vec::new(),
            screenshot_saved: None,
            init_error: None,
            timer_spawned: false,
            last_gpu_frames_ready: 0,
            shields_dirty: true,
            last_shields_update_status: String::new(),
            system_light: false,
            press_x: 0.,
            hover_start: Instant::now(),
            frame: Vec::new(),
            find_rx: None,
            find_index: 0,
            timing_enabled: std::env::var_os("HELIX_UI_TIMINGS").is_some(),
            pending_timing: None,
            ime: ImeCompositionState::new(),
            scrollbar: ScrollbarState::default(),
            scrollbar_rx: None,
            scrollbar_dirty: true,
            last_scrollbar_poll: Instant::now(),
            devtools: DevToolsState::new(),
            devtools_rx: None,
            downloads,
            browser_fullscreen: false,
            dom_fullscreen: false,
            pre_fullscreen_maximized: false,
            scrollbar_strip_buf: Vec::new(),
            hscroll_strip_buf: Vec::new(),
            devtools_full_buf: Vec::new(),
            devtools_strip_buf: Vec::new(),
            overlay_crop_buf: Vec::new(),
            last_memory_saver_check: Instant::now(),
            active_context_menu_key: None,
            active_select_key: None,
            active_dialog_key: None,
            active_color_key: None,
            file_picker_rx: None,
            profile_registry,
            guest_session,
            vault,
            a11y_tree: HelixA11yTree::new(),
            vault_revealed_id: None,
            vault_export_warning_pending: false,
            vault_search_query: String::new(),
            single_instance,
            crashed_tabs: std::collections::HashMap::new(),
            update_check_rx: None,
            default_browser_registered: false,
            update_status_text: if updates_opt_in {
                String::from("Sẵn sàng kiểm tra (read-only HTTPS)")
            } else {
                String::from("Tắt (chỉ kiểm tra khi bật tùy chọn)")
            },
            gpu_adapter_name: String::from("CPU Software"),
            wmf_hw_decode_label: String::from("Chưa kiểm tra"),
        };
        app.sync_profiles_and_vault_views();

        event_loop
            .run_app(&mut app)
            .map_err(|e| ServoShellError::WindowInit(format!("event loop exit: {e}")))?;

        if let Some(ref mut guest) = app.guest_session {
            let _ = guest.cleanup();
        }

        if let Some(err) = app.init_error {
            if let Some(mut sh) = app.shell.take() {
                sh.shutdown();
            }
            drop(app.gpu_presenter.take());
            return Err(ServoShellError::WindowInit(err));
        }

        let elapsed_ms = launch_start.elapsed().as_secs_f64() * 1000.0;
        let (metrics, tabs, shields_stats_json) = if let Some(ref mut sh) = app.shell {
            if !app.profile.private_mode {
                app.profile.session = SessionSnapshot::from_tabs_with_pinned(
                    sh.tabs.tabs(),
                    sh.tabs.active_index(),
                    sh.tabs.pinned_count(),
                );
                let _ = app.profile.save_all();
                let _ = crate::crash_recovery::SessionHealthMarker::mark_clean(
                    &app.profile.profile_dir,
                    helix_sandbox::current_pid(),
                    app.profile.private_mode,
                    app.config.guest_mode,
                );
            }
            let m = sh.snapshot_metrics();
            let t = sh.tabs.summaries();
            let s = Some(sh.shields_stats_json());
            (m, t, s)
        } else {
            (
                crate::metrics::ShellMetricsSnapshot::default(),
                Vec::new(),
                None,
            )
        };
        let metrics_json_saved = if let Some(ref path) = config.metrics_json_path {
            metrics
                .write_json(path, &tabs, app.init_ms, elapsed_ms)
                .map_err(ServoShellError::Io)?;
            Some(path.clone())
        } else {
            None
        };
        // CRITICAL: shut down Servo (which drops OffscreenRenderingContext-bound WebViews)
        // BEFORE dropping GpuWindowPresenter (WindowRenderingContext + GL resources).
        if let Some(mut sh) = app.shell.take() {
            sh.shutdown();
        }
        drop(app.gpu_presenter.take());

        Ok(ShellRunReport {
            tabs,
            init_ms: app.init_ms,
            elapsed_ms,
            frames_presented: metrics.frames_presented,
            metrics,
            screenshot_saved: app.screenshot_saved,
            metrics_json_saved,
            console_lines: app.console_lines,
            denied_navigations: app.denied_navigations,
            shields_stats_json,
        })
    }

    fn run_lifecycle_checkpoints(
        shell: &mut ServoShell,
        launch_start: Instant,
        multiprocess: bool,
    ) {
        let self_pid = helix_sandbox::current_pid();
        let s0 = crate::memory_profiler::MemoryProfiler::sample_tree(
            self_pid,
            None,
            "lifecycle_open_all",
            launch_start.elapsed().as_millis() as u64,
            multiprocess,
        );
        println!("LIFECYCLE_JSON={}", s0.to_json());

        let all_ids: Vec<_> = shell.tabs.tabs().iter().map(|t| t.id).collect();
        let half = all_ids.len() / 2;
        for &id in &all_ids[..half] {
            shell.close_tab(id);
        }
        let w1 = Instant::now();
        while w1.elapsed() < Duration::from_secs(15) {
            let _ = shell.poll();
            thread::sleep(Duration::from_millis(100));
        }
        let s1 = crate::memory_profiler::MemoryProfiler::sample_tree(
            self_pid,
            None,
            "lifecycle_closed_half_15s",
            launch_start.elapsed().as_millis() as u64,
            multiprocess,
        );
        println!("LIFECYCLE_JSON={}", s1.to_json());

        for &id in &all_ids[half..] {
            shell.close_tab(id);
        }
        let w2 = Instant::now();
        while w2.elapsed() < Duration::from_secs(15) {
            let _ = shell.poll();
            thread::sleep(Duration::from_millis(100));
        }
        let s2 = crate::memory_profiler::MemoryProfiler::sample_tree(
            self_pid,
            None,
            "lifecycle_closed_all_15s",
            launch_start.elapsed().as_millis() as u64,
            multiprocess,
        );
        println!("LIFECYCLE_JSON={}", s2.to_json());
    }

    fn settle_and_probe(shell: &mut ServoShell, start: Instant, config: &ServoShellConfig) {
        if let Some(ms) = config.auto_close_after_ms {
            let target = Duration::from_millis(ms);
            if config.probe_js.is_some() || config.screenshot_path.is_some() {
                while start.elapsed() < target {
                    let _ = shell.poll();
                    if shell.has_dirty_frame() {
                        let _ = shell.paint_active_only();
                    }
                    thread::sleep(Duration::from_millis(16));
                }
            } else {
                let remaining = target.saturating_sub(start.elapsed());
                if !remaining.is_zero() {
                    thread::sleep(remaining);
                }
            }
        }
        if let Some(ref expr) = config.probe_js {
            match shell.evaluate_active_js(expr, Duration::from_secs(10)) {
                Ok(val) => println!("PROBE_JSON={val}"),
                Err(err) => println!("PROBE_ERR={err}"),
            }
        }
    }

    fn save_headless_screenshot(
        shell: &mut ServoShell,
        config: &ServoShellConfig,
    ) -> Result<Option<PathBuf>, ServoShellError> {
        let Some(ref path) = config.screenshot_path else {
            return Ok(None);
        };
        let active_is_internal = shell
            .tabs
            .active_tab()
            .is_none_or(|t| t.nav.is_internal_page);
        if active_is_internal {
            let w = config.width.max(1);
            let h = config.height.max(1);
            let scale = (config.scale_factor as f32).max(1.0);
            let mut chrome = BrowserChromeState::new(DEFAULT_CHROME_HEIGHT);
            shell.tabs.sync_chrome(&mut chrome);
            let rgba = rasterize_chrome_rgba(&chrome, w, h, scale);
            write_png_rgba(path, w, h, &rgba).map_err(ServoShellError::Io)?;
            println!(
                "SCREENSHOT_META={{\"source\":\"chrome_internal_page\",\"capture_ms\":0,\"width\":{w},\"height\":{h},\"navigation_generation\":0,\"frame_state\":\"internal\"}}"
            );
            return Ok(Some(path.clone()));
        }
        let cap_timeout = Duration::from_millis(config.load_timeout_ms.clamp(5_000, 20_000));
        match shell.capture_active_screenshot(cap_timeout) {
            Ok(cap) => {
                write_png_rgba(path, cap.width, cap.height, &cap.rgba)
                    .map_err(ServoShellError::Io)?;
                let fstate = shell
                    .tabs
                    .active_tab()
                    .map_or("unknown", |t| t.frame_state.label());
                println!(
                    "SCREENSHOT_META={{\"source\":\"{}\",\"capture_ms\":{},\"width\":{},\"height\":{},\"navigation_generation\":{},\"frame_state\":\"{}\"}}",
                    cap.source,
                    cap.capture_ms,
                    cap.width,
                    cap.height,
                    cap.navigation_generation,
                    fstate
                );
                Ok(Some(path.clone()))
            }
            Err(err) => {
                println!("SCREENSHOT_ERR={err}");
                Err(err)
            }
        }
    }

    #[allow(clippy::needless_pass_by_value, clippy::too_many_lines)]
    pub fn run_headless(config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
        let launch_start = Instant::now();
        let content_h = config
            .height
            .saturating_sub(DEFAULT_CHROME_HEIGHT as u32)
            .max(1);
        let mut shell = ServoShell::new(&config, config.width, content_h, None)?;
        let mut profile = config.user_data_dir.as_deref().map(|dir| {
            UserProfileStore::open(resolve_profile_dir(Some(dir)), config.private_browsing)
        });
        let (urls, active_idx) = if let Some(ref prof) = profile {
            resolve_startup_tabs(&config, prof)
        } else if config.initial_urls.is_empty() {
            (vec![String::from(NEW_TAB_URL)], 0)
        } else {
            let idx = config.initial_urls.len().saturating_sub(1);
            (config.initial_urls.clone(), idx)
        };
        for (i, u) in urls.iter().enumerate() {
            shell.open_tab(u, i == active_idx)?;
        }
        let init_ms = launch_start.elapsed().as_secs_f64() * 1000.0;

        let mut console_lines = Vec::new();
        let mut denied_navigations = Vec::new();
        let timeout = Duration::from_millis(config.load_timeout_ms.max(500));
        let start = Instant::now();

        loop {
            for ev in shell.poll() {
                match ev {
                    ServoTabEvent::ConsoleMessage {
                        tab_id,
                        level,
                        message,
                    } if console_lines.len() < 200 => {
                        console_lines.push(format!("[{tab_id} console.{level}] {message}"));
                    }
                    ServoTabEvent::NavigationDenied {
                        tab_id,
                        url,
                        reason,
                    } => {
                        denied_navigations.push(format!("{tab_id} denied '{url}': {reason}"));
                    }
                    ServoTabEvent::LoadStatusChanged { tab_id, status } => {
                        if status == TabLoadStatus::Complete {
                            if let Some(ref mut prof) = profile {
                                if let Some(tab) = shell.tabs.get(tab_id) {
                                    let is_priv = prof.private_mode || tab.is_private;
                                    prof.history.record_visit(
                                        &tab.nav.url,
                                        &tab.nav.title,
                                        is_priv,
                                    );
                                }
                            }
                        }
                        if config.trace_resources {
                            eprintln!(
                                "[TRACE +{}ms] {tab_id} status={}",
                                launch_start.elapsed().as_millis(),
                                status.label()
                            );
                        }
                    }
                    ServoTabEvent::UrlChanged { tab_id, url } if config.trace_resources => {
                        eprintln!(
                            "[TRACE +{}ms] {tab_id} url={url}",
                            launch_start.elapsed().as_millis()
                        );
                    }
                    _ => {}
                }
            }
            if shell.has_dirty_frame() {
                let _ = shell.paint_active_only();
            }
            let all_settled = shell.tabs.tabs().iter().all(|t| {
                t.nav.is_internal_page
                    || matches!(
                        t.nav.load_status,
                        TabLoadStatus::Complete | TabLoadStatus::Failed(_)
                    )
            });
            if all_settled || start.elapsed() >= timeout {
                break;
            }
            thread::sleep(Duration::from_millis(16));
        }

        // Allow optional SPA hydration / probe settle window before synchronized capture.
        settle_and_probe(&mut shell, start, &config);

        let screenshot_saved = match save_headless_screenshot(&mut shell, &config) {
            Ok(saved) => saved,
            Err(err) => {
                shell.shutdown();
                return Err(err);
            }
        };

        if config.lifecycle_test {
            run_lifecycle_checkpoints(&mut shell, launch_start, config.enable_multiprocess);
        }

        let elapsed_ms = launch_start.elapsed().as_secs_f64() * 1000.0;
        if let Some(ref mut prof) = profile {
            if !prof.private_mode {
                prof.session = SessionSnapshot::from_tabs_with_pinned(
                    shell.tabs.tabs(),
                    shell.tabs.active_index(),
                    shell.tabs.pinned_count(),
                );
                let _ = prof.save_all();
            }
        }
        let metrics = shell.snapshot_metrics();
        let tabs = shell.tabs.summaries();
        let shields_stats_json = Some(shell.shields_stats_json());
        let metrics_json_saved = if let Some(ref path) = config.metrics_json_path {
            metrics
                .write_json(path, &tabs, init_ms, elapsed_ms)
                .map_err(ServoShellError::Io)?;
            Some(path.clone())
        } else {
            None
        };
        shell.shutdown();

        Ok(ShellRunReport {
            tabs,
            init_ms,
            elapsed_ms,
            frames_presented: metrics.frames_presented,
            metrics,
            screenshot_saved,
            metrics_json_saved,
            console_lines,
            denied_navigations,
            shields_stats_json,
        })
    }

    fn rgba8_to_xrgb32(rgba: &[u8], dst: &mut [u32]) {
        let (pixels, _) = rgba.as_chunks::<4>();
        for (pixel_out, &[r, g, b, _a]) in dst.iter_mut().zip(pixels) {
            *pixel_out = (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b);
        }
    }

    fn map_runtime_modifiers(state: ModifiersState) -> Modifiers {
        Modifiers {
            shift: state.shift_key(),
            ctrl: state.control_key(),
            alt: state.alt_key(),
            logo: state.super_key(),
        }
    }

    fn map_runtime_key(key: &Key) -> KeyCode {
        match key {
            Key::Character(s) => KeyCode::Character(s.to_string()),
            Key::Named(NamedKey::Enter) => KeyCode::Enter,
            Key::Named(NamedKey::Backspace) => KeyCode::Backspace,
            Key::Named(NamedKey::Delete) => KeyCode::Delete,
            Key::Named(NamedKey::Escape) => KeyCode::Escape,
            Key::Named(NamedKey::Tab) => KeyCode::Tab,
            Key::Named(NamedKey::Space) => KeyCode::Space,
            Key::Named(NamedKey::ArrowUp) => KeyCode::ArrowUp,
            Key::Named(NamedKey::ArrowDown) => KeyCode::ArrowDown,
            Key::Named(NamedKey::ArrowLeft) => KeyCode::ArrowLeft,
            Key::Named(NamedKey::ArrowRight) => KeyCode::ArrowRight,
            Key::Named(NamedKey::Home) => KeyCode::Home,
            Key::Named(NamedKey::End) => KeyCode::End,
            Key::Named(NamedKey::PageUp) => KeyCode::PageUp,
            Key::Named(NamedKey::PageDown) => KeyCode::PageDown,
            Key::Named(NamedKey::F5) => KeyCode::F5,
            Key::Named(NamedKey::F11) => KeyCode::F11,
            Key::Named(NamedKey::F12) => KeyCode::F12,
            _ => KeyCode::Other,
        }
    }
}

/// Launches the interactive Helix browser window powered by Servo `0.9.0`.
///
/// # Errors
/// Returns [`ServoShellError`] if initialization or presentation fails.
#[cfg(feature = "servo-engine")]
pub fn run_servo_browser_window(
    config: ServoShellConfig,
) -> Result<ShellRunReport, ServoShellError> {
    imp::run_window(config)
}

/// Runs the Servo shell headlessly (multi-tab lifecycle, screenshots, metrics).
///
/// # Errors
/// Returns [`ServoShellError`] if initialization, loading, or export fails.
#[cfg(feature = "servo-engine")]
pub fn run_servo_headless(config: ServoShellConfig) -> Result<ShellRunReport, ServoShellError> {
    imp::run_headless(config)
}
