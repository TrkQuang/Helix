//! Phase 16.5 adversarial custom-filter fuzzing suite for `helix-adblock` (`#![forbid(unsafe_code)]`).
//!
//! Exercises 2,500 deterministic adversarial filter rules covering ReDoS-style wildcards/regexes,
//! NUL bytes, deep nesting, Unicode confusables, scriptlet/CSS injection payloads, and oversized
//! rule lists. Verifies zero panics, bounded memory/output caps, and bounded parse + match time.

use std::time::{Duration, Instant};

use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;
use adblock::Engine;
use helix_adblock::cosmetic::{build_cosmetic_plan, sanitize_selector, MAX_COSMETIC_SELECTORS};
use helix_adblock::privacy::{
    load_custom_rules_file, save_custom_rules_file, strip_tracking_parameters,
    upgrade_to_https_if_eligible, MAX_CUSTOM_RULES_BYTES,
};

const FUZZ_RULE_COUNT: usize = 2_500;

struct XorShift64(u64);

impl XorShift64 {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        (self.next_u64() as usize) % bound.max(1)
    }
}

fn generate_adversarial_rule(idx: usize, rng: &mut XorShift64) -> String {
    let bucket = idx % 10;
    match bucket {
        // ReDoS-style catastrophic backtracking regexes.
        0 => {
            let reps = 4 + rng.next_usize(12);
            let nested = format!("({})+", "a+".repeat(reps.min(4)));
            format!("/{nested}$/")
        }
        // Long wildcard chains mimicking quadratic/exponential matchers.
        1 => {
            let stars = "*a".repeat(16 + rng.next_usize(24));
            format!("||{stars}*.example-{idx}.test^$script")
        }
        // Huge regex-like patterns with alternations and quantifiers.
        2 => {
            let alts = (0..18)
                .map(|j| format!("(foo{j}|bar{j}|baz{j}){{1,5}}"))
                .collect::<Vec<_>>()
                .join("|");
            format!("/^https?:\\/\\/.*({alts})/")
        }
        // NUL bytes and control characters embedded inside rules.
        3 => format!("||bad\0domain-{idx}\r\x07\x1b.test^$third-party"),
        // Deeply nested CSS/procedural selectors and bracket nesting.
        4 => {
            let depth = 12 + rng.next_usize(18);
            let open = "div:has(".repeat(depth);
            let close = ")".repeat(depth);
            format!("example.com##{open}span.ad{close}")
        }
        // Unicode confusables, RTL override, zero-width spoofing, combining marks.
        5 => {
            let confusables = [
                "\u{0430}d.example", // Cyrillic 'а'
                "g\u{03BF}\u{03BF}gle.test",
                "evil\u{202E}fdp.com",
                "track\u{200B}er\u{FEFF}.net",
                "qu\u{0301}ang-ca\u{0301}o.vn",
            ];
            let pick = confusables[rng.next_usize(confusables.len())];
            format!("||{pick}-{idx}^$image,third-party")
        }
        // Malicious CSS breakout / external resource load attempts.
        6 => {
            let payloads = [
                "div{background:url(https://evil.test/x.png)}",
                "div;}</style><script>alert(1)</script>",
                "div[a=\"x\"]/*comment*/",
                "div{behavior:expression(alert(1))}",
                "@import url('https://evil.test/a.css')",
            ];
            format!(
                "example.com##{}",
                payloads[rng.next_usize(payloads.len())]
            )
        }
        // Scriptlet injection attempts (must never be executed by Helix cosmetic plan).
        7 => format!("example.com##+js(set-constant, helixPwn{idx}, true)"),
        // Exception rule bombs and weird option lists.
        8 => {
            let opts = "script,image,xmlhttprequest,subdocument,third-party,domain=".to_owned()
                + &(0..8)
                    .map(|j| format!("sub{j}.evil-{idx}.test"))
                    .collect::<Vec<_>>()
                    .join("|");
            format!("@@||allow-{idx}.test^${opts}")
        }
        // Unbalanced delimiters, slashes, very long tokens.
        _ => {
            let junk = "(([[{{^*$|\\~".repeat(4 + rng.next_usize(8));
            format!("/{junk}{idx}")
        }
    }
}

