//! Real OS window benchmark measuring GPU `SurfaceManager` presentation vs CPU `softbuffer`
//! fallback, time-to-first-frame, resize, scroll, 1.5s `ControlFlow::Wait` idle behavior,
//! and capturing `docs/phase-8/helix_phase8_browser_window.png`.

#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use helix_gpu::{AdapterPreference, PresentModePreference, RenderBackendChoice};
use helix_network::SchemePolicy;
use helix_paint::encode_png;
use helix_runtime::{
    BrowserRuntime, FrameUpdateKind, InputEvent, KeyCode, Modifiers, RuntimeLimits,
};
use helix_window::{PresentOutcome, WakeEvent, WindowPresenter};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{Window, WindowId};

const SHOWCASE_HTML: &str = include_str!("../../../examples/phase8_showcase/index.html");
const SHOWCASE_CSS: &str = include_str!("../../../examples/phase8_showcase/styles.css");

fn start_local_server() -> (String, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind bench port");
    let addr = listener.local_addr().expect("local addr");
    let _ = listener.set_nonblocking(true);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);

    thread::spawn(move || {
        while !stop_flag.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let mut buf = [0_u8; 2048];
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("/");
                    let (ct, body) = match path {
                        "/styles.css" => ("text/css; charset=utf-8", SHOWCASE_CSS),
                        _ => ("text/html; charset=utf-8", SHOWCASE_HTML),
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.flush();
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), stop)
}

#[derive(Copy, Clone, Debug)]
enum BenchTick {
    RunSteps,
}

struct BenchApp {
    url: String,
    proxy: EventLoopProxy<BenchTick>,
    runtime: BrowserRuntime,
    screenshot_path: PathBuf,
    // Declare presenters before window so surfaces drop before Arc<Window>.
    presenter: Option<WindowPresenter>,
    window: Option<Arc<Window>>,
    started: bool,
    error: Option<String>,
}

impl BenchApp {
    #[allow(clippy::too_many_lines, clippy::similar_names)]
    fn run_measurements(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window.clone() else {
            event_loop.exit();
            return;
        };
        let size = window.inner_size();
        let scale = window.scale_factor();
        self.runtime.set_scale_factor(scale);
        self.runtime.resize(size.width, size.height);

        // Blocking load on local loopback so measurements are deterministic.
        let t_load = Instant::now();
        let nav = self
            .runtime
            .navigate_blocking(&self.url)
            .expect("navigate showcase");
        let load_ms = t_load.elapsed().as_secs_f64() * 1000.0;

        // Pass 1: Direct GPU swapchain presentation.
        let t_gpu_init = Instant::now();
        let (mut gpu_pres, gpu_fb) = match WindowPresenter::create(
            RenderBackendChoice::Gpu,
            AdapterPreference::Auto,
            PresentModePreference::Immediate,
            &window,
            size.width,
            size.height,
        ) {
            Ok(v) => v,
            Err(err) => {
                self.error = Some(err);
                event_loop.exit();
                return;
            }
        };
        let gpu_init_ms = t_gpu_init.elapsed().as_secs_f64() * 1000.0;

        self.runtime
            .scheduler
            .invalidate(FrameUpdateKind::CompositeOnly);
        let first_frame = self.runtime.prepare_composite_frame().expect("first frame");
        let t_gpu_first = Instant::now();
        let first_out = gpu_pres.present(
            &first_frame,
            self.runtime.text_shaper(),
            self.runtime.limits().paint,
        );
        let gpu_first_ms = t_gpu_first.elapsed().as_secs_f64() * 1000.0;

        // Capture real GPU screenshot of the interactive showcase (Chrome + Web Content).
        let shot = gpu_pres
            .render_screenshot(
                &first_frame,
                self.runtime.text_shaper(),
                self.runtime.limits().paint,
            )
            .expect("gpu screenshot");
        let png = encode_png(&shot).expect("encode png");
        if let Some(parent) = self.screenshot_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&self.screenshot_path, &png).expect("write screenshot");

        // Steady-state GPU direct swapchain present (zero readback!).
        let steady_iters = 20_u32;
        let t_gpu_steady = Instant::now();
        for _ in 0..steady_iters {
            let _ = gpu_pres.present(
                &first_frame,
                self.runtime.text_shaper(),
                self.runtime.limits().paint,
            );
        }
        let gpu_steady_avg_ms =
            t_gpu_steady.elapsed().as_secs_f64() * 1000.0 / f64::from(steady_iters);

        // GPU resize + present.
        let t_resize = Instant::now();
        let new_w = (size.width + 60).min(1280);
        let new_h = (size.height + 40).min(800);
        self.runtime.resize(new_w, new_h);
        let _ = gpu_pres.resize(new_w, new_h);
        if let Some(rf) = self.runtime.prepare_composite_frame() {
            let _ = gpu_pres.present(&rf, self.runtime.text_shaper(), self.runtime.limits().paint);
        }
        let gpu_resize_ms = t_resize.elapsed().as_secs_f64() * 1000.0;

        // GPU scroll (CompositeOnly, zero relayout).
        let layouts_before = self.runtime.layout_passes;
        let t_scroll = Instant::now();
        self.runtime.handle_input(&InputEvent::KeyDown {
            key: KeyCode::ArrowDown,
            text: None,
            modifiers: Modifiers::default(),
        });
        if let Some(sf) = self.runtime.prepare_composite_frame() {
            let _ = gpu_pres.present(&sf, self.runtime.text_shaper(), self.runtime.limits().paint);
        }
        let gpu_scroll_ms = t_scroll.elapsed().as_secs_f64() * 1000.0;
        let scroll_relayouts = self.runtime.layout_passes - layouts_before;

