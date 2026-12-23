//! Milestone 2 conformance tests for `helix-security::cors`: preflight rules, credentials,
//! `Access-Control-Expose-Headers`, forbidden response headers, redirect tainting, and caching.

use std::time::Duration;

use helix_core::SecurityOrigin;
use helix_security::{
    evaluate_cors_redirect, is_cors_safelisted_request_header, requires_cors_preflight,
    validate_cors_response, validate_preflight_response, CorsMode, CredentialsMode, PreflightCache,
};
use url::Url;

#[test]
#[allow(clippy::too_many_lines)]
fn preflight_detection_and_validation_rules() {
    let origin = SecurityOrigin::tuple("https", "app.example", None).unwrap();
    assert!(!requires_cors_preflight(
        "GET",
        &[(String::from("Accept"), String::from("text/plain"))]
    ));
    assert!(is_cors_safelisted_request_header(
        "Content-Type",
        "text/plain; charset=utf-8"
    ));
    assert!(requires_cors_preflight(
        "POST",
        &[(
            String::from("Content-Type"),
            String::from("application/json")
        )]
    ));
    assert!(requires_cors_preflight("PUT", &[]));

    // Non-credentialed wildcard allowed except for Authorization.
    let ok_headers = vec![
        (
            String::from("access-control-allow-origin"),
            String::from("*"),
        ),
        (
            String::from("access-control-allow-methods"),
            String::from("PUT, DELETE"),
        ),
        (
            String::from("access-control-allow-headers"),
            String::from("*"),
        ),
        (String::from("access-control-max-age"), String::from("9999")),
    ];
    let age = validate_preflight_response(
        &origin,
        "PUT",
        &[String::from("x-token")],
        CredentialsMode::SameOrigin,
        204,
        &ok_headers,
    )
    .expect("preflight ok");
    assert_eq!(age, Duration::from_secs(600)); // clamped

    assert!(validate_preflight_response(
        &origin,
        "PUT",
        &[String::from("authorization")],
        CredentialsMode::SameOrigin,
        204,
        &ok_headers,
    )
    .is_err());

    // Credentialed request rejects wildcard ACAO.
    assert!(validate_preflight_response(
        &origin,
        "PUT",
        &[String::from("x-token")],
        CredentialsMode::Include,
        204,
        &ok_headers,
    )
    .is_err());

    let cred_ok = vec![
        (
            String::from("access-control-allow-origin"),
            String::from("https://app.example"),
        ),
        (
            String::from("access-control-allow-credentials"),
            String::from("true"),
        ),
        (
            String::from("access-control-allow-methods"),
            String::from("PUT"),
        ),
        (
            String::from("access-control-allow-headers"),
            String::from("X-Token"),
        ),
    ];
    assert!(validate_preflight_response(
        &origin,
        "PUT",
        &[String::from("x-token")],
        CredentialsMode::Include,
        200,
        &cred_ok,
    )
    .is_ok());

    let mut cache = PreflightCache::new(4);
    assert!(!cache.is_authorized(
        "https://app.example",
        "https://api.example/x",
        "PUT",
        &[String::from("x-token")],
        CredentialsMode::Include
    ));
    cache.insert(
        "https://app.example",
        "https://api.example/x",
        "PUT",
        &[String::from("x-token")],
        CredentialsMode::Include,
        Duration::from_secs(30),
    );
    assert!(cache.is_authorized(
        "https://app.example",
        "https://api.example/x",
        "PUT",
        &[String::from("x-token")],
        CredentialsMode::Include
    ));
}

#[test]
fn response_filtering_aceh_vary_and_redirect_tainting() {
    let a = SecurityOrigin::tuple("https", "a.example", None).unwrap();
    let b = SecurityOrigin::tuple("https", "b.example", None).unwrap();

    let raw_headers = vec![
        (
            String::from("access-control-allow-origin"),
            String::from("https://a.example"),
        ),
        (
            String::from("access-control-expose-headers"),
            String::from("X-Public"),
        ),
        (
            String::from("content-type"),
            String::from("application/json"),
        ),
        (String::from("x-public"), String::from("visible")),
        (String::from("x-secret"), String::from("hidden")),
        (String::from("set-cookie"), String::from("sid=123")),
        (
            String::from("vary"),
            String::from("Accept-Encoding, Origin"),
        ),
    ];

    let dec = validate_cors_response(
        &a,
        &b,
        CorsMode::Cors,
        CredentialsMode::SameOrigin,
        &raw_headers,
    );
    assert!(dec.network_received && dec.exposed_to_js && dec.vary_includes_origin);
    let names: Vec<&str> = dec
        .exposed_headers
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert!(names.contains(&"content-type"));
    assert!(names.contains(&"x-public"));
    assert!(!names.contains(&"x-secret"));
    assert!(!names.contains(&"set-cookie"));

    // Cross-origin without ACAO: received at network, hidden from JS.
    let blocked = validate_cors_response(&a, &b, CorsMode::Cors, CredentialsMode::SameOrigin, &[]);
    assert!(blocked.network_received && !blocked.exposed_to_js);

    // Redirect with userinfo rejected.
    let userinfo = Url::parse("https://user:pass@c.example/x").unwrap();
    assert!(evaluate_cors_redirect(
        &a,
        &b,
        false,
        &userinfo,
        &raw_headers,
        CredentialsMode::SameOrigin
    )
    .is_err());

    // Cross-origin redirect A -> B -> C taints Origin to "null".
    let c_url = Url::parse("https://c.example/final").unwrap();
    let redir = evaluate_cors_redirect(
        &a,
        &b,
        false,
        &c_url,
        &raw_headers,
        CredentialsMode::SameOrigin,
    )
    .expect("redirect ok");
    assert!(redir.tainted && redir.next_origin_header == "null");
}
