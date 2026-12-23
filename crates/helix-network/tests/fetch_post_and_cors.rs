//! Milestone 9 tests for `helix-network`: `POST` body/headers, forbidden header rejection,
//! `validate_js_fetch_request`, and explicit CORS `Access-Control-Allow-Origin` enforcement.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use helix_core::OriginGenerator;
use helix_network::{
    build_default_tls_config, http_fetch_with_options, is_forbidden_request_header,
    validate_js_fetch_cors_response, validate_js_fetch_request, CancellationSource, HelixUrl,
    HttpHeader, HttpMethod, NetworkLimits, SchemePolicy,
};

fn read_http_body(s: &mut std::net::TcpStream) -> String {
    let mut raw = Vec::new();
    let mut buf = [0_u8; 4096];
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        if n == 0 {
            return String::new();
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(hdr_end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&raw[..hdr_end]);
            let content_len = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    if k.eq_ignore_ascii_case("content-length") {
                        v.trim().parse::<usize>().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or(0);
            let body_start = hdr_end + 4;
            if raw.len() >= body_start + content_len {
                return String::from_utf8_lossy(&raw[body_start..body_start + content_len])
                    .into_owned();
            }
        }
    }
}

#[test]
fn post_echo_and_forbidden_headers_and_cors_gate() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let url = HelixUrl::parse(&format!("http://127.0.0.1:{port}/echo")).unwrap();

    thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let body_part = read_http_body(&mut s);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body_part.len(),
                body_part
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    let tls = build_default_tls_config().unwrap();
    let policy = SchemePolicy::browser_default();
    let cancel = CancellationSource::new();
    let resp = http_fetch_with_options(
        &url,
        HttpMethod::Post,
        &[HttpHeader {
            name: String::from("content-type"),
            value: String::from("application/json"),
        }],
        Some(br#"{"hello":"helix"}"#),
        Some("http://127.0.0.1"),
        1024 * 1024,
        NetworkLimits::default(),
        &policy,
        &tls,
        &cancel.token(),
    )
    .expect("post");
    assert_eq!(resp.status, 200);
    assert_eq!(resp.text_lossy(), r#"{"hello":"helix"}"#);

    assert!(is_forbidden_request_header("Cookie"));
    assert!(is_forbidden_request_header("Host"));
    assert!(is_forbidden_request_header("Sec-Fetch-Site"));
    assert!(!is_forbidden_request_header("Content-Type"));

    assert!(http_fetch_with_options(
        &url,
        HttpMethod::Get,
        &[HttpHeader {
            name: String::from("Cookie"),
            value: String::from("a=b"),
        }],
        None,
        None,
        1024,
        NetworkLimits::default(),
        &policy,
        &tls,
        &cancel.token(),
    )
    .is_err());

    let mut gen = OriginGenerator::new();
    let doc_url = HelixUrl::parse("http://a.test/page").unwrap();
    let file_url = HelixUrl::parse("file:///C:/secret.txt").unwrap();
    assert!(validate_js_fetch_request(&doc_url, &file_url, &policy).is_err());

    let o_a = doc_url.origin(&mut gen);
    let o_b = HelixUrl::parse("http://b.test/api")
        .unwrap()
        .origin(&mut gen);
    assert!(validate_js_fetch_cors_response(&o_a, &o_a, &[]).is_ok());
    assert!(validate_js_fetch_cors_response(&o_a, &o_b, &[]).is_err());
    assert!(validate_js_fetch_cors_response(
        &o_a,
        &o_b,
        &[HttpHeader {
            name: String::from("access-control-allow-origin"),
            value: String::from("http://a.test"),
        }]
    )
    .is_ok());
    assert!(validate_js_fetch_cors_response(
        &o_a,
        &o_b,
        &[HttpHeader {
            name: String::from("access-control-allow-origin"),
            value: String::from("http://other.test"),
        }]
    )
    .is_err());
}
