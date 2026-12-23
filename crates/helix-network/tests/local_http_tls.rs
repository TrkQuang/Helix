//! Integration tests for local HTTP/1.1 and `rustls` HTTPS verification.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use helix_network::{
    build_default_tls_config, build_tls_config_with_extra_roots, CancellationSource, FetchRequest,
    HelixUrl, HttpMethod, NetworkError, NetworkLimits, ResourceKind, ResourceLoader, SchemePolicy,
};
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

fn spawn_http_server<F>(max_conns: usize, handler: F) -> (String, thread::JoinHandle<()>)
where
    F: Fn(&str, &mut std::net::TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    let handle = thread::spawn(move || {
        for _ in 0..max_conns {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let h = Arc::clone(&handler);
            thread::spawn(move || {
                let mut buf = [0_u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                h(&req, &mut stream);
            });
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), handle)
}

fn req_path(req: &str) -> &str {
    req.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/")
}

#[test]
fn http_html_css_chunked_status_and_malformed() {
    let (base, _srv) = spawn_http_server(6, |req, s| {
        let resp = match req_path(req) {
            "/index.html" => {
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 16\r\n\r\n<h1>Helix!</h1>\n"
            }
            "/app.css" => {
                "HTTP/1.1 200 OK\r\nContent-Type: text/css\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nbody{\r\n10\r\nbackground:#fff}\r\n0\r\n\r\n"
            }
            "/missing" => {
                "HTTP/1.1 404 Not Found\r\nContent-Type: text/html\r\nContent-Length: 9\r\n\r\nnot found"
            }
            "/boom" => {
                "HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\n\r\nerror"
            }
            "/bad" => "GARBAGE_NOT_HTTP\r\n\r\n",
            _ => "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok",
        };
        let _ = s.write_all(resp.as_bytes());
        let _ = s.flush();
    });

    let loader = ResourceLoader::new(
        NetworkLimits::default(),
        SchemePolicy::browser_default(),
        None,
    )
    .unwrap();

    let html = loader
        .fetch_sync(&FetchRequest {
            nav_id: 1,
            request_id: 1,
            url: HelixUrl::parse(&format!("{base}/index.html")).unwrap(),
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: CancellationSource::new().token(),
        })
        .unwrap();
    assert_eq!(html.status, 200);
    assert!(html.content_type.as_ref().unwrap().is_html());
    assert_eq!(html.text_lossy(), "<h1>Helix!</h1>\n");

    let css = loader
        .fetch_sync(&FetchRequest {
            nav_id: 1,
            request_id: 2,
            url: HelixUrl::parse(&format!("{base}/app.css")).unwrap(),
            method: HttpMethod::Get,
            kind: ResourceKind::Stylesheet,
            cancel: CancellationSource::new().token(),
        })
        .unwrap();
    assert_eq!(css.status, 200);
    assert!(css.content_type.as_ref().unwrap().is_css());
    assert_eq!(css.text_lossy(), "body{background:#fff}");

    let nf = loader
        .fetch_sync(&FetchRequest {
            nav_id: 1,
            request_id: 3,
            url: HelixUrl::parse(&format!("{base}/missing")).unwrap(),
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: CancellationSource::new().token(),
        })
        .unwrap();
    assert_eq!(nf.status, 404);
    assert_eq!(nf.text_lossy(), "not found");

    let err500 = loader
        .fetch_sync(&FetchRequest {
            nav_id: 1,
            request_id: 4,
            url: HelixUrl::parse(&format!("{base}/boom")).unwrap(),
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: CancellationSource::new().token(),
        })
        .unwrap();
    assert_eq!(err500.status, 500);

    let bad = loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 5,
        url: HelixUrl::parse(&format!("{base}/bad")).unwrap(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(matches!(bad, Err(NetworkError::MalformedResponse(_))));
}

#[test]
fn http_redirects_loop_limit_and_security_block() {
    let (base, _srv) = spawn_http_server(12, |req, s| {
        let resp = match req_path(req) {
            "/r1" => "HTTP/1.1 302 Found\r\nLocation: /r2\r\nContent-Length: 0\r\n\r\n",
            "/r2" => "HTTP/1.1 301 Moved\r\nLocation: /final\r\nContent-Length: 0\r\n\r\n",
            "/final" => "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ndone",
            "/loop" => "HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\n\r\n",
            "/to-file" => {
                "HTTP/1.1 302 Found\r\nLocation: file:///C:/Windows/win.ini\r\nContent-Length: 0\r\n\r\n"
            }
            _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
        };
        let _ = s.write_all(resp.as_bytes());
    });

    let limits = NetworkLimits {
        max_redirects: 3,
        ..NetworkLimits::default()
    };
    let loader = ResourceLoader::new(limits, SchemePolicy::browser_default(), None).unwrap();

    let ok = loader
        .fetch_sync(&FetchRequest {
            nav_id: 1,
            request_id: 1,
            url: HelixUrl::parse(&format!("{base}/r1")).unwrap(),
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: CancellationSource::new().token(),
        })
        .unwrap();
    assert_eq!(ok.redirect_count, 2);
    assert_eq!(ok.text_lossy(), "done");
    assert!(ok.final_url.as_str().ends_with("/final"));

    let loop_err = loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 2,
        url: HelixUrl::parse(&format!("{base}/loop")).unwrap(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(matches!(loop_err, Err(NetworkError::LimitExceeded(_))));

    let sec_err = loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 3,
        url: HelixUrl::parse(&format!("{base}/to-file")).unwrap(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(matches!(sec_err, Err(NetworkError::SecurityBlocked(_))));
}

#[test]
fn http_oversized_timeout_cancel_and_concurrent_wakeup() {
    let (base, _srv) = spawn_http_server(8, |req, s| match req_path(req) {
        "/big" => {
            let body = vec![b'A'; 4096];
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(&body);
        }
        "/slow" => {
            thread::sleep(Duration::from_millis(800));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nslow");
        }
        p => {
            let body = format!("ok:{p}");
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = s.write_all(head.as_bytes());
            let _ = s.write_all(body.as_bytes());
        }
    });

    // Oversized limit
    let small_limits = NetworkLimits {
        max_document_bytes: 256,
        total_timeout: Duration::from_millis(350),
        read_timeout: Duration::from_millis(200),
        ..NetworkLimits::default()
    };
    let loader = ResourceLoader::new(small_limits, SchemePolicy::browser_default(), None).unwrap();
    let big = loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 1,
        url: HelixUrl::parse(&format!("{base}/big")).unwrap(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(matches!(big, Err(NetworkError::LimitExceeded(_))));

    // Timeout
    let slow = loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 2,
        url: HelixUrl::parse(&format!("{base}/slow")).unwrap(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(matches!(slow, Err(NetworkError::Timeout(_))));

    // Cooperative cancellation
    let wakes = Arc::new(AtomicUsize::new(0));
    let wakes_cb = Arc::clone(&wakes);
    let async_loader = ResourceLoader::new(
        NetworkLimits::default(),
        SchemePolicy::browser_default(),
        Some(Arc::new(move || {
            wakes_cb.fetch_add(1, Ordering::SeqCst);
        })),
    )
    .unwrap();

    let cancel_src = CancellationSource::new();
    async_loader
        .spawn_fetch(FetchRequest {
            nav_id: 10,
            request_id: 1,
            url: HelixUrl::parse(&format!("{base}/slow")).unwrap(),
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: cancel_src.token(),
        })
        .unwrap();
    thread::sleep(Duration::from_millis(40));
    cancel_src.cancel();
    let cancel_ev = async_loader
        .recv_event_timeout(Duration::from_secs(3))
        .expect("cancelled event");
    assert!(matches!(cancel_ev.result, Err(NetworkError::Cancelled)));

    // Concurrent fetches
    for i in 0..4_u64 {
        async_loader
            .spawn_fetch(FetchRequest {
                nav_id: 11,
                request_id: i,
                url: HelixUrl::parse(&format!("{base}/item-{i}")).unwrap(),
                method: HttpMethod::Get,
                kind: ResourceKind::Stylesheet,
                cancel: CancellationSource::new().token(),
            })
            .unwrap();
    }
    let mut got = 0_usize;
    for _ in 0..4 {
        let ev = async_loader
            .recv_event_timeout(Duration::from_secs(3))
            .expect("concurrent event");
        assert!(ev.result.is_ok());
        got += 1;
    }
    assert_eq!(got, 4);
    let wake_deadline = std::time::Instant::now() + Duration::from_secs(1);
    while wakes.load(Ordering::SeqCst) < 5 && std::time::Instant::now() < wake_deadline {
        thread::yield_now();
    }
    assert!(
        wakes.load(Ordering::SeqCst) >= 5,
        "wakes={}",
        wakes.load(Ordering::SeqCst)
    );
}

fn spawn_https_server(
    san: &str,
    max_conns: usize,
) -> (String, CertificateDer<'static>, thread::JoinHandle<()>) {
    let mut ca_params = CertificateParams::new(vec![]).unwrap();
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "Helix Test CA");
    let ca_key = KeyPair::generate().unwrap();
    let ca_cert = ca_params.self_signed(&ca_key).unwrap();
    let ca_der = ca_cert.der().clone();
    let issuer = Issuer::new(ca_params, ca_key);

    let leaf_params = CertificateParams::new(vec![san.to_owned()]).unwrap();
    let leaf_key = KeyPair::generate().unwrap();
    let leaf_cert = leaf_params.signed_by(&leaf_key, &issuer).unwrap();

    #[allow(deprecated)]
    let server_provider = Arc::new(rustls::crypto::ring::default_provider());
    let server_cfg = Arc::new(
        ServerConfig::builder_with_provider(server_provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![leaf_cert.der().clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
            )
            .unwrap(),
    );

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind tls port");
    let addr = listener.local_addr().unwrap();
    let handle = thread::spawn(move || {
        for _ in 0..max_conns {
            let Ok((tcp, _)) = listener.accept() else {
                break;
            };
            let cfg = Arc::clone(&server_cfg);
            thread::spawn(move || {
                let Ok(conn) = ServerConnection::new(cfg) else {
                    return;
                };
                let mut stream = StreamOwned::new(conn, tcp);
                let mut buf = [0_u8; 2048];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 10\r\n\r\n<p>TLS</p>",
                );
                let _ = stream.flush();
            });
        }
    });
    (format!("https://localhost:{}", addr.port()), ca_der, handle)
}

#[test]
fn https_verifies_ca_and_hostname_strictly() {
    let (url_str, ca_der, _srv) = spawn_https_server("localhost", 2);
    let url = HelixUrl::parse(&url_str).unwrap();

    // 1. Default Mozilla root store MUST reject the untrusted local test CA.
    let untrusted_loader = ResourceLoader::with_tls_config(
        NetworkLimits::default(),
        SchemePolicy::browser_default(),
        build_default_tls_config().unwrap(),
        None,
    );
    let untrusted_res = untrusted_loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 1,
        url: url.clone(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(
        matches!(untrusted_res, Err(NetworkError::Tls(_))),
        "expected TLS rejection, got {untrusted_res:?}"
    );

    // 2. Explicitly trusting the local test CA MUST succeed for matching SAN=localhost.
    let trusted_cfg = build_tls_config_with_extra_roots(&[ca_der]).unwrap();
    let trusted_loader = ResourceLoader::with_tls_config(
        NetworkLimits::default(),
        SchemePolicy::browser_default(),
        trusted_cfg,
        None,
    );
    let ok = trusted_loader
        .fetch_sync(&FetchRequest {
            nav_id: 1,
            request_id: 2,
            url,
            method: HttpMethod::Get,
            kind: ResourceKind::Document,
            cancel: CancellationSource::new().token(),
        })
        .expect("trusted local HTTPS should pass");
    assert_eq!(ok.status, 200);
    assert_eq!(ok.text_lossy(), "<p>TLS</p>");

    // 3. Trusted CA but WRONG hostname SAN MUST still be rejected.
    let (wrong_url_str, wrong_ca_der, _srv2) = spawn_https_server("wrong.example.test", 1);
    let wrong_cfg = build_tls_config_with_extra_roots(&[wrong_ca_der]).unwrap();
    let wrong_loader = ResourceLoader::with_tls_config(
        NetworkLimits::default(),
        SchemePolicy::browser_default(),
        wrong_cfg,
        None,
    );
    let wrong_res = wrong_loader.fetch_sync(&FetchRequest {
        nav_id: 1,
        request_id: 3,
        url: HelixUrl::parse(&wrong_url_str).unwrap(),
        method: HttpMethod::Get,
        kind: ResourceKind::Document,
        cancel: CancellationSource::new().token(),
    });
    assert!(
        matches!(wrong_res, Err(NetworkError::Tls(_))),
        "expected hostname mismatch rejection, got {wrong_res:?}"
    );
}
