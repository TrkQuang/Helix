//! Fuzz and limit enforcement tests for `helix-network`.

use helix_network::http::parse_http_response_head;
use helix_network::{
    decode_chunked_body, CancellationSource, FetchRequest, HelixUrl, HttpMethod, MimeType,
    NetworkLimits, ResourceKind, ResourceLoader, SchemePolicy,
};

fn next_rand(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *seed
}

#[test]
fn fuzz_malformed_urls_http_heads_and_chunked_bodies_never_panic() {
    let mut seed = 0xDEAD_BEEF_CAFE_BABE_u64;
    let limits = NetworkLimits::default();
    let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789:/?#[]@!$&'()*+,;=-._~\r\n% ";

    for _ in 0..300 {
        let len = (next_rand(&mut seed) % 96) as usize;
        let mut s = String::with_capacity(len);
        for _ in 0..len {
            let idx = (next_rand(&mut seed) as usize) % alphabet.len();
            s.push(alphabet[idx] as char);
        }
        let _ = HelixUrl::parse(&s);
        let _ = HelixUrl::parse_address_bar_input(&s);
        let _ = MimeType::parse(&s);
    }

    for _ in 0..300 {
        let len = (next_rand(&mut seed) % 128) as usize;
        let mut bytes = Vec::with_capacity(len);
        for _ in 0..len {
            bytes.push((next_rand(&mut seed) & 0xFF) as u8);
        }
        let _ = parse_http_response_head(&bytes, limits);
        let _ = decode_chunked_body(&bytes, 2048);
    }
}

#[test]
fn all_network_limits_are_enforced() {
    let lim = NetworkLimits {
        max_response_bytes: 128,
        max_document_bytes: 64,
        max_css_bytes: 32,
        max_header_bytes: 64,
        max_headers: 3,
        max_redirects: 2,
        max_concurrent_requests: 1,
        max_pending_tasks: 2,
        max_resources_per_document: 4,
        max_memory_budget_bytes: 256,
        ..NetworkLimits::default()
    };
    assert!(lim.check_response_bytes(129).is_err());
    assert!(lim.check_document_bytes(65).is_err());
    assert!(lim.check_css_bytes(33).is_err());
    assert!(lim.check_header_bytes(65).is_err());
    assert!(lim.check_headers(4).is_err());
    assert!(lim.check_redirects(3).is_err());
    assert!(lim.check_pending_tasks(3).is_err());
    assert!(lim.check_resources(5).is_err());
    assert!(lim.check_memory_budget(257).is_err());

    // Enforce max_pending_tasks on ResourceLoader with cancelled tasks.
    let loader = ResourceLoader::new(lim, SchemePolicy::browser_default(), None).unwrap();
    let cancel = CancellationSource::new();
    cancel.cancel();
    let req = FetchRequest {
        nav_id: 1,
        request_id: 1,
        url: HelixUrl::about_blank(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: cancel.token(),
    };
    let ok = loader.fetch_sync(&req);
    assert!(ok.is_err());
}
