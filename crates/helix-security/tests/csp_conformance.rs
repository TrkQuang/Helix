//! Milestone 3 conformance tests for `helix-security::csp` (CSP Level 3).

use helix_core::SecurityOrigin;
use helix_security::{sha256_csp_hash, CspPolicySet};
use url::Url;

#[test]
fn csp_enforces_directives_nonces_hashes_eval_and_report_only() {
    let origin = SecurityOrigin::tuple("https", "app.example", None).unwrap();
    let mut set = CspPolicySet::new();
    let script_body = "window.x = 1;";
    let hash = sha256_csp_hash(script_body.as_bytes());
    set.add_header(
        &format!(
            "default-src 'self'; script-src 'self' 'nonce-abc123' 'sha256-{hash}' https://cdn.example; connect-src 'self' https://api.example; upgrade-insecure-requests"
        ),
        false,
    );
    set.add_header("style-src 'none'", true); // Report-Only

    assert!(set.should_upgrade_insecure_requests());
    assert!(!set.allows_eval());
    assert!(!set.check_inline_script("alert(1)", None).allowed);
    assert!(!set.check_inline_script("alert(1)", Some("wrong")).allowed);
    assert!(set.check_inline_script("alert(1)", Some("abc123")).allowed);
    assert!(set.check_inline_script(script_body, None).allowed);

    assert!(
        set.check_script_url(&origin, &Url::parse("https://app.example/a.js").unwrap())
            .allowed
    );
    assert!(
        set.check_script_url(&origin, &Url::parse("https://cdn.example/b.js").unwrap())
            .allowed
    );
    assert!(
        !set.check_script_url(&origin, &Url::parse("https://evil.example/c.js").unwrap())
            .allowed
    );
    assert!(
        !set.check_connect(&origin, &Url::parse("https://evil.example/data").unwrap())
            .allowed
    );
    assert!(
        set.check_connect(&origin, &Url::parse("https://api.example/data").unwrap())
            .allowed
    );

    // Enforcing default-src 'self' blocks inline style AND Report-Only style-src 'none' also reports.
    let ro = set.check_inline_style("body{color:red}", None);
    assert!(!ro.allowed);
    assert_eq!(ro.violations.len(), 2);
    assert!(ro.violations.iter().any(|v| !v.report_only));
    assert!(ro.violations.iter().any(|v| v.report_only));

    // A pure Report-Only policy set allows while recording the violation.
    let mut ro_only = CspPolicySet::new();
    ro_only.add_header("style-src 'none'", true);
    let ro2 = ro_only.check_inline_style("body{color:red}", None);
    assert!(ro2.allowed);
    assert_eq!(ro2.violations.len(), 1);
    assert!(ro2.violations[0].report_only);

    // Meta policies ignore frame-ancestors per W3C CSP §3.1.
    let mut meta_set = CspPolicySet::new();
    meta_set.add_meta_policy("frame-ancestors 'none'; script-src 'unsafe-eval'");
    assert!(meta_set.allows_eval());
    assert!(
        meta_set
            .check_frame_ancestors(&origin, &Url::parse("https://other.example/").unwrap())
            .allowed
    );
}
