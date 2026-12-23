//! Deterministic mutation fuzzing and defensive resource-limit verification.

use helix_core::{HelixError, ResourceLimits};
use helix_html::{parse_document_with_options, tokenize, ParseOptions, TokenizerOptions};

struct XorShift64(u64);

impl XorShift64 {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn next_usize(&mut self, bound: usize) -> usize {
        if bound == 0 {
            0
        } else {
            (self.next_u64() as usize) % bound
        }
    }
}

const TOKENS: &[&str] = &[
    "<!DOCTYPE html>",
    "<!DOCTYPE>",
    "<!--",
    "-->",
    "--!>",
    "<!-->",
    "<![CDATA[",
    "]]>",
    "<html>",
    "</html>",
    "<head>",
    "</head>",
    "<body>",
    "</body>",
    "<div>",
    "</div>",
    "<p>",
    "</p>",
    "<b>",
    "</b>",
    "<i>",
    "</i>",
    "<a>",
    "</a>",
    "<nobr>",
    "</nobr>",
    "<table>",
    "</table>",
    "<tbody>",
    "<tr>",
    "<td>",
    "</td>",
    "<caption>",
    "<colgroup>",
    "<col>",
    "<select>",
    "<option>",
    "</select>",
    "<template>",
    "</template>",
    "<frameset>",
    "</frameset>",
    "<script>",
    "</script>",
    "<style>",
    "</style>",
    "<title>",
    "</title>",
    "<textarea>",
    "</textarea>",
    "<plaintext>",
    "<svg>",
    "</svg>",
    "<math>",
    "<foreignObject>",
    "<font color=red>",
    "<input type=hidden>",
    "<br/>",
    "<?xml?>",
    "</>",
    "< ",
    "&amp;",
    "&copy",
    "&NotEqualTilde;",
    "&#0;",
    "&#xD800;",
    "&#x110000;",
    "&#128;",
    "&#150;",
    "&#x",
    "&nonexistent;",
    "\"quoted\"",
    "'single'",
    "\0",
    "\r\n",
    "\n",
    "text",
    "🦀",
];

#[test]
fn deterministic_mutation_fuzzer_5000_inputs_no_panics_and_valid_invariants() {
    let mut rng = XorShift64(0x4845_4C49_5832_2026);
    let mut buf = String::with_capacity(256);

    for _case in 0..5_000 {
        buf.clear();
        let pieces = 1 + rng.next_usize(18);
        for _ in 0..pieces {
            let tok = TOKENS[rng.next_usize(TOKENS.len())];
            buf.push_str(tok);
        }
        // Randomly truncate at a valid UTF-8 boundary to stress EOF handling.
        if rng.next_usize(3) == 0 && !buf.is_empty() {
            let mut cut = rng.next_usize(buf.len());
            while cut > 0 && !buf.is_char_boundary(cut) {
                cut -= 1;
            }
            buf.truncate(cut);
        }

        let (toks, _diag) = tokenize(&buf, TokenizerOptions::default());
        assert!(!toks.is_empty(), "tokenizer must always emit EOF");

        let res = parse_document_with_options(&buf, ParseOptions::default());
        res.document
            .validate_invariants()
            .expect("tree invariants must hold on every fuzzed input");
    }
}

#[test]
fn enforces_all_defensive_resource_limits() {
    // 1. max_input_bytes
    let opts = ParseOptions {
        max_input_bytes: 10,
        ..ParseOptions::default()
    };
    let res = parse_document_with_options("<p>hello world</p>", opts);
    assert!(matches!(
        res.aborted,
        Some(HelixError::LimitExceeded {
            resource: "html_input_bytes",
            ..
        })
    ));

    // 2. max_tokens
    let opts = ParseOptions {
        max_tokens: 5,
        ..ParseOptions::default()
    };
    let res = parse_document_with_options("<p>a</p><p>b</p><p>c</p><p>d</p>", opts);
    assert!(matches!(
        res.aborted,
        Some(HelixError::LimitExceeded {
            resource: "html_tokens",
            ..
        })
    ));

    // 3. max_dom_depth
    let opts = ParseOptions {
        limits: ResourceLimits {
            max_dom_depth: 8,
            ..ResourceLimits::default()
        },
        ..ParseOptions::default()
    };
    let res = parse_document_with_options(&"<div>".repeat(25), opts);
    assert!(matches!(
        res.aborted,
        Some(HelixError::LimitExceeded {
            resource: "dom_depth",
            ..
        })
    ));

    // 4. max_dom_nodes
    let opts = ParseOptions {
        limits: ResourceLimits {
            max_dom_nodes: 10,
            ..ResourceLimits::default()
        },
        ..ParseOptions::default()
    };
    let res = parse_document_with_options(&"<div>x</div>".repeat(20), opts);
    assert!(matches!(
        res.aborted,
        Some(HelixError::LimitExceeded {
            resource: "dom_nodes",
            ..
        })
    ));

    // 5. max_diagnostics
    let opts = ParseOptions {
        limits: ResourceLimits {
            max_diagnostics: 3,
            ..ResourceLimits::default()
        },
        ..ParseOptions::default()
    };
    let res = parse_document_with_options("</br></br></br></br></br></br></br>", opts);
    assert!(res.diagnostics.entries().len() <= 3);
    assert!(res.diagnostics.dropped_count() > 0);
}
