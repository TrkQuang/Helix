//! Reproducible Phase 10 DOM–JS & Web API release microbenchmarks (17 categories + safe memory metrics).
//!
//! Run with:
//! `cargo run --release -p helix-js-runtime --example dom_js_bench`

use std::cell::RefCell;
use std::mem::size_of;
use std::rc::Rc;
use std::time::Instant;

use helix_core::OriginGenerator;
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_html::parse_into_sink;
use helix_js::JsRuntimeLimits;
use helix_js_runtime::{DocumentJsRuntime, DomHostState};
use helix_network::{CancellationSource, HelixUrl};

fn make_rt() -> DocumentJsRuntime {
    let mut html = String::from("<!doctype html><html><head><style>");
    html.push_str(".item{color:#112233;background-color:#eeeeee;padding:4px}.active{background-color:#c84b31}");
    html.push_str("</style></head><body><div id='root'>");
    for i in 0..100 {
        use std::fmt::Write;
        let _ = write!(html, "<div id='n{i}' class='item'>item {i}</div>");
    }
    html.push_str("</div><div id='stage'></div></body></html>");

    let doc = parse_into_sink(&html, Document::new(), helix_html::ParseOptions::default()).document;
    let mut gen = OriginGenerator::new();
    let url = HelixUrl::parse("http://bench.test/index.html").expect("url");
    let origin = url.origin(&mut gen);
    let cancel = CancellationSource::new();
    let rt = DocumentJsRuntime::with_document(
        1,
        Rc::new(RefCell::new(doc)),
        url,
        origin,
        cancel.token(),
        JsRuntimeLimits::default(),
    )
    .expect("DocumentJsRuntime");
    let sheet = Stylesheet::parse(".item{color:#112233;background-color:#eeeeee;padding:4px}.active{background-color:#c84b31}");
    rt.set_author_stylesheets(vec![sheet]);
    rt
}

fn bench(rt: &mut DocumentJsRuntime, label: &str, iters: usize, script: &str) {
    let start = Instant::now();
    let _ = rt
        .eval_script(script, label)
        .unwrap_or_else(|e| panic!("bench {label} failed: {e}"));
    let _ = rt.perform_microtask_checkpoint();
    let elapsed = start.elapsed();
    let per_op_us = elapsed.as_secs_f64() * 1_000_000.0 / (iters as f64);
    println!(
        "{label:<34} total={:>8.3} ms  ({iters:>5} iters, {:>7.2} us/op)",
        elapsed.as_secs_f64() * 1000.0,
        per_op_us
    );
}

fn main() {
    println!("=== Helix Engine Phase 10 DOM–JS Microbenchmarks (release) ===");
    let mut rt = make_rt();
    let mem_idle = rt.memory_usage();

    bench(
        &mut rt,
        "1. wrapper_creation",
        200,
        "for (var i = 0; i < 200; i++) { document.createElement('span'); }",
    );
    bench(
        &mut rt,
        "2. wrapper_identity_cache_hit",
        500,
        "for (var i = 0; i < 500; i++) { var _ = document.body; }",
    );
    bench(
        &mut rt,
        "3. getElementById",
        500,
        "for (var i = 0; i < 500; i++) { document.getElementById('n' + (i % 100)); }",
    );
    bench(
        &mut rt,
        "4. querySelector",
        200,
        "for (var i = 0; i < 200; i++) { document.querySelector('#root .item'); }",
    );
    bench(
        &mut rt,
        "5. querySelectorAll",
        100,
        "for (var i = 0; i < 100; i++) { document.querySelectorAll('.item'); }",
    );
    bench(&mut rt, "6. createElement+appendChild", 200, "var st = document.getElementById('stage'); for (var i = 0; i < 200; i++) { st.appendChild(document.createElement('p')); }");
    bench(&mut rt, "7. removeChild", 200, "var st = document.getElementById('stage'); while (st.firstChild) { st.removeChild(st.firstChild); }");
    bench(&mut rt, "8. setAttribute", 500, "var r = document.getElementById('root'); for (var i = 0; i < 500; i++) { r.setAttribute('data-i', String(i)); }");
    bench(&mut rt, "9. classList.add+remove", 500, "var r = document.getElementById('n0'); for (var i = 0; i < 500; i++) { r.classList.add('active'); r.classList.remove('active'); }");
    bench(&mut rt, "10. innerHTML_parse_replace", 50, "var st = document.getElementById('stage'); for (var i = 0; i < 50; i++) { st.innerHTML = '<div><span>a</span><b>b</b></div>'; }");
    bench(&mut rt, "11. dispatchEvent_bubble_chain", 300, "var c = 0; var r = document.getElementById('root'); var n = document.getElementById('n0'); r.addEventListener('ping', function(){ c++; }); for (var i = 0; i < 300; i++) { n.dispatchEvent(new Event('ping', { bubbles: true })); }");
    bench(&mut rt, "12. element.style.setProperty", 300, "var n = document.getElementById('n0'); for (var i = 0; i < 300; i++) { n.style.setProperty('color', i % 2 ? '#111111' : '#222222'); }");
    bench(&mut rt, "13. getComputedStyle_cached", 200, "var n = document.getElementById('n0'); for (var i = 0; i < 200; i++) { window.getComputedStyle(n).getPropertyValue('color'); }");
    bench(
        &mut rt,
        "14. setTimeout_schedule_and_fire",
        100,
        "for (var i = 0; i < 100; i++) { setTimeout(function(){}, 0); }",
    );
    let t_fire = Instant::now();
    let fired = rt.poll_due_timers(Instant::now() + std::time::Duration::from_millis(5));
    println!(
        "    (timers fired={fired} in {:.3} ms)",
        t_fire.elapsed().as_secs_f64() * 1000.0
    );
    bench(&mut rt, "15. MutationObserver_delivery", 100, "var st = document.getElementById('stage'); var obs = new MutationObserver(function(){}); obs.observe(st, { attributes: true }); for (var i = 0; i < 100; i++) { st.setAttribute('data-m', String(i)); }");
    bench(&mut rt, "16. fetch_Headers_Request_init", 200, "for (var i = 0; i < 200; i++) { var h = new Headers({ 'Content-Type': 'application/json', 'X-Test': String(i) }); new Request('/api', { method: 'POST', headers: h, body: '{}' }); }");

    let t_cycle = Instant::now();
    for _ in 0..20 {
        let mut r = make_rt();
        let _ = r.eval_script("document.body.querySelector('.item').textContent", "cycle");
        r.dispose();
    }
    let cycle_ms = t_cycle.elapsed().as_secs_f64() * 1000.0;
    println!(
        "{:<34} total={:>8.3} ms  (   20 iters, {:>7.2} us/op)",
        "17. document_create_dispose",
        cycle_ms,
        cycle_ms * 1000.0 / 20.0
    );

    let mem_after = rt.memory_usage();
    println!("\n=== Memory & Struct Footprint (safe telemetry, zero unsafe) ===");
    println!(
        "QuickJS memory_used idle : {} bytes",
        mem_idle.memory_used_size
    );
    println!(
        "QuickJS memory_used after: {} bytes",
        mem_after.memory_used_size
    );
    println!("QuickJS malloc_size after: {} bytes", mem_after.malloc_size);
    println!("QuickJS objects after    : {}", mem_after.obj_count);
    println!("QuickJS strings after    : {}", mem_after.str_count);
    println!(
        "size_of::<DomHostState>(): {} bytes",
        size_of::<DomHostState>()
    );
    println!(
        "size_of::<DocumentJsRuntime>(): {} bytes",
        size_of::<DocumentJsRuntime>()
    );
}
