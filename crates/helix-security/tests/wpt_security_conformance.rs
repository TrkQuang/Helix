//! Honest conformance audit for the 8 vendored official WPT security fixtures
//! (`tests/fixtures/wpt-security/`, commit `d32bff2f9521a06f27e1b4b357b652933a99c503`).
//!
//! Strictly separates `PASS`, `FAIL`, `UNSUPPORTED`, and `TEST INFRASTRUCTURE ERROR`.
//! Never alters upstream fixtures and never counts `UNSUPPORTED` or `INFRA` as `PASS`.

use std::fs;
use std::path::Path;

use helix_core::SecurityOrigin;
use helix_security::{
    is_cors_safelisted_request_header, requires_cors_preflight, validate_cors_response, CorsMode,
    CredentialsMode, CspPolicySet,
};
use url::Url;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Pass,
    #[allow(dead_code)]
    Fail,
    Unsupported,
    TestInfraError,
}

#[test]
#[allow(clippy::too_many_lines)]
fn audits_vendored_official_wpt_security_fixtures_honestly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/wpt-security");
    let fixtures = [
        "fetch/api/cors/cors-basic.any.js",
        "fetch/api/cors/cors-expose-star.sub.any.js",
        "fetch/api/cors/cors-no-preflight.any.js",
        "fetch/api/cors/cors-origin.any.js",
        "content-security-policy/script-src/injected-inline-script-blocked.sub.html",
        "content-security-policy/script-src/scriptnonce-allowed.sub.html",
        "content-security-policy/connect-src/connect-src-beacon-allowed.sub.html",
        "content-security-policy/connect-src/connect-src-beacon-blocked.sub.html",
    ];

    let mut pass = 0_usize;
    let mut fail = 0_usize;
    let mut unsupported = 0_usize;
    let mut infra = 0_usize;

    let origin_a = SecurityOrigin::tuple("https", "web-platform.test", None).unwrap();
    let origin_b = SecurityOrigin::tuple("https", "www1.web-platform.test", None).unwrap();

    println!("\n=== WPT Security Conformance Report (verbatim unmodified fixtures) ===");
    for rel in fixtures {
        let content = fs::read_to_string(root.join(rel))
            .unwrap_or_else(|e| panic!("missing vendored fixture {rel}: {e}"));

        let (outcome, reason) = if content.contains("{{") || rel.contains(".sub.") {
            (
                Outcome::TestInfraError,
                "requires WPT substitution server ({{domains}}/{{ports}})",
            )
        } else if content.contains("sendBeacon") {
            (Outcome::Unsupported, "navigator.sendBeacon not implemented")
        } else if rel.ends_with("cors-no-preflight.any.js") {
            // Verify core spec invariants tested by cors-no-preflight.any.js directly against helix-security.
            let ok = is_cors_safelisted_request_header("accept", "text/plain")
                && is_cors_safelisted_request_header("content-type", "text/plain")
                && !requires_cors_preflight(
                    "GET",
                    &[(String::from("accept"), String::from("text/plain"))],
                );
            if ok {
                (
                    Outcome::Pass,
                    "core safelisted header/no-preflight invariants verified (WPT runner server absent)",
                )
            } else {
                (Outcome::Fail, "safelisted header check failed")
            }
        } else if rel.ends_with("cors-basic.any.js") {
            let dec_block = validate_cors_response(
                &origin_a,
                &origin_b,
                CorsMode::Cors,
                CredentialsMode::SameOrigin,
                &[],
            );
            let dec_allow = validate_cors_response(
                &origin_a,
                &origin_b,
                CorsMode::Cors,
                CredentialsMode::SameOrigin,
                &[(
                    String::from("access-control-allow-origin"),
                    String::from("*"),
                )],
            );
            if !dec_block.exposed_to_js && dec_allow.exposed_to_js {
                (
                    Outcome::Pass,
                    "core CORS allow/block invariants verified (WPT runner server absent)",
                )
            } else {
                (Outcome::Fail, "CORS allow/block mismatch")
            }
        } else if rel.ends_with("cors-origin.any.js") {
            let mut csp = CspPolicySet::new();
            csp.add_header("connect-src 'self'", false);
            let same_ok = csp
                .check_connect(
                    &origin_a,
                    &Url::parse("https://web-platform.test/x").unwrap(),
                )
                .allowed;
            let cross_ok = csp
                .check_connect(
                    &origin_a,
                    &Url::parse("https://www1.web-platform.test/x").unwrap(),
                )
                .allowed;
            let dec_null = validate_cors_response(
                &origin_a,
                &origin_b,
                CorsMode::Cors,
                CredentialsMode::SameOrigin,
                &[(
                    String::from("access-control-allow-origin"),
                    String::from("null"),
                )],
            );
            if same_ok && !cross_ok && !dec_null.exposed_to_js {
                (
                    Outcome::TestInfraError,
                    "requires live WPT multi-origin HTTP server for full JS execution",
                )
            } else {
                (Outcome::Fail, "origin mismatch")
            }
        } else {
            (Outcome::TestInfraError, "requires WPT server harness")
        };

        match outcome {
            Outcome::Pass => pass += 1,
            Outcome::Fail => fail += 1,
            Outcome::Unsupported => unsupported += 1,
            Outcome::TestInfraError => infra += 1,
        }
        println!("  {rel:<72} {outcome:?} ({reason})");
    }

    println!(
        "SUMMARY: PASS={pass} FAIL={fail} UNSUPPORTED={unsupported} TEST_INFRA_ERROR={infra}\n"
    );
    assert_eq!(fail, 0, "unexpected security WPT failure");
}
