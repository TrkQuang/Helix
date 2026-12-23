//! Security limits (all 8 `CssLimits`) and deterministic fuzzing for `helix-css`.

use helix_css::{
    parse_declaration_list, parse_selector_list, CssLimits, Rule, Stylesheet, Tokenizer,
};

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn range(&mut self, max: usize) -> usize {
        if max == 0 {
            0
        } else {
            (self.next_u64() as usize) % max
        }
    }
}

#[test]
fn enforces_all_eight_css_resource_limits() {
    // 1. max_stylesheet_bytes
    let s = Stylesheet::parse_with_limits(
        "div { color: red; }",
        CssLimits {
            max_stylesheet_bytes: 5,
            ..CssLimits::default()
        },
    );
    assert!(s.aborted.is_some());

    // 2. max_tokens
    let mut tok = Tokenizer::with_limits(
        "a b c d e f",
        CssLimits {
            max_tokens: 3,
            ..CssLimits::default()
        },
    );
    assert_eq!(tok.tokenize_all().len(), 3);
    assert!(tok.aborted().is_some());

    // 3. max_rules
    let s = Stylesheet::parse_with_limits(
        "a {} b {} c {}",
        CssLimits {
            max_rules: 2,
            ..CssLimits::default()
        },
    );
    assert!(s.aborted.is_some());
    assert_eq!(s.rules.len(), 2);

    // 4. max_declarations
    let s = Stylesheet::parse_with_limits(
        "a { color: red; margin: 0; padding: 0; }",
        CssLimits {
            max_declarations: 2,
            ..CssLimits::default()
        },
    );
    assert!(s.aborted.is_some());

    // 5. max_selector_depth
    let s = Stylesheet::parse_with_limits(
        ":is(:is(:where(.a))) { color: red; }",
        CssLimits {
            max_selector_depth: 2,
            ..CssLimits::default()
        },
    );
    let Rule::Qualified(q) = &s.rules[0] else {
        panic!("expected rule");
    };
    assert!(q.selector_list.is_none());

    // 6. max_function_depth
    let s = Stylesheet::parse_with_limits(
        "a { color: f(g(h(i(1)))); }",
        CssLimits {
            max_function_depth: 2,
            ..CssLimits::default()
        },
    );
    assert!(s.aborted.is_some());

    // 7. max_nesting_depth
    let s = Stylesheet::parse_with_limits(
        "@media all { @supports (a: b) { @layer x { a { color: red; } } } }",
        CssLimits {
            max_nesting_depth: 2,
            ..CssLimits::default()
        },
    );
    assert!(s.aborted.is_some());

    // 8. max_diagnostics
    let bad = String::from("/* bad1 */\n") + &":;\n".repeat(30);
    let res = parse_declaration_list(
        &bad,
        CssLimits {
            max_diagnostics: 5,
            ..CssLimits::default()
        },
    );
    assert!(res.diagnostics.entries().len() <= 5);
    assert!(res.diagnostics.dropped_count() > 0);
}

#[test]
fn survives_adversarial_css_patterns_without_panic() {
    let long_ident = "a".repeat(20_000);
    let deep_funcs = format!("a {{ x: {}1{}; }}", "f(".repeat(120), ")".repeat(120));
    let deep_blocks = format!("{}a:b{}", "{".repeat(120), "}".repeat(120));
    let huge_selector_list = (0..500)
        .map(|i| format!(".cls-{i}"))
        .collect::<Vec<_>>()
        .join(", ")
        + " { color: red; }";
    let bad_escapes = r"\\ \0 \D800 \FFFFFF \110000 \";
    let bad_strings = "\"unterminated\nnewline 'mixed\\";
    let bad_urls = "url(  unclosed url(\"x url(a(b(c))) url(\x01)";
    let excessive_decls = format!("a {{ {} }}", "color: red; ".repeat(2_000));

    for input in [
        format!("{long_ident} {{ {long_ident}: {long_ident}; }}"),
        deep_funcs,
        deep_blocks,
        huge_selector_list,
        bad_escapes.to_owned(),
        bad_strings.to_owned(),
        bad_urls.to_owned(),
        excessive_decls,
        String::from("<!-- --> @layer a.b { @keyframes k { 0% { opacity: 0 } } }"),
    ] {
        let sheet = Stylesheet::parse(&input);
        let _ = sheet.rules.len();
        let _ = sheet.diagnostics.total_count();
    }
}

#[test]
fn survives_2500_deterministic_fuzz_inputs() {
    let alphabet: &[&str] = &[
        "a",
        "div",
        ".c",
        "#id",
        "*",
        ":",
        "::",
        ":is(",
        ":where(",
        ":not(",
        ":has(",
        ":nth-child(",
        "2n+1",
        "of ",
        "[",
        "]",
        "~=",
        "|=",
        "^=",
        "$=",
        "*=",
        "=",
        "i",
        "s",
        "{",
        "}",
        "(",
        ")",
        ";",
        ",",
        ">",
        "+",
        "~",
        "!",
        "important",
        "--x",
        "var(",
        "rgb(",
        "hsl(",
        "url(",
        "@layer",
        "@media",
        "/*",
        "*/",
        "<!--",
        "-->",
        "\\",
        "\\0",
        "\\2605",
        "\"",
        "'",
        "\n",
        "\r\n",
        "\x0C",
        "\0",
        " ",
        "12.5e-2px",
        "50%",
        "🦀",
        "/",
    ];
    let mut rng = Rng(0x4E4C_4958_2026_0004);
    for _ in 0..2_500 {
        let len = 1 + rng.range(48);
        let mut s = String::new();
        for _ in 0..len {
            s.push_str(alphabet[rng.range(alphabet.len())]);
        }
        let sheet = Stylesheet::parse(&s);
        for rule in &sheet.rules {
            if let Rule::Qualified(q) = rule {
                let _ = parse_selector_list(&q.prelude, CssLimits::default());
            }
        }
        let _ = parse_declaration_list(&s, CssLimits::default());
    }
}
