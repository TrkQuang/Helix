//! Release benchmarks for Helix Phase 9 JavaScript engine & runtime (`helix-js` / `helix-js-runtime`).

use std::fmt::Write;
use std::time::Instant;

use helix_core::OriginGenerator;
use helix_js::{JsRealm, JsRuntimeLimits, JsValue, ScriptKind};
use helix_js_bindings::{
    ConsoleBuffer, HostEnvironmentInstaller, HostObjectRegistry, MinimalHostEnv,
};
use helix_js_runtime::DocumentJsRuntime;
use helix_network::CancellationSource;

fn measure_avg_us<F: FnMut()>(iters: usize, mut f: F) -> f64 {
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    start.elapsed().as_secs_f64() * 1_000_000.0 / (iters as f64)
}

#[allow(clippy::too_many_lines)]
fn main() {
    println!("=== Helix Engine Phase 9 JS Release Benchmarks ===");
    println!("Engine: QuickJS-NG (rquickjs 0.15.0, no rust-alloc)");
    println!("Profile: release | OS: {}", std::env::consts::OS);
    println!();

    let limits = JsRuntimeLimits::default();

    // 1. Engine initialization (cold runtime + context)
    let init_us = measure_avg_us(20, || {
        let mut r = JsRealm::new(limits).expect("realm init");
        r.dispose();
    });
    println!("01_engine_init_avg_us          : {init_us:.2}");

    let mut realm = JsRealm::new(limits).expect("realm");
    let mut handles = HostObjectRegistry::new(limits.max_host_handles);
    let console = ConsoleBuffer::new(limits.max_output_bytes);
    MinimalHostEnv
        .install(&realm, &mut handles, &console)
        .expect("host env");
    let idle_mem = realm.memory_usage();
    println!(
        "idle_js_heap_bytes             : {} (malloc={}, objs={}, strs={})",
        idle_mem.memory_used_size, idle_mem.malloc_size, idle_mem.obj_count, idle_mem.str_count
    );

    // 2. First script execution
    let t0 = Instant::now();
    let _ = realm
        .eval_script("1 + 2 * 3", "first.js", ScriptKind::Classic)
        .expect("first script");
    let first_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
    println!("02_first_script_us             : {first_us:.2}");

    // 3. Repeated short script execution
    let short_us = measure_avg_us(500, || {
        let _ = realm
            .eval_script("((a, b) => a + b)(19, 23)", "short.js", ScriptKind::Classic)
            .expect("short");
    });
    println!("03_repeated_short_script_us    : {short_us:.2}");

    // 4. Larger script execution (~3 KB generated)
    let mut long_src = String::new();
    for i in 0..120 {
        let _ = writeln!(long_src, "var _v{i} = {i} * 3 + ({i} % 7);");
    }
    long_src.push_str("_v119;");
    let long_us = measure_avg_us(50, || {
        let _ = realm
            .eval_script(&long_src, "long.js", ScriptKind::Classic)
            .expect("long");
    });
    println!(
        "04_long_script_3kb_us          : {long_us:.2} ({} bytes)",
        long_src.len()
    );

    // 5. Compilation / syntax check latency
    let compile_us = measure_avg_us(100, || {
        realm
            .check_syntax(&long_src, "syntax.js")
            .expect("syntax ok");
    });
    println!("05_compile_syntax_check_us     : {compile_us:.2}");

    // 6. Rust <-> JS host function call overhead
    realm
        .register_host_fn(
            "hostAdd",
            Box::new(|args| {
                let a = match args.first() {
                    Some(JsValue::Int(i)) => *i,
                    _ => 0,
                };
                let b = match args.get(1) {
                    Some(JsValue::Int(i)) => *i,
                    _ => 0,
                };
                Ok(JsValue::Int(a + b))
            }),
        )
        .expect("reg");
    let host_t = Instant::now();
    let _ = realm
        .eval_script(
            "let _s = 0; for (let i = 0; i < 10000; i++) { _s = hostAdd(_s, 1); } _s;",
            "host_calls.js",
            ScriptKind::Classic,
        )
        .expect("host calls");
    let host_ms = host_t.elapsed().as_secs_f64() * 1_000.0;
    println!(
        "06_host_fn_10k_calls_ms        : {host_ms:.2} ({:.2} us/call)",
        host_ms * 1000.0 / 10_000.0
    );

    // 7. Object allocation (5,000 objects)
    let alloc_t = Instant::now();
    let _ = realm
        .eval_script(
            "globalThis._objs = []; for (let i = 0; i < 5000; i++) { _objs.push({ id: i, name: 'n' + i }); } _objs.length;",
            "alloc.js",
            ScriptKind::Classic,
        )
        .expect("alloc");
    let alloc_ms = alloc_t.elapsed().as_secs_f64() * 1_000.0;
    let peak_mem = realm.memory_usage();
    println!(
        "07_alloc_5k_objects_ms         : {alloc_ms:.2} (heap={} B, objs={})",
        peak_mem.memory_used_size, peak_mem.obj_count
    );

    // 8. Garbage collection
    let _ = realm
        .eval_script("globalThis._objs = null;", "drop.js", ScriptKind::Classic)
        .expect("drop");
    let gc_t = Instant::now();
    realm.run_gc();
    let gc_us = gc_t.elapsed().as_secs_f64() * 1_000_000.0;
    let post_gc_mem = realm.memory_usage();
    println!(
        "08_gc_reclaim_us               : {gc_us:.2} (post_gc_heap={} B, objs={})",
        post_gc_mem.memory_used_size, post_gc_mem.obj_count
    );

    // 9 & 10. Promise & microtask throughput (2,000 resolved .then jobs)
    let p_t = Instant::now();
    let _ = realm
        .eval_script(
            "globalThis._pc = 0; for (let i = 0; i < 2000; i++) { Promise.resolve(i).then(v => { _pc += v; }); }",
            "promises.js",
            ScriptKind::Classic,
        )
        .expect("promises");
    let enqueue_ms = p_t.elapsed().as_secs_f64() * 1_000.0;
    let drain_t = Instant::now();
    let _ = realm.drain_microtasks(10_000).expect("drain");
    let drain_ms = drain_t.elapsed().as_secs_f64() * 1_000.0;
    println!("09_promise_enqueue_2k_ms       : {enqueue_ms:.2}");
    println!("10_microtask_drain_2k_ms       : {drain_ms:.2}");

    // 11 & 12. DocumentJsRuntime context create & dispose
    let mut gen = OriginGenerator::new();
    let mut create_total_us = 0.0_f64;
    let mut dispose_total_us = 0.0_f64;
    for i in 0..25_u64 {
        let cancel = CancellationSource::new();
        let tc = Instant::now();
        let mut doc_js = DocumentJsRuntime::new(i, None, gen.new_opaque(), cancel.token(), limits)
            .expect("doc js");
        create_total_us += tc.elapsed().as_secs_f64() * 1_000_000.0;
        let _ = doc_js.eval_script("const ok = 1 + 1; ok;", "nav.js");
        let td = Instant::now();
        doc_js.dispose();
        dispose_total_us += td.elapsed().as_secs_f64() * 1_000_000.0;
    }
    println!(
        "11_doc_context_create_avg_us   : {:.2}",
        create_total_us / 25.0
    );
    println!(
        "12_doc_context_dispose_avg_us  : {:.2}",
        dispose_total_us / 25.0
    );

    // 13. Repeated navigation memory delta (20 cycles)
    let before_nav = realm.memory_usage().memory_used_size;
    for i in 0..20_u64 {
        let cancel = CancellationSource::new();
        let mut doc_js =
            DocumentJsRuntime::new(100 + i, None, gen.new_opaque(), cancel.token(), limits)
                .expect("nav doc js");
        let _ = doc_js.eval_script(
            "var x = []; for (let k = 0; k < 200; k++) x.push({k});",
            "n.js",
        );
        doc_js.dispose();
    }
    let after_nav = realm.memory_usage().memory_used_size;
    println!(
        "13_repeated_nav_20x_heap_delta : {} bytes",
        after_nav - before_nav
    );
    println!(
        "14_size_of_summary             : JsValue={}B JsMemoryUsage={}B",
        std::mem::size_of::<JsValue>(),
        std::mem::size_of::<helix_js::JsMemoryUsage>()
    );
}
