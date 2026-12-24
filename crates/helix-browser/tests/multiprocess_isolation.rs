//! Live out-of-process integration test spawning real `helix.exe renderer-worker` inside a
//! Windows Job Object sandbox, verifying distinct OS PID, HTML/JS execution over `helix-ipc`,
//! `BrokerCapabilityGate` blocking `file://`, real OS kill (crash), and `recover()`.

use helix_core::SecurityOrigin;
use helix_ipc::{BrokerCapabilityGate, IpcError, IpcLimits, RendererToBrowser};
use helix_sandbox::{RendererProcessHost, SandboxConfig};
use helix_security::{CspPolicySet, RendererCapabilities};

#[test]
fn out_of_process_sandboxed_renderer_executes_and_recovers_from_crash() {
    let exe = env!("CARGO_BIN_EXE_helix");
    let origin = SecurityOrigin::tuple("https", "app.example", None).unwrap();
    let caps = RendererCapabilities::web_renderer(origin.clone());
    let cfg = SandboxConfig::web_renderer(caps.clone());

    let mut host = RendererProcessHost::spawn(exe.as_ref(), cfg).expect("spawn renderer-worker");
    let pid1 = host.worker_pid;
    assert_ne!(pid1, 0);
    assert_ne!(pid1, std::process::id());
    assert!(!host.enforcement.appcontainer_active); // honest flag

    #[cfg(windows)]
    {
        assert!(host.enforcement.job_object_active);
        assert!(host.enforcement.child_process_blocked);
        assert!(host.enforcement.memory_limit_enforced);
        assert!(host
            .memory_snapshot()
            .is_some_and(|m| m.working_set_bytes > 0));
    }

    host.ping().expect("ping");

    let parsed = host
        .init_document(
            7,
            String::from("https://app.example/"),
            origin.serialize(),
            String::from("<!doctype html><html><head><title>Isolated</title></head><body><p id='x'>42</p></body></html>"),
            vec![String::from("script-src 'self'")],
            vec![],
        )
        .expect("init doc");
    assert!(matches!(
        parsed,
        RendererToBrowser::DocumentParsed {
            nav_id: 7,
            ref title,
            csp_violations: 1,
            ..
        } if title == "Isolated"
    ));

    let eval = host
        .eval_js(
            7,
            String::from("document.getElementById('x').textContent"),
            String::from("test.js"),
        )
        .expect("eval js");
    assert!(matches!(
        eval,
        RendererToBrowser::EvalResult {
            ok: true,
            ref value_text,
            ..
        } if value_text.contains("42")
    ));

    // CSP blocked eval() inside isolated worker.
    let eval_blocked = host
        .eval_js(7, String::from("eval('1+1')"), String::from("csp-eval.js"))
        .expect("eval blocked reply");
    assert!(matches!(
        eval_blocked,
        RendererToBrowser::EvalResult { ok: false, .. }
    ));

    // BrokerCapabilityGate rejects unauthorized file:// fetch.
    let mut csp = CspPolicySet::new();
    csp.add_header("connect-src 'self'", false);
    let gate = BrokerCapabilityGate {
        capabilities: caps,
        active_nav_id: 7,
        csp,
        limits: IpcLimits::default(),
    };
    assert!(gate
        .validate_fetch_request(7, "file:///C:/Windows/win.ini", &[], 0)
        .is_err());

    // Simulate real OS crash and verify Broker survives + recovers cleanly!
    host.force_terminate();
    assert!(matches!(host.ping(), Err(IpcError::PeerDisconnected)));
    let pid2 = host.recover().expect("recover crashed worker");
    assert_eq!(host.recovery_count, 1);
    assert_ne!(pid2, 0);
    host.ping().expect("ping recovered worker");
    host.shutdown();
}
