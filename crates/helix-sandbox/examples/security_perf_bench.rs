//! Reproducible Phase 11 security, IPC, and real out-of-process sandboxed renderer benchmarks.
//!
//! Run in release mode after building `helix`:
//! `cargo build --release -p helix-browser; cargo run --release -p helix-sandbox --example security_perf_bench`

use std::path::Path;
use std::time::Instant;

use helix_core::SecurityOrigin;
use helix_ipc::{BrowserToRenderer, IpcLimits};
use helix_sandbox::{query_current_process_memory, RendererProcessHost, SandboxConfig};
use helix_security::{
    is_same_site, sha256_csp_hash, validate_cors_response, validate_preflight_response, CorsMode,
    CredentialsMode, CspPolicySet, PreflightCache, RendererCapabilities,
};

#[allow(clippy::too_many_lines)]
fn main() {
    println!("=== Helix Engine Phase 11 Security, IPC & Process Benchmarks (release) ===");
    let o_a = SecurityOrigin::tuple("https", "app.example.com", None).unwrap();
    let o_b = SecurityOrigin::tuple("https", "api.example.com", None).unwrap();
    let o_c = SecurityOrigin::tuple("https", "cdn.other.org", None).unwrap();

    // 1. Schemeful same-site
    let t0 = Instant::now();
    let mut hits = 0_usize;
    for _ in 0..10_000 {
        if is_same_site(&o_a, &o_b) && !is_same_site(&o_a, &o_c) {
            hits += 1;
        }
    }
    let dt = t0.elapsed();
    println!(
        "1. is_same_site (10k pairs)          : {:>7.3} ms ({:.2} us/op, hits={hits})",
        dt.as_secs_f64() * 1000.0,
        dt.as_secs_f64() * 1_000_000.0 / 10_000.0
    );

    // 2. CORS preflight + cache + response filtering
    let pf_hdrs = vec![
        (String::from("access-control-allow-origin"), o_a.serialize()),
        (
            String::from("access-control-allow-methods"),
            String::from("PUT"),
        ),
        (
            String::from("access-control-allow-headers"),
            String::from("x-token"),
        ),
        (String::from("access-control-max-age"), String::from("120")),
    ];
    let mut cache = PreflightCache::new(64);
    let t1 = Instant::now();
    for i in 0..5_000_usize {
        let req_h = [String::from("x-token")];
        if i == 0
            || !cache.is_authorized(
                "https://app.example.com",
                "https://api.example.com/x",
                "PUT",
                &req_h,
                CredentialsMode::SameOrigin,
            )
        {
            let age = validate_preflight_response(
                &o_a,
                "PUT",
                &req_h,
                CredentialsMode::SameOrigin,
                204,
                &pf_hdrs,
            )
            .unwrap();
            cache.insert(
                "https://app.example.com",
                "https://api.example.com/x",
                "PUT",
                &req_h,
                CredentialsMode::SameOrigin,
                age,
            );
        }
        let _ = validate_cors_response(
            &o_a,
            &o_b,
            CorsMode::Cors,
            CredentialsMode::SameOrigin,
            &pf_hdrs,
        );
    }
    let dt1 = t1.elapsed();
    println!(
        "2. CORS preflight+cache+filter (5k)  : {:>7.3} ms ({:.2} us/op)",
        dt1.as_secs_f64() * 1000.0,
        dt1.as_secs_f64() * 1_000_000.0 / 5_000.0
    );

    // 3. CSP parse + SHA-256 inline check
    let js = "window.__boot = true; console.log('ok');";
    let hash = sha256_csp_hash(js.as_bytes());
    let hdr = format!("default-src 'self'; script-src 'self' 'nonce-abc' 'sha256-{hash}'");
    let t2 = Instant::now();
    for _ in 0..2_000 {
        let mut set = CspPolicySet::new();
        set.add_header(&hdr, false);
        assert!(set.check_inline_script(js, None).allowed);
    }
    let dt2 = t2.elapsed();
    println!(
        "3. CSP parse + SHA-256 check (2k)    : {:>7.3} ms ({:.2} us/op)",
        dt2.as_secs_f64() * 1000.0,
        dt2.as_secs_f64() * 1_000_000.0 / 2_000.0
    );

    // 4. IPC encode/decode roundtrip (64 B, 4 KiB, 64 KiB)
    let lim = IpcLimits::default();
    for (label, size) in [("64B", 64_usize), ("4KiB", 4096), ("64KiB", 65536)] {
        let msg = BrowserToRenderer::InitDocument {
            corr_id: 1,
            nav_id: 1,
            url: String::from("https://app.example.com/"),
            origin_serialized: o_a.serialize(),
            html: "a".repeat(size),
            csp_headers: vec![hdr.clone()],
            csp_report_only_headers: vec![],
        };
        let t = Instant::now();
        for _ in 0..1_000 {
            let f = msg.encode_frame(lim).unwrap();
            let _ = BrowserToRenderer::decode_frame(&f, lim).unwrap();
        }
        let d = t.elapsed();
        println!(
            "4. IPC enc+dec {label:<5} (1k)           : {:>7.3} ms ({:.2} us/op)",
            d.as_secs_f64() * 1000.0,
            d.as_secs_f64() * 1_000_000.0 / 1_000.0
        );
    }

    // 5. Real out-of-process sandboxed helix.exe renderer-worker startup, IPC & OS RAM
    let broker_mem = query_current_process_memory();
    let candidate = Path::new("target/release/helix.exe");
    if candidate.exists() {
        let caps = RendererCapabilities::web_renderer(o_a.clone());
        let t_spawn = Instant::now();
        let mut host = RendererProcessHost::spawn(candidate, SandboxConfig::web_renderer(caps))
            .expect("spawn release renderer-worker");
        let spawn_ms = t_spawn.elapsed().as_secs_f64() * 1000.0;

        let t_ping = Instant::now();
        for _ in 0..100 {
            host.ping().unwrap();
        }
        let ping_us = t_ping.elapsed().as_secs_f64() * 1_000_000.0 / 100.0;

        let worker_idle_mem = host.memory_snapshot();
        let t_init = Instant::now();
        let _ = host
            .init_document(
                1,
                String::from("https://app.example.com/"),
                o_a.serialize(),
                String::from("<!doctype html><html><head><title>Bench</title></head><body><div id='x'>hi</div></body></html>"),
                vec![hdr],
                vec![],
            )
            .unwrap();
        let init_ms = t_init.elapsed().as_secs_f64() * 1000.0;

        let t_eval = Instant::now();
        let _ = host
            .eval_js(
                1,
                String::from("document.getElementById('x').textContent"),
                String::from("bench.js"),
            )
            .unwrap();
        let eval_ms = t_eval.elapsed().as_secs_f64() * 1000.0;
        let worker_active_mem = host.memory_snapshot();

        println!("\n=== Out-of-Process Sandboxed Worker (release) ===");
        println!("worker_pid                           : {}", host.worker_pid);
        println!(
            "worker_sandbox                       : {}",
            host.worker_sandbox_label
        );
        println!(
            "enforcement                          : {}",
            host.enforcement.summary
        );
        println!("worker_spawn+handshake_ms            : {spawn_ms:.2}");
        println!("ipc_ping_pong_avg_us (100x)          : {ping_us:.2}");
        println!("ipc_init_document_ms                 : {init_ms:.2}");
        println!("ipc_eval_js_ms                       : {eval_ms:.2}");
        if let Some(m) = broker_mem {
            println!(
                "broker_working_set_bytes             : {} ({:.2} MiB), private={} ({:.2} MiB)",
                m.working_set_bytes,
                m.working_set_bytes as f64 / (1024.0 * 1024.0),
                m.pagefile_usage_bytes,
                m.pagefile_usage_bytes as f64 / (1024.0 * 1024.0)
            );
        }
        if let Some(m) = worker_idle_mem {
            println!(
                "worker_idle_working_set_bytes        : {} ({:.2} MiB), private={} ({:.2} MiB)",
                m.working_set_bytes,
                m.working_set_bytes as f64 / (1024.0 * 1024.0),
                m.pagefile_usage_bytes,
                m.pagefile_usage_bytes as f64 / (1024.0 * 1024.0)
            );
        }
        if let Some(m) = worker_active_mem {
            println!(
                "worker_after_dom_js_working_set      : {} ({:.2} MiB), private={} ({:.2} MiB)",
                m.working_set_bytes,
                m.working_set_bytes as f64 / (1024.0 * 1024.0),
                m.pagefile_usage_bytes,
                m.pagefile_usage_bytes as f64 / (1024.0 * 1024.0)
            );
        }
        host.shutdown();
    } else {
        println!("Note: target/release/helix.exe not found; build it first to measure worker latency/RAM.");
    }
}