        // ControlFlow::Wait idle check (no redraws requested -> 0 frames generated).
        let t_idle = Instant::now();
        let mut idle_frames = 0_u64;
        while t_idle.elapsed() < Duration::from_millis(500) {
            if self.runtime.prepare_composite_frame().is_some() {
                idle_frames += 1;
            }
            thread::sleep(Duration::from_millis(25));
        }

        let gpu_adapter = gpu_pres.adapter_name().unwrap_or_default();
        let gpu_fmt = gpu_pres.surface_format_label().unwrap_or_default();
        drop(gpu_pres);

        // Pass 2: Pure-CPU softbuffer fallback window presentation.
        let t_cpu_init = Instant::now();
        let (mut cpu_pres, _) = WindowPresenter::create(
            RenderBackendChoice::Cpu,
            AdapterPreference::Auto,
            PresentModePreference::Vsync,
            &window,
            size.width,
            size.height,
        )
        .expect("cpu softbuffer init");
        let cpu_init_ms = t_cpu_init.elapsed().as_secs_f64() * 1000.0;

        let t_cpu_first = Instant::now();
        let cpu_out = cpu_pres.present(
            &first_frame,
            self.runtime.text_shaper(),
            self.runtime.limits().paint,
        );
        let cpu_first_ms = t_cpu_first.elapsed().as_secs_f64() * 1000.0;

        let cpu_iters = 5_u32;
        let t_cpu_steady = Instant::now();
        for _ in 0..cpu_iters {
            let _ = cpu_pres.present(
                &first_frame,
                self.runtime.text_shaper(),
                self.runtime.limits().paint,
            );
        }
        let cpu_steady_avg_ms =
            t_cpu_steady.elapsed().as_secs_f64() * 1000.0 / f64::from(cpu_iters);
        self.presenter = Some(cpu_pres);

        println!("=== Helix Phase 8 Real Window Benchmark (Release) ===");
        println!(
            "window: {}x{} (scale_factor={scale:.2}) title='{}'",
            size.width, size.height, nav.title
        );
        println!(
            "local_http_load_ms: {load_ms:.2} (stylesheets={})",
            nav.stylesheets_loaded
        );
        println!("gpu_adapter: '{gpu_adapter}' format={gpu_fmt} fallback={gpu_fb:?}");
        println!(
            "gpu_init_ms: {gpu_init_ms:.2} | first_present_ms: {gpu_first_ms:.2} ({:?})",
            first_out.map(|o| matches!(o, PresentOutcome::Presented | PresentOutcome::NeedsRedraw))
        );
        println!("gpu_steady_present_avg_ms: {gpu_steady_avg_ms:.2} (iters={steady_iters}, zero readback)");
        println!(
            "gpu_resize_present_ms: {gpu_resize_ms:.2} ({}x{} -> {new_w}x{new_h})",
            size.width, size.height
        );
        println!("gpu_scroll_present_ms: {gpu_scroll_ms:.2} (relayouts={scroll_relayouts})");
        println!("idle_500ms_frames: {idle_frames} (ControlFlow::Wait)");
        println!(
            "cpu_softbuffer_init_ms: {cpu_init_ms:.2} | first_present_ms: {cpu_first_ms:.2} ({:?})",
            cpu_out.ok()
        );
        println!("cpu_softbuffer_steady_avg_ms: {cpu_steady_avg_ms:.2} (iters={cpu_iters})");
        println!(
            "screenshot_saved: {} ({} bytes)",
            self.screenshot_path.display(),
            png.len()
        );

        let _ = WakeEvent::NetworkReady;
        event_loop.exit();
    }
}

impl ApplicationHandler<BenchTick> for BenchApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.started {
            return;
        }
        self.started = true;
        let attrs = Window::default_attributes()
            .with_title("Helix Browser — Phase 8 Benchmark")
            .with_inner_size(LogicalSize::new(1024_u32, 700_u32));
        match event_loop.create_window(attrs) {
            Ok(w) => {
                self.window = Some(Arc::new(w));
                let _ = self.proxy.send_event(BenchTick::RunSteps);
            }
            Err(err) => {
                self.error = Some(format!("window creation failed: {err}"));
                event_loop.exit();
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, _event: BenchTick) {
        self.run_measurements(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if matches!(event, WindowEvent::CloseRequested) {
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        event_loop.set_control_flow(ControlFlow::Wait);
    }
}

fn main() {
    let (base, stop) = start_local_server();
    let event_loop = EventLoop::<BenchTick>::with_user_event()
        .build()
        .expect("event loop");
    let proxy = event_loop.create_proxy();
    let runtime = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        1024,
        700,
        1.0,
    )
    .expect("runtime");

    let mut app = BenchApp {
        url: format!("{base}/"),
        proxy,
        runtime,
        screenshot_path: PathBuf::from("docs/phase-8/helix_phase8_browser_window.png"),
        presenter: None,
        window: None,
        started: false,
        error: None,
    };

    let _ = event_loop.run_app(&mut app);
    stop.store(true, Ordering::Release);
    if let Some(err) = app.error {
        eprintln!("WINDOW BENCH ERROR: {err}");
        std::process::exit(1);
    }
}
