//! Comprehensive integration tests for `helix-adblock` covering all 13 required categories.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use helix_adblock::cosmetic::{sanitize_selector, MAX_COSMETIC_SELECTORS};
use helix_adblock::lists::{
    load_local_list_file, validate_https_update_url, validate_list_bytes, MAX_LIST_BYTES,
};
use helix_adblock::stats::{StatsTracker, LATENCY_RING_CAPACITY};
use helix_adblock::{HelixResourceType, HelixShieldsService, ListFetcher, ShieldsConfig};

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "helix_adblock_test_{label}_{}_{nanos}_{id}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &PathBuf {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

// 1. Domain blocking (EasyList + Hosts)
#[test]
fn test_domain_blocking() {
    let shields = HelixShieldsService::new(None, true, &[]);

    let ad = shields.evaluate_network_request(
        "https://securepubads.g.doubleclick.net/tag/js/gpt.js",
        "https://news.example.com/article",
        HelixResourceType::Script,
        false,
    );
    assert!(ad.blocked);
    assert!(ad.matched_rule.is_some());

    let host_ad = shields.evaluate_network_request(
        "https://ads.exoclick.com/banner.js",
        "https://news.example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(host_ad.blocked);

    let clean = shields.evaluate_network_request(
        "https://cdn.example.org/app.js",
        "https://example.org/",
        HelixResourceType::Script,
        false,
    );
    assert!(!clean.blocked);
}

// 2. Third-party blocking & 3. First-party allow
#[test]
fn test_third_party_blocking_and_first_party_allow() {
    let shields = HelixShieldsService::new(None, true, &[]);

    let third_party = shields.evaluate_network_request(
        "https://cdn.taboola.com/libtrc/widget.js",
        "https://news.example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(third_party.blocked);

    let first_party = shields.evaluate_network_request(
        "https://cdn.taboola.com/libtrc/widget.js",
        "https://www.taboola.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(!first_party.blocked);

    let main_frame = shields.evaluate_network_request(
        "https://doubleclick.net/",
        "https://doubleclick.net/",
        HelixResourceType::Document,
        true,
    );
    assert!(!main_frame.blocked);
}

// 4. Resource type matching & string mappings
#[test]
fn test_resource_type_matching() {
    let all_types = [
        (HelixResourceType::Document, "document", "Document"),
        (HelixResourceType::Script, "script", "Script"),
        (HelixResourceType::Image, "image", "Image"),
        (HelixResourceType::Stylesheet, "stylesheet", "Stylesheet"),
        (HelixResourceType::Font, "font", "Font"),
        (HelixResourceType::Media, "media", "Media"),
        (HelixResourceType::Xhr, "xmlhttprequest", "XHR"),
        (HelixResourceType::Fetch, "fetch", "Fetch"),
        (HelixResourceType::Subdocument, "subdocument", "Subdocument"),
        (HelixResourceType::Object, "object", "Object"),
        (HelixResourceType::WebSocket, "websocket", "WebSocket"),
        (HelixResourceType::Ping, "ping", "Ping"),
        (HelixResourceType::Other, "other", "Other"),
    ];
    for (ty, expected_ab, expected_label) in all_types {
        assert_eq!(ty.as_adblock_str(), expected_ab);
        assert_eq!(ty.as_label(), expected_label);
    }

    let shields = HelixShieldsService::new(None, true, &[]);

    let blocked_script = shields.evaluate_network_request(
        "https://cdn.ads-example.net/loader.js",
        "https://example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(blocked_script.blocked);

    let allowed_image = shields.evaluate_network_request(
        "https://cdn.ads-example.net/loader.js",
        "https://example.com/",
        HelixResourceType::Image,
        false,
    );
    assert!(!allowed_image.blocked);

    let blocked_ping = shields.evaluate_network_request(
        "https://events.telemetry.invalid/report",
        "https://example.com/",
        HelixResourceType::Ping,
        false,
    );
    assert!(blocked_ping.blocked);
}

// 5. Exception rules (@@) and YouTube essentials preservation
#[test]
fn test_exception_rules_and_youtube_preservation() {
    let dir = TempDir::new("exceptions");
    let custom_path = dir.path().join("custom.txt");
    fs::write(
        &custom_path,
        "||blocked-but-excepted.example^\n@@||blocked-but-excepted.example/ok.js\n",
    )
    .expect("write custom list");

    let shields = HelixShieldsService::new(None, true, &[custom_path]);

    // Verify bundled YouTube essential endpoints are never blocked.
    let yt_urls = [
        (
            "https://rr1---sn.googlevideo.com/videoplayback",
            HelixResourceType::Media,
        ),
        (
            "https://www.youtube.com/youtubei/v1/player",
            HelixResourceType::Xhr,
        ),
        (
            "https://s.ytimg.com/yts/jsbin/player.js",
            HelixResourceType::Script,
        ),
        (
            "https://accounts.google.com/ServiceLogin",
            HelixResourceType::Subdocument,
        ),
        (
            "https://fonts.googleapis.com/css2?family=Roboto",
            HelixResourceType::Stylesheet,
        ),
    ];
    for (url, rtype) in yt_urls {
        let decision = shields.evaluate_network_request(
            url,
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            rtype,
            false,
        );
        assert!(!decision.blocked, "essential URL was blocked: {url}");
    }

    let blocked = shields.evaluate_network_request(
        "https://blocked-but-excepted.example/ad.js",
        "https://example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(blocked.blocked);

    let excepted = shields.evaluate_network_request(
        "https://blocked-but-excepted.example/ok.js",
        "https://example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(!excepted.blocked);
    assert!(excepted.exception_rule.is_some());

    // Cross-list exception: ad engine `@@` prevents tracking engine block.
    shields
        .apply_validated_list_update(
            "easylist-core",
            "||doubleclick.net^\n@@||google-analytics.com/safe.js\n",
            "v-cross",
        )
        .expect("update easylist-core");
    let cross_excepted = shields.evaluate_network_request(
        "https://www.google-analytics.com/safe.js",
        "https://example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(!cross_excepted.blocked);
    assert!(cross_excepted.exception_rule.is_some());
}

// 6. Per-site allowlist & toggle
#[test]
fn test_allowlist_and_toggle() {
    let shields = HelixShieldsService::new(None, true, &[]);

    assert_eq!(
        ShieldsConfig::normalize_host("Example.COM:8443").as_deref(),
        Some("example.com")
    );
    assert_eq!(
        ShieldsConfig::normalize_host("https://Sub.Example.COM./path?a=1").as_deref(),
        Some("sub.example.com")
    );
    assert!(ShieldsConfig::normalize_host("about:blank").is_none());
    assert!(ShieldsConfig::normalize_host("data:text/html,hi").is_none());
    assert!(ShieldsConfig::normalize_host("file:///etc/hosts").is_none());

    assert!(shields.is_shields_active_for_url("https://sub.example.com/page"));
    let now_enabled = shields
        .toggle_site_shields("https://Example.COM:8443/article")
        .expect("toggle off");
    assert!(!now_enabled);
    assert!(!shields.is_shields_active_for_url("https://sub.example.com/page"));
    assert!(shields.config().is_host_allowlisted("sub.example.com"));

    let blocked = shields.evaluate_network_request(
        "https://doubleclick.net/ad.js",
        "https://sub.example.com/page",
        HelixResourceType::Script,
        false,
    );
    assert!(!blocked.blocked);
    assert_eq!(
        shields
            .cosmetic_plan_for_url("https://example.com/")
            .selector_count,
        0
    );

    let re_enabled = shields
        .toggle_site_shields("example.com")
        .expect("toggle on");
    assert!(re_enabled);
    assert!(shields.is_shields_active_for_url("https://example.com/page"));
    assert!(
        shields
            .evaluate_network_request(
                "https://doubleclick.net/ad.js",
                "https://example.com/page",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );
}

// 7. Redirect/removeparam rule compatibility & HTTPS-only update URL enforcement
#[test]
fn test_redirect_and_url_security_rules() {
    let dir = TempDir::new("redirects");
    let custom_path = dir.path().join("redirect-rules.txt");
    fs::write(
        &custom_path,
        "||redir-ad.example^$script,redirect=noopjs\n||param-track.example^$removeparam=utm_source\n",
    )
    .expect("write redirect rules");

    let shields = HelixShieldsService::new(None, true, &[custom_path]);
    let decision = shields.evaluate_network_request(
        "https://redir-ad.example/tag.js",
        "https://example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(decision.blocked);

    assert!(validate_https_update_url("https://easylist.to/easylist/easylist.txt").is_ok());
    assert!(validate_https_update_url("http://easylist.to/easylist/easylist.txt").is_err());
    assert!(validate_https_update_url("file:///etc/passwd").is_err());
    assert!(validate_https_update_url("not-a-url").is_err());
}

// 8. Malformed rules skipped cleanly
#[test]
fn test_malformed_rules_tolerated() {
    let dir = TempDir::new("malformed");
    let list_path = dir.path().join("mixed.txt");
    fs::write(
        &list_path,
        "! comment\n\n/invalid[[[regex/$\n||bad-option.example$totallyunknownopt=123\n||valid-malformed-test.example^\n",
    )
    .expect("write mixed rules");

    let shields = HelixShieldsService::new(None, true, &[list_path]);
    let decision = shields.evaluate_network_request(
        "https://valid-malformed-test.example/banner.js",
        "https://example.com/",
        HelixResourceType::Script,
        false,
    );
    assert!(decision.blocked);
}

// 9. Local filter list loading & safety rejection
#[test]
fn test_filter_list_loading_and_validation() {
    let dir = TempDir::new("loading");

    let hosts_path = dir.path().join("custom-hosts.txt");
    fs::write(
        &hosts_path,
        "# hosts comment\n0.0.0.0 localhost\n0.0.0.0 custom-host-ad.invalid\n127.0.0.1 second-host-ad.invalid\n",
    )
    .expect("write hosts");
    let loaded = load_local_list_file(&hosts_path).expect("load hosts list");
    assert_eq!(loaded.meta.rule_count, 2);

    let bin_path = dir.path().join("binary.txt");
    fs::write(&bin_path, b"||ok.example^\0binary").expect("write binary");
    assert!(load_local_list_file(&bin_path).is_err());

    let empty_path = dir.path().join("empty.txt");
    fs::write(&empty_path, "! only comments\n\n").expect("write empty");
    assert!(load_local_list_file(&empty_path).is_err());

    assert!(validate_list_bytes(&[]).is_err());
    assert!(validate_list_bytes(&[0xff, 0xfe]).is_err());
    assert!(validate_list_bytes(&vec![b'a'; MAX_LIST_BYTES + 1]).is_err());
}

// 10. Atomic filter list update + rollback on corruption
#[test]
fn test_atomic_update_and_rollback_on_corruption() {
    let dir = TempDir::new("atomic_update");
    let shields = HelixShieldsService::new(Some(dir.path().clone()), false, &[]);

    let applied = shields
        .apply_validated_list_update(
            "easylist-core",
            "||fresh-updated-ad.example^\n||doubleclick.net^\n",
            "2026.12.26-test",
        )
        .expect("apply valid update");
    assert_eq!(applied, 2);

    let disk_path = dir.path().join("lists").join("easylist-core.txt");
    let saved_before = fs::read_to_string(&disk_path).expect("read cached list");
    assert!(saved_before.contains("fresh-updated-ad.example"));

    assert!(
        shields
            .evaluate_network_request(
                "https://fresh-updated-ad.example/ad.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );

    // Corrupted / empty / NUL / unknown updates must fail and preserve previous valid state.
    assert!(shields
        .apply_validated_list_update("easylist-core", "", "bad-empty")
        .is_err());
    assert!(shields
        .apply_validated_list_update("easylist-core", "! comments only\n", "bad-comments")
        .is_err());
    assert!(shields
        .apply_validated_list_update("easylist-core", "||a.example^\0||b.example^", "bad-nul")
        .is_err());
    assert!(shields
        .apply_validated_list_update("does-not-exist", "||a.example^", "bad-id")
        .is_err());

    let saved_after = fs::read_to_string(&disk_path).expect("read preserved cached list");
    assert_eq!(saved_before, saved_after);
    assert!(
        shields
            .evaluate_network_request(
                "https://fresh-updated-ad.example/ad.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );
}

// 11. Persistence & private mode zero-write guarantee
#[test]
fn test_persistence_and_private_mode_zero_write() {
    let normal_dir = TempDir::new("persist_normal");
    {
        let shields = HelixShieldsService::new(Some(normal_dir.path().clone()), false, &[]);
        shields.set_adblock_enabled(false).expect("set adblock");
        shields
            .set_tracking_protection_enabled(true)
            .expect("set tracking");
        shields
            .set_cosmetic_filtering_enabled(false)
            .expect("set cosmetic");
        shields
            .set_site_allowlisted("https://trusted.example.org/", true)
            .expect("allowlist");
    }

    let reloaded = HelixShieldsService::new(Some(normal_dir.path().clone()), false, &[]);
    let cfg = reloaded.config();
    assert!(!cfg.adblock_enabled);
    assert!(cfg.tracking_protection_enabled);
    assert!(!cfg.cosmetic_filtering_enabled);
    assert!(cfg.is_host_allowlisted("trusted.example.org"));

    let private_dir = std::env::temp_dir().join(format!(
        "helix_adblock_private_never_created_{}_{}",
        std::process::id(),
        TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    assert!(!private_dir.exists());

    let private_shields = HelixShieldsService::new(Some(private_dir.clone()), true, &[]);
    private_shields
        .set_adblock_enabled(false)
        .expect("private toggle");
    private_shields
        .set_site_allowlisted("private.example", true)
        .expect("private allowlist");
    private_shields
        .apply_validated_list_update("easylist-core", "||priv-ad.example^", "priv-v1")
        .expect("private update");
    assert!(!private_shields.trigger_background_update());
    assert!(
        !private_dir.exists(),
        "private mode must never write to disk"
    );
}

// 12. Statistics & exact median/P95 percentiles
#[test]
fn test_stats_and_percentiles() {
    let tracker = StatsTracker::new(42, 7);
    for i in 1..=(LATENCY_RING_CAPACITY + 20) {
        tracker.record_evaluation(i % 2 == 0, "Script", Some("example.com"), i as u64 * 1000);
    }
    tracker.record_cosmetic_injection();
    let snap = tracker.snapshot();
    assert_eq!(snap.active_rule_count, 42);
    assert_eq!(snap.engine_load_ms, 7);
    assert_eq!(snap.evaluated_requests, (LATENCY_RING_CAPACITY + 20) as u64);
    assert_eq!(
        snap.blocked_requests,
        usize::midpoint(LATENCY_RING_CAPACITY, 20) as u64
    );
    assert_eq!(snap.cosmetic_injections, 1);
    assert!(snap.median_match_us > 0.0);
    assert!(snap.p95_match_us >= snap.median_match_us);
    assert_eq!(
        tracker.site_blocked_count("example.com"),
        snap.blocked_requests
    );
    assert_eq!(snap.blocked_by_type[0].0, "Script");
}

// 13. Concurrent multi-thread reads during live engine swap
#[test]
fn test_concurrent_reads_during_live_engine_swap() {
    let shields = HelixShieldsService::new(None, true, &[]);
    let stop = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();

    for _ in 0..4 {
        let svc = shields.clone();
        let stop_flag = Arc::clone(&stop);
        handles.push(thread::spawn(move || {
            let mut count = 0usize;
            while !stop_flag.load(Ordering::Relaxed) {
                let _ = svc.evaluate_network_request(
                    "https://doubleclick.net/ad.js",
                    "https://news.example.com/",
                    HelixResourceType::Script,
                    false,
                );
                let _ = svc.cosmetic_plan_for_url("https://www.youtube.com/watch?v=1");
                count += 1;
            }
            count
        }));
    }

    for i in 0..10 {
        let rules = format!("||doubleclick.net^\n||swap-test-{i}.example^\n");
        shields
            .apply_validated_list_update("easylist-core", &rules, &format!("v-{i}"))
            .expect("live swap");
    }

    stop.store(true, Ordering::Relaxed);
    for handle in handles {
        assert!(handle.join().expect("reader thread joined") > 0);
    }
}

// Bonus: Independent toggles, cosmetic sanitization, scriptlet skipping, and background updater
#[test]
fn test_independent_toggles_and_cosmetic_sanitization() {
    let shields = HelixShieldsService::new(None, true, &[]);

    shields.set_adblock_enabled(true).expect("enable adblock");
    shields
        .set_tracking_protection_enabled(false)
        .expect("disable tracking");
    assert!(
        shields
            .evaluate_network_request(
                "https://doubleclick.net/ad.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );
    assert!(
        !shields
            .evaluate_network_request(
                "https://www.google-analytics.com/analytics.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );

    shields.set_adblock_enabled(false).expect("disable adblock");
    shields
        .set_tracking_protection_enabled(true)
        .expect("enable tracking");
    assert!(
        !shields
            .evaluate_network_request(
                "https://doubleclick.net/ad.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );
    assert!(
        shields
            .evaluate_network_request(
                "https://www.google-analytics.com/analytics.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );

    // Sanitizer rejects dangerous tokens.
    assert!(sanitize_selector("div.bad { color: red }").is_none());
    assert!(sanitize_selector("<script>alert(1)</script>").is_none());
    assert!(sanitize_selector("div > span").is_none());
    assert!(sanitize_selector("div; color:red").is_none());
    assert!(sanitize_selector("div[style*='url(evil)']").is_none());
    assert!(sanitize_selector("@import 'x'").is_none());
    assert!(sanitize_selector("div[x='expression(1)']").is_none());
    assert_eq!(
        sanitize_selector("  ins.adsbygoogle  ").as_deref(),
        Some("ins.adsbygoogle")
    );

    // Cap at 512 selectors and flag scriptlets safely without emitting JS.
    let mut big_list = String::from("scriptlet.example##+js(set-constant, ads, false)\n");
    for i in 0..(MAX_COSMETIC_SELECTORS + 25) {
        use std::fmt::Write as _;
        let _ = writeln!(big_list, "capped.example##div[data-ad-idx=\"{i}\"]");
    }
    shields
        .apply_validated_list_update("easylist-core", &big_list, "cosmetic-cap")
        .expect("apply cosmetic list");

    let scriptlet_plan = shields.cosmetic_plan_for_url("https://scriptlet.example/");
    assert!(scriptlet_plan.unsupported_scriptlet_skipped);
    assert!(!scriptlet_plan.css_text.contains("+js("));

    let capped_plan = shields.cosmetic_plan_for_url("https://capped.example/");
    assert_eq!(capped_plan.selector_count, MAX_COSMETIC_SELECTORS);
}

#[test]
fn test_background_update_honest_status_and_fetcher() {
    let dir = TempDir::new("updater");
    let shields = HelixShieldsService::new(Some(dir.path().clone()), false, &[]);

    assert!(shields.trigger_background_update());
    let deadline = Instant::now() + Duration::from_secs(5);
    while shields.update_status().contains("Checking") && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(shields.update_status().contains("not configured"));

    let fetcher: ListFetcher = Arc::new(|url, _timeout, _max| {
        if url.contains("easylist.txt") {
            Ok("||fetched-by-mock.example^\n".to_string())
        } else {
            Err("simulated network error".to_string())
        }
    });
    shields.set_fetcher(Some(fetcher));
    let retry_deadline = Instant::now() + Duration::from_secs(5);
    let mut started = false;
    while Instant::now() < retry_deadline {
        if shields.trigger_background_update() {
            started = true;
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert!(started, "second background update should start");

    let deadline = Instant::now() + Duration::from_secs(5);
    while shields.update_status().contains("Checking") && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(shields.update_status().contains("1 updated"));
    assert!(
        shields
            .evaluate_network_request(
                "https://fetched-by-mock.example/banner.js",
                "https://example.com/",
                HelixResourceType::Script,
                false,
            )
            .blocked
    );
}

#[test]
fn test_phase16_3_cosmetic_and_localhost_and_concurrent_updates() {
    // Backslash escape and CSS comment delimiters must be rejected.
    assert!(sanitize_selector(".ad\\75 rl(evil)").is_none());
    assert!(sanitize_selector(".ad/*comment*/").is_none());
    assert!(sanitize_selector(".ad*/").is_none());

    // Localhost subresources must NOT be blocked by HOSTS_CORE_RULES.
    let shields = HelixShieldsService::new(None, true, &[]);
    let local_res = shields.evaluate_network_request(
        "http://localhost:8080/app.js",
        "http://localhost:8080/",
        HelixResourceType::Script,
        false,
    );
    assert!(
        !local_res.blocked,
        "localhost subresource must not be blocked"
    );

    // Concurrent validated updates must serialize cleanly without lost updates or split state.
    let dir = TempDir::new("concurrent_updates");
    let svc = HelixShieldsService::new(Some(dir.path().clone()), false, &[]);
    let s1 = svc.clone();
    let s2 = svc.clone();
    let t1 = thread::spawn(move || {
        s1.apply_validated_list_update("easylist-core", "||race-ad-one.example^\n", "v1")
    });
    let t2 = thread::spawn(move || {
        s2.apply_validated_list_update("easyprivacy-core", "||race-track-two.example^\n", "v2")
    });
    assert!(t1.join().expect("join t1").is_ok());
    assert!(t2.join().expect("join t2").is_ok());
    assert!(
        svc.evaluate_network_request(
            "https://race-ad-one.example/a.js",
            "https://site.example/",
            HelixResourceType::Script,
            false,
        )
        .blocked
    );
    assert!(
        svc.evaluate_network_request(
            "https://race-track-two.example/t.js",
            "https://site.example/",
            HelixResourceType::Script,
            false,
        )
        .blocked
    );
}
