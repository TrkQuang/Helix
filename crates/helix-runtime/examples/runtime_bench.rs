//! Release benchmark measuring local HTTP HTML+CSS load, parse/style/layout/paint,
//! zero-relayout scrolling (`CompositeOnly` and `PaintOnly`), and viewport resize.

#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use helix_network::SchemePolicy;
use helix_paint::SoftwareRasterizer;
use helix_runtime::{
    BrowserRuntime, FrameUpdateKind, InputEvent, KeyCode, Modifiers, RuntimeLimits,
};

const SHOWCASE_HTML: &str = include_str!("../../../examples/phase8_showcase/index.html");
const SHOWCASE_CSS: &str = include_str!("../../../examples/phase8_showcase/styles.css");

fn start_local_server() -> (String, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind benchmark port");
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

#[allow(clippy::too_many_lines)]
fn main() {
    let (base, stop) = start_local_server();
    let url = format!("{base}/");
    let bytes_total = SHOWCASE_HTML.len() + SHOWCASE_CSS.len();

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        1024,
        700,
        1.0,
    )
    .expect("runtime init");

    // 1. Cold local HTTP navigation (HTML + external CSS + parse + style + layout + paint).
    let t_nav = Instant::now();
    let nav_out = rt.navigate_blocking(&url).expect("navigate");
    let nav_ms = t_nav.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(nav_out.status_code, Some(200));
    assert_eq!(nav_out.stylesheets_loaded, 1);

    // 2. Headless CPU rasterization of the composite Chrome+Content DisplayList.
    rt.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
    let frame = rt.prepare_composite_frame().expect("composite frame");
    let t_cpu = Instant::now();
    let (_, cpu_stats) = SoftwareRasterizer::new()
        .rasterize(
            &frame.display_list,
            frame.physical_width,
            frame.physical_height,
            frame.clear_color,
            rt.text_shaper(),
            rt.limits().paint,
        )
        .expect("cpu raster");
    let cpu_ms = t_cpu.elapsed().as_secs_f64() * 1000.0;

    // 3. Root document scroll (CompositeOnly, zero relayout/restyle).
    let layouts_before = rt.layout_passes;
    let styles_before = rt.style_passes;
    let scroll_iters = 50_u32;
    let t_scroll = Instant::now();
    for i in 0..scroll_iters {
        let key = if i % 2 == 0 {
            KeyCode::ArrowDown
        } else {
            KeyCode::ArrowUp
        };
        rt.handle_input(&InputEvent::KeyDown {
            key,
            text: None,
            modifiers: Modifiers::default(),
        });
        let _ = rt.prepare_composite_frame();
    }
    let scroll_avg_ms = t_scroll.elapsed().as_secs_f64() * 1000.0 / f64::from(scroll_iters);
    let scroll_relayouts = rt.layout_passes - layouts_before;
    let scroll_restyles = rt.style_passes - styles_before;

    // 4. Viewport resize (LayoutAndPaint, zero restyle).
    let resize_iters = 20_u32;
    let t_resize = Instant::now();
    for i in 0..resize_iters {
        let w = if i % 2 == 0 { 1180 } else { 960 };
        let h = if i % 2 == 0 { 760 } else { 640 };
        rt.resize(w, h);
        let _ = rt.prepare_composite_frame();
    }
    let resize_avg_ms = t_resize.elapsed().as_secs_f64() * 1000.0 / f64::from(resize_iters);

    // 5. Full restyle + layout + paint pass.
    let restyle_iters = 10_u32;
    let t_full = Instant::now();
    for _ in 0..restyle_iters {
        rt.scheduler.invalidate(FrameUpdateKind::FullStyleAndLayout);
        let _ = rt.prepare_composite_frame();
    }
    let full_avg_ms = t_full.elapsed().as_secs_f64() * 1000.0 / f64::from(restyle_iters);

    // 6. Idle skip check.
    let skipped = rt.prepare_composite_frame().is_none();

    let lo = rt.layout_output().expect("layout output");
    let diag = rt.frame_diagnostics();
    println!("=== Helix Phase 8 Runtime Benchmark (Release) ===");
    println!(
        "showcase_bytes: html={}B css={}B total={}B",
        SHOWCASE_HTML.len(),
        SHOWCASE_CSS.len(),
        bytes_total
    );
    println!(
        "cold_navigation_ms: {nav_ms:.2} (local HTTP HTML+CSS + parse + style + layout + paint)"
    );
    println!(
        "cpu_composite_raster_ms: {cpu_ms:.2} ({}x{}, raster_ops={})",
        frame.physical_width, frame.physical_height, cpu_stats.raster_ops
    );
    println!("doc_scroll_avg_ms: {scroll_avg_ms:.3} (relayouts={scroll_relayouts}, restyles={scroll_restyles}, iters={scroll_iters})");
    println!("resize_layout_paint_avg_ms: {resize_avg_ms:.2} (iters={resize_iters})");
    println!("full_restyle_layout_paint_avg_ms: {full_avg_ms:.2} (iters={restyle_iters})");
    println!(
        "idle_frame_skipped: {skipped} (total_idle_skips={})",
        diag.idle_skips
    );
    println!(
        "display_list: items={} bytes={}B | boxes={} fragments={} | box_arena={}B frag_arena={}B",
        frame.display_list.len(),
        frame.display_list.memory_bytes(),
        lo.box_tree.node_count(),
        lo.fragment_tree.node_count(),
        lo.box_tree.memory_bytes(),
        lo.fragment_tree.memory_bytes()
    );
    println!(
        "scheduler: rendered={} composite_only={} paint_only={} layout={} full_restyle={}",
        diag.frames_rendered,
        diag.composite_only_frames,
        diag.paint_only_frames,
        diag.layout_frames,
        diag.full_restyle_frames
    );

    stop.store(true, Ordering::Release);
}