#[test]
fn adblock_fuzz_2500_adversarial_rules_bounded_and_panic_free() {
    let mut rng = XorShift64::new(0x1650_ADEB_10CC_F00D);
    let rules: Vec<String> = (0..FUZZ_RULE_COUNT)
        .map(|i| generate_adversarial_rule(i, &mut rng))
        .collect();
    assert_eq!(rules.len(), FUZZ_RULE_COUNT);

    let combined = rules.join("\n");
    let parse_start = Instant::now();
    let mut set = FilterSet::new(true);
    set.add_filter_list(combined, ParseOptions::default());
    let engine = Engine::new_with_filter_set(set);
    let parse_elapsed = parse_start.elapsed();
    assert!(
        parse_elapsed < Duration::from_secs(20),
        "adversarial 2,500-rule parse exceeded bound: {parse_elapsed:?}"
    );

    // Match long adversarial URLs that would trigger exponential backtracking in naive regex engines.
    let long_a = "a".repeat(2_048);
    let long_star = "a".repeat(512) + "b";
    let test_urls = [
        format!("https://example.com/{long_a}!"),
        format!("https://example-1.test/{long_star}"),
        format!("https://foo0bar1baz2.example.com/{long_a}"),
        format!("https://evil.test/track?x={long_a}"),
        String::from("https://vnexpress.net/tin-tuc/thoi-su"),
    ];
    let match_start = Instant::now();
    for url in &test_urls {
        let req = Request::new(url, "https://example.com/", "script", "get").expect("valid req");
        let _ = engine.check_network_request(&req);
    }
    let match_elapsed = match_start.elapsed();
    assert!(
        match_elapsed < Duration::from_secs(5),
        "adversarial URL matching exceeded bound: {match_elapsed:?}"
    );

    // Verify cosmetic output is sanitized and capped cleanly with scriptlets skipped.
    let plan = build_cosmetic_plan(&engine, "https://example.com/", false);
    assert!(plan.selector_count <= MAX_COSMETIC_SELECTORS);
    assert!(!plan.css_text.contains("<script"));
    assert!(!plan.css_text.contains("url("));
    assert!(!plan.css_text.contains("@import"));
    assert!(!plan.css_text.contains("expression("));
    assert!(!plan.css_text.contains("/*"));
    assert!(!plan.css_text.contains('\0'));
}

#[test]
fn cosmetic_selector_sanitizer_blocks_breakout_payloads() {
    for bad in [
        "",
        "   ",
        "div{display:block}",
        "div}body{color:red}",
        "div<script>alert(1)</script>",
        "div;background:red",
        "div\\20{color:red}",
        "div\0.ad",
        "div\r\n.ad",
        "div/*evil*/.ad",
        "div[style*='url(http://evil.test)']",
        "@import 'https://evil.test/x.css'",
        "div[x='expression(alert(1))']",
    ] {
        assert!(
            sanitize_selector(bad).is_none(),
            "expected selector rejection for {bad:?}"
        );
    }
    assert!(sanitize_selector(&"a".repeat(600)).is_none());
    assert_eq!(
        sanitize_selector("div.ad-banner"),
        Some(String::from("div.ad-banner"))
    );
}

#[test]
fn custom_rules_file_enforces_size_nul_and_private_mode_bounds() {
    let base = std::env::temp_dir().join(format!("helix_p16_5_adblock_fuzz_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("create temp dir");
    let rules_path = base.join("custom_rules.txt");

    // Private mode must perform zero disk writes.
    assert_eq!(
        save_custom_rules_file(&rules_path, "||ads.example.com^\n", true),
        Ok(false)
    );
    assert!(!rules_path.exists());

    // NUL byte smuggling rejected.
    assert!(save_custom_rules_file(&rules_path, "||ads.example.com^\0evil", false).is_err());
    assert!(!rules_path.exists());

    // Oversized rule list rejected on save and returns empty string on load.
    let huge = "a".repeat(MAX_CUSTOM_RULES_BYTES + 1);
    assert!(save_custom_rules_file(&rules_path, &huge, false).is_err());
    std::fs::write(&rules_path, huge.as_bytes()).expect("write oversized file");
    assert_eq!(load_custom_rules_file(&rules_path), "");

    // Valid custom rule round-trips cleanly.
    let sample = "||tracker.example.test^\n##div.promo-box\n";
    assert_eq!(save_custom_rules_file(&rules_path, sample, false), Ok(true));
    assert_eq!(load_custom_rules_file(&rules_path), sample);

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn privacy_url_helpers_resist_adversarial_inputs_and_exempt_local_hosts() {
    for exempt in [
        "http://localhost/api",
        "http://app.localhost:3000/",
        "http://127.0.0.1:8080/test",
        "http://[::1]:8080/",
        "http://10.0.0.1/",
        "http://192.168.1.10/",
        "http://172.16.5.4/",
        "http://169.254.169.254/latest/meta-data",
        "http://printer.local/",
        "http://intranet.internal/",
        "file:///C:/test.html",
        "javascript:alert(1)",
        "about:blank",
    ] {
        assert_eq!(
            upgrade_to_https_if_eligible(exempt),
            None,
            "expected no HTTPS upgrade for {exempt}"
        );
    }
    assert_eq!(
        upgrade_to_https_if_eligible("http://example.com:80/page"),
        Some(String::from("https://example.com/page"))
    );

    // Massive tracking parameter list processed cleanly in linear time without panics.
    let mut query = String::from("https://example.com/page?keep=1");
    for i in 0..500 {
        query.push_str("&utm_source=s");
        query.push_str(&i.to_string());
    }
    query.push_str("&fbclid=abc123&ok=yes");
    let start = Instant::now();
    let cleaned = strip_tracking_parameters(&query).expect("tracking params stripped");
    assert!(start.elapsed() < Duration::from_secs(2));
    assert_eq!(cleaned, "https://example.com/page?keep=1&ok=yes");
}
