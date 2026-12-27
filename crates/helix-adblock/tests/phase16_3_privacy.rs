//! Phase 16.3 Workstream 5B tests for `helix-adblock` privacy primitives.

use helix_adblock::{
    save_custom_rules_file, strip_tracking_parameters, upgrade_to_https_if_eligible,
    HelixResourceType, HelixShieldsService, ShieldsLevel, ABPVN_CORE_RULES,
};

#[test]
fn https_only_upgrades_public_http_and_exempts_local_and_private_hosts() {
    assert_eq!(
        upgrade_to_https_if_eligible("http://example.com/path?a=1"),
        Some(String::from("https://example.com/path?a=1"))
    );
    assert_eq!(
        upgrade_to_https_if_eligible("http://example.com:80/"),
        Some(String::from("https://example.com/"))
    );
    assert_eq!(upgrade_to_https_if_eligible("https://example.com/"), None);
    assert_eq!(upgrade_to_https_if_eligible("http://localhost:8080/"), None);
    assert_eq!(upgrade_to_https_if_eligible("http://127.0.0.1:3000/"), None);
    assert_eq!(upgrade_to_https_if_eligible("http://[::1]:3000/"), None);
    assert_eq!(upgrade_to_https_if_eligible("http://192.168.1.1/"), None);
    assert_eq!(upgrade_to_https_if_eligible("http://10.0.0.5/"), None);
    assert_eq!(upgrade_to_https_if_eligible("http://mybox.local/"), None);
    assert_eq!(upgrade_to_https_if_eligible("file:///C:/a.html"), None);
    assert_eq!(upgrade_to_https_if_eligible("about:blank"), None);
}

#[test]
fn tracking_param_stripping_removes_trackers_without_breaking_real_params() {
    assert_eq!(
        strip_tracking_parameters(
            "https://example.com/article?id=42&fbclid=abc&utm_source=fb&utm_medium=cpc#top"
        ),
        Some(String::from("https://example.com/article?id=42#top"))
    );
    assert_eq!(
        strip_tracking_parameters("https://example.com/?gclid=xyz&yclid=1&mc_eid=2"),
        Some(String::from("https://example.com/"))
    );
    assert_eq!(
        strip_tracking_parameters("https://example.com/search?q=helix"),
        None
    );
}

#[test]
fn abpvn_toggle_and_custom_rules_compile_live_and_private_mode_skips_writes() {
    assert!(ABPVN_CORE_RULES.contains("admicro.vn"));
    let dir = std::env::temp_dir().join(format!("helix-m6-adblock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let svc = HelixShieldsService::new(Some(dir.clone()), true, &[]);
    let d_on = svc.evaluate_network_request(
        "https://adi.admicro.vn/ad.js",
        "https://news.example.vn/",
        HelixResourceType::Script,
        false,
    );
    assert!(d_on.blocked);

    svc.set_abpvn_enabled(false).expect("disable abpvn");
    let d_off = svc.evaluate_network_request(
        "https://adi.admicro.vn/ad.js",
        "https://news.example.vn/",
        HelixResourceType::Script,
        false,
    );
    assert!(!d_off.blocked);

    // Custom filter rules apply live without touching disk in private mode
    let n = svc
        .save_custom_rules("||custom-tracker.invalid^$script\n")
        .expect("custom rules");
    assert_eq!(n, 1);
    assert!(
        svc.evaluate_network_request(
            "https://custom-tracker.invalid/a.js",
            "https://site.example/",
            HelixResourceType::Script,
            false
        )
        .blocked
    );
    assert_eq!(
        save_custom_rules_file(&dir.join("custom_filters.txt"), "||x.invalid^", true),
        Ok(false)
    );
    assert!(!dir.exists());

    // Shields levels & per-site script blocking
    assert_eq!(
        svc.set_site_shields_level("https://app.example/", ShieldsLevel::Aggressive),
        Ok(ShieldsLevel::Aggressive)
    );
    assert_eq!(
        svc.config().site_level("https://app.example/"),
        ShieldsLevel::Aggressive
    );
    assert_eq!(
        svc.set_block_scripts_for_site("https://noscript.example/", true),
        Ok(true)
    );
    assert!(
        svc.evaluate_network_request(
            "https://noscript.example/main.js",
            "https://noscript.example/",
            HelixResourceType::Script,
            false
        )
        .blocked
    );
}
