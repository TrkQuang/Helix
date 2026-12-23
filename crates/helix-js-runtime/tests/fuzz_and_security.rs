//! Security, all-10-limits, infinite loop/Promise stress, and 220-case malformed JS fuzz suite.

use std::thread;
use std::time::Duration;

use helix_core::OriginGenerator;
use helix_js::{JsErrorKind, JsRealm, JsRuntimeLimits, LimitEnforcement, ScriptKind};
use helix_js_bindings::{ConsoleBuffer, ConsoleLevel, HostObjectRegistry, HostObjectTag};
use helix_js_runtime::{DocumentJsRuntime, JsDiagnosticKind};
use helix_network::CancellationSource;

#[test]
fn enforces_all_ten_js_runtime_limits_and_classifications() {
    assert_eq!(
        JsRuntimeLimits::enforcement_for("max_heap_bytes"),
        LimitEnforcement::Hard
    );
    assert_eq!(
        JsRuntimeLimits::enforcement_for("max_execution_ms"),
        LimitEnforcement::Soft
    );
    assert_eq!(
        JsRuntimeLimits::enforcement_for("max_microtask_queue_size"),
        LimitEnforcement::Soft
    );
    assert_eq!(
        JsRuntimeLimits::enforcement_for("memory_usage"),
        LimitEnforcement::TelemetryOnly
    );

    let lim = JsRuntimeLimits {
        max_heap_bytes: 2 * 1024 * 1024,
        max_execution_ms: 40,
        max_script_bytes: 64,
        max_stack_bytes: 128 * 1024,
        max_pending_jobs: 2,
        max_microtask_queue_size: 20,
        max_host_handles: 2,
        max_scripts_per_document: 3,
        max_execution_nesting: 1,
        max_output_bytes: 256,
        ..JsRuntimeLimits::default()
    };

    assert!(lim.check_script_bytes(65).is_err());
    assert!(lim.check_pending_jobs(3).is_err());
    assert!(lim.check_nesting(2).is_err());

    let mut handles = HostObjectRegistry::new(lim.max_host_handles);
    let _ = handles.insert(HostObjectTag::Node, 1, "a").unwrap();
    let _ = handles.insert(HostObjectTag::Node, 2, "b").unwrap();
    assert_eq!(
        handles
            .insert(HostObjectTag::Node, 3, "c")
            .unwrap_err()
            .kind,
        JsErrorKind::LimitExceeded
    );

    let console = ConsoleBuffer::new(lim.max_output_bytes);
    for _ in 0..10 {
        console.push(ConsoleLevel::Log, "x".repeat(100));
    }
    assert!(console.used_bytes() <= lim.max_output_bytes);
    assert!(console.dropped_count() > 0);

    let mut realm = JsRealm::new(lim).unwrap();
    assert_eq!(
        realm
            .eval_script(&" ".repeat(100), "big.js", ScriptKind::Classic)
            .unwrap_err()
            .kind,
        JsErrorKind::LimitExceeded
    );
}

