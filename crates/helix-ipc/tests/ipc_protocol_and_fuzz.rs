//! Milestone 4 tests for `helix-ipc`: roundtrip of all variants, pre-allocation bounds
//! checks (`u32::MAX` length prefix), trailing/truncated/bad-magic rejection, 1,000 randomized
//! fuzz inputs, correlation tracking, and `BrokerCapabilityGate` enforcement.

use helix_core::SecurityOrigin;
use helix_ipc::{
    parse_frame_header, BrokerCapabilityGate, BrowserToRenderer, CorrelationTracker, IpcError,
    IpcLimits, RendererToBrowser, IPC_HEADER_BYTES, IPC_MAGIC, IPC_VERSION,
};
use helix_security::{CspPolicySet, RendererCapabilities};

#[test]
fn roundtrips_all_b2r_and_r2b_messages() {
    let lim = IpcLimits::default();
    let b2r = [
        BrowserToRenderer::Ping { corr_id: 1 },
        BrowserToRenderer::InitDocument {
            corr_id: 2,
            nav_id: 9,
            url: String::from("https://example.com/"),
            origin_serialized: String::from("https://example.com"),
            html: String::from("<!doctype html><html><body>hi</body></html>"),
            csp_headers: vec![String::from("default-src 'self'")],
            csp_report_only_headers: vec![],
        },
        BrowserToRenderer::EvalJs {
            corr_id: 3,
            nav_id: 9,
            source: String::from("1+2"),
            label: String::from("inline"),
        },
        BrowserToRenderer::NetworkFetchResponse {
            corr_id: 4,
            fetch_id: 7,
            ok: true,
            status: 200,
            status_text: String::from("OK"),
            headers: vec![(String::from("content-type"), String::from("text/plain"))],
            body: b"hello".to_vec(),
            error: String::new(),
        },
        BrowserToRenderer::Shutdown { corr_id: 5 },
    ];
    for m in &b2r {
        let frame = m.encode_frame(lim).expect("encode b2r");
        let decoded = BrowserToRenderer::decode_frame(&frame, lim).expect("decode b2r");
        assert_eq!(&decoded, m);
    }

    let r2b = [
        RendererToBrowser::Ready {
            pid: 1234,
            sandbox_level: String::from("job-object"),
        },
        RendererToBrowser::Pong { corr_id: 1 },
        RendererToBrowser::DocumentParsed {
            corr_id: 2,
            nav_id: 9,
            title: String::from("Demo"),
            node_count: 12,
            csp_violations: 1,
        },
        RendererToBrowser::EvalResult {
            corr_id: 3,
            nav_id: 9,
            ok: true,
            value_text: String::from("3"),
            error_text: String::new(),
        },
        RendererToBrowser::RequestNetworkFetch {
            corr_id: 4,
            nav_id: 9,
            fetch_id: 7,
            method: String::from("GET"),
            url: String::from("https://example.com/data"),
            headers: vec![(String::from("accept"), String::from("*/*"))],
            body: vec![],
        },
        RendererToBrowser::CspViolationReport {
            nav_id: 9,
            directive: String::from("script-src"),
            blocked_uri: String::from("inline"),
            report_only: false,
        },
        RendererToBrowser::Error {
            corr_id: 99,
            message: String::from("boom"),
        },
    ];
    for m in &r2b {
        let frame = m.encode_frame(lim).expect("encode r2b");
        let decoded = RendererToBrowser::decode_frame(&frame, lim).expect("decode r2b");
        assert_eq!(&decoded, m);
    }
}

#[test]
fn rejects_bad_magic_version_huge_length_trailing_and_fuzzes_1000_frames() {
    let lim = IpcLimits::default();
    let mut bad_magic = [0_u8; IPC_HEADER_BYTES];
    bad_magic[..4].copy_from_slice(b"NOPE");
    assert!(matches!(
        parse_frame_header(bad_magic, lim),
        Err(IpcError::InvalidMagic(_))
    ));

    let mut bad_ver = [0_u8; IPC_HEADER_BYTES];
    bad_ver[..4].copy_from_slice(&IPC_MAGIC);
    bad_ver[4..6].copy_from_slice(&99_u16.to_le_bytes());
    assert!(matches!(
        parse_frame_header(bad_ver, lim),
        Err(IpcError::UnsupportedVersion(99))
    ));

    // Malicious u32::MAX length must reject immediately without allocating!
    let mut huge = [0_u8; IPC_HEADER_BYTES];
    huge[..4].copy_from_slice(&IPC_MAGIC);
    huge[4..6].copy_from_slice(&IPC_VERSION.to_le_bytes());
    huge[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        parse_frame_header(huge, lim),
        Err(IpcError::LimitExceeded { .. })
    ));

    let mut with_trailing = BrowserToRenderer::Ping { corr_id: 1 }
        .encode_frame(lim)
        .unwrap();
    with_trailing.push(0xAA);
    assert!(matches!(
        BrowserToRenderer::decode_frame(&with_trailing, lim),
        Err(IpcError::TrailingBytes(1))
    ));

    // Deterministic 1,000-input fuzz sweep (zero panics permitted).
    let mut seed = 0x5eed_cafe_1234_5678_u64;
    let mut buf = Vec::with_capacity(64);
    for _ in 0..1000 {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        let len = (seed as usize) % 48;
        buf.clear();
        if seed & 1 == 0 {
            buf.extend_from_slice(&IPC_MAGIC);
            buf.extend_from_slice(&IPC_VERSION.to_le_bytes());
            buf.extend_from_slice(&(len as u32).to_le_bytes());
        }
        for _ in 0..len {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            buf.push((seed >> 33) as u8);
        }
        let _ = BrowserToRenderer::decode_frame(&buf, lim);
        let _ = RendererToBrowser::decode_frame(&buf, lim);
    }
}

#[test]
fn correlation_tracker_and_capability_gate_enforce_bounds() {
    let lim = IpcLimits {
        max_in_flight: 2,
        ..IpcLimits::default()
    };
    let mut tracker = CorrelationTracker::new(lim);
    let c1 = tracker.allocate().unwrap();
    let c2 = tracker.allocate().unwrap();
    assert!(tracker.allocate().is_err());
    assert!(tracker.complete(c1).is_ok());
    assert!(matches!(
        tracker.complete(c1),
        Err(IpcError::CorrelationMismatch(_))
    ));
    assert!(tracker.complete(c2).is_ok());

    let origin = SecurityOrigin::tuple("https", "app.example", None).unwrap();
    let mut csp = CspPolicySet::new();
    csp.add_header("connect-src 'self'", false);
    let gate = BrokerCapabilityGate {
        capabilities: RendererCapabilities::web_renderer(origin),
        active_nav_id: 42,
        csp,
        limits: lim,
    };
    assert!(gate
        .validate_fetch_request(42, "https://app.example/api", &[], 0)
        .is_ok());
    assert!(gate
        .validate_fetch_request(41, "https://app.example/api", &[], 0)
        .is_err());
    assert!(gate
        .validate_fetch_request(42, "file:///C:/Windows/win.ini", &[], 0)
        .is_err());
    assert!(gate
        .validate_fetch_request(42, "https://evil.example/steal", &[], 0)
        .is_err());
    assert!(gate
        .validate_fetch_request(
            42,
            "https://app.example/api",
            &[(String::from("Cookie"), String::from("a=b"))],
            0
        )
        .is_err());
}