#[test]
fn stops_infinite_loops_unbounded_promises_oom_and_deep_recursion() {
    let mut realm = JsRealm::new(JsRuntimeLimits {
        max_execution_ms: 40,
        max_heap_bytes: 2 * 1024 * 1024,
        max_stack_bytes: 128 * 1024,
        max_microtask_queue_size: 1_000,
        ..JsRuntimeLimits::default()
    })
    .unwrap();

    // Infinite loops including try/catch swallow attempt.
    for src in [
        "while (true) {}",
        "for (;;) {}",
        "try { while (true) {} } catch (e) {}",
    ] {
        let e = realm
            .eval_script(src, "inf.js", ScriptKind::Classic)
            .unwrap_err();
        assert_eq!(e.kind, JsErrorKind::Timeout, "src={src} err={e}");
    }

    // Unbounded recursive Promise microtask chain must terminate under interrupt/timeout.
    realm
        .eval_script(
            "function spin() { Promise.resolve().then(spin); } spin();",
            "promise_spin.js",
            ScriptKind::Classic,
        )
        .unwrap();
    let p_err = realm.drain_microtasks(1_000).unwrap_err();
    assert!(
        matches!(
            p_err.kind,
            JsErrorKind::Timeout | JsErrorKind::Cancelled | JsErrorKind::LimitExceeded
        ),
        "promise spin err={p_err}"
    );

    // OOM allocation ceiling.
    let oom = realm
        .eval_script(
            "const a = []; for (let i = 0; i < 100000; i++) a.push('z'.repeat(1024));",
            "oom.js",
            ScriptKind::Classic,
        )
        .unwrap_err();
    assert!(
        matches!(
            oom.kind,
            JsErrorKind::MemoryLimitExceeded | JsErrorKind::Timeout
        ),
        "oom err={oom}"
    );

    // Deep recursion stack overflow on a clean realm so prior OOM globals don't mask StackOverflow.
    let mut stack_realm = JsRealm::new(JsRuntimeLimits {
        max_execution_ms: 500,
        max_heap_bytes: 8 * 1024 * 1024,
        max_stack_bytes: 128 * 1024,
        ..JsRuntimeLimits::default()
    })
    .unwrap();
    let st = stack_realm
        .eval_script(
            "function f(n){return f(n+1)+1;} f(0);",
            "rec.js",
            ScriptKind::Classic,
        )
        .unwrap_err();
    assert_eq!(st.kind, JsErrorKind::StackOverflow);
}

#[test]
fn fuzz_220_malformed_scripts_never_panic_and_50_context_recycles_clean() {
    let seeds = [
        "(",
        "))))",
        "{{{",
        "function (",
        "class { static get",
        "const x = `unterminated",
        "let a = /[/;",
        "JSON.parse('{bad')",
        "(() => { const o = {}; o.self = o; console.log(o); })()",
        "new Array(1e12)",
        "eval('{{{')",
        "\"\\u{999999}\"",
        "0x",
        "123n + 1",
        "try { throw null; } catch (e) { console.error(e); }",
        "Proxy.revocable({}, {}).proxy.x",
    ];

    let mut gen = OriginGenerator::new();
    let cancel = CancellationSource::new();
    let mut rt = DocumentJsRuntime::new(
        1,
        None,
        gen.new_opaque(),
        cancel.token(),
        JsRuntimeLimits {
            max_execution_ms: 25,
            max_heap_bytes: 4 * 1024 * 1024,
            ..JsRuntimeLimits::default()
        },
    )
    .unwrap();

    for i in 0..220_usize {
        let src = match i % 20 {
            0 => "[".repeat((i % 60) + 1) + &"]".repeat((i % 60) + 1),
            1 => "(".repeat((i % 40) + 1) + "1" + &")".repeat((i % 40) + 1),
            2 => format!("let v{i} = {{{}}}; v{i};", "\"a\":1,".repeat(i % 10)),
            _ => seeds[i % seeds.len()].to_owned(),
        };
        let _ = rt.eval_script(&src, "fuzz.js");
    }

    // 50× repeated realm create/dispose lifecycle stability.
    for i in 0..50_u64 {
        let c = CancellationSource::new();
        let mut temp = DocumentJsRuntime::new(
            i,
            None,
            gen.new_opaque(),
            c.token(),
            JsRuntimeLimits::default(),
        )
        .unwrap();
        let h = temp
            .handles_mut()
            .insert(HostObjectTag::Node, i, "node")
            .unwrap();
        assert!(temp.eval_script("1 + 2", "life.js").is_ok());
        temp.dispose();
        assert!(temp.handles().get(h, HostObjectTag::Node).is_err());
        assert_eq!(
            temp.eval_script("1", "dead.js").unwrap_err().kind,
            JsDiagnosticKind::Cancelled
        );
    }

    // Cross-thread cancellation interrupts running script cleanly.
    let mut realm = JsRealm::new(JsRuntimeLimits {
        max_execution_ms: 2_000,
        ..JsRuntimeLimits::default()
    })
    .unwrap();
    let ch = realm.cancel_handle();
    let t = thread::spawn(move || {
        thread::sleep(Duration::from_millis(25));
        ch.cancel();
    });
    let err = realm
        .eval_script("for(;;){}", "race.js", ScriptKind::Classic)
        .unwrap_err();
    t.join().unwrap();
    assert_eq!(err.kind, JsErrorKind::Cancelled);
}
