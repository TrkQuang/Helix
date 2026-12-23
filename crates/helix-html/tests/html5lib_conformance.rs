//! Official `html5lib-tests` (tokenizer `.test`) and WPT `html/syntax/parsing` (`.dat`) runner.
//!
//! Upstream fixture files under `tests/fixtures/html5lib-tests/` are never modified.
//! Run with `-- --nocapture` to print the full per-file conformance table.

mod common;

use std::fs;
use std::path::PathBuf;

use common::{parse_dat_file, parse_json, unescape_double, Json};
use helix_html::{
    parse_document_with_options, tokenize, ParseOptions, Token, TokenizerOptions, TokenizerState,
};

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("html5lib-tests")
}

fn map_initial_state(name: &str) -> Option<TokenizerState> {
    Some(match name {
        "Data state" => TokenizerState::Data,
        "PLAINTEXT state" => TokenizerState::Plaintext,
        "RCDATA state" => TokenizerState::Rcdata,
        "RAWTEXT state" => TokenizerState::Rawtext,
        "Script data state" => TokenizerState::ScriptData,
        "CDATA section state" => TokenizerState::CdataSection,
        _ => return None,
    })
}

fn normalize_tokens(tokens: &[Token]) -> Vec<Token> {
    let mut out = Vec::new();
    for tok in tokens {
        if matches!(tok, Token::Eof) {
            continue;
        }
        if let Token::Characters(ref s) = tok {
            if let Some(Token::Characters(prev)) = out.last_mut() {
                prev.push_str(s);
                continue;
            }
        }
        out.push(tok.clone());
    }
    out
}

fn parse_expected_output(arr: &[Json], double_escaped: bool) -> Option<Vec<Token>> {
    let mut out = Vec::new();
    for item in arr {
        let parts = item.as_array()?;
        let kind = parts.first()?.as_str()?;
        let decode = |raw: &str| -> Option<String> {
            if double_escaped {
                unescape_double(raw)
            } else {
                Some(raw.to_owned())
            }
        };
        match kind {
            "Character" => {
                let s = decode(parts.get(1)?.as_str()?)?;
                if let Some(Token::Characters(prev)) = out.last_mut() {
                    prev.push_str(&s);
                } else {
                    out.push(Token::Characters(s));
                }
            }
            "Comment" => {
                out.push(Token::Comment(decode(parts.get(1)?.as_str()?)?));
            }
            "DOCTYPE" => {
                let name = parts.get(1).and_then(Json::as_str).and_then(decode);
                let public_id = parts.get(2).and_then(Json::as_str).and_then(decode);
                let system_id = parts.get(3).and_then(Json::as_str).and_then(decode);
                let correctness = parts.get(4).and_then(Json::as_bool).unwrap_or(true);
                out.push(Token::Doctype(helix_html::DoctypeToken {
                    name,
                    public_id,
                    system_id,
                    force_quirks: !correctness,
                }));
            }
            "StartTag" => {
                let name = decode(parts.get(1)?.as_str()?)?;
                let mut attrs = Vec::new();
                if let Some(obj) = parts.get(2).and_then(Json::as_object) {
                    for (k, v) in obj {
                        attrs.push(helix_html::Attribute::new(decode(k)?, decode(v.as_str()?)?));
                    }
                }
                let self_closing = parts.get(3).and_then(Json::as_bool).unwrap_or(false);
                out.push(Token::StartTag(helix_html::TagToken {
                    name,
                    self_closing,
                    attrs,
                }));
            }
            "EndTag" => {
                let name = decode(parts.get(1)?.as_str()?)?;
                out.push(Token::EndTag(helix_html::TagToken {
                    name,
                    self_closing: false,
                    attrs: Vec::new(),
                }));
            }
            _ => return None,
        }
    }
    Some(out)
}

fn tokens_match(actual: &[Token], expected: &[Token]) -> bool {
    if actual.len() != expected.len() {
        return false;
    }
    for (a, e) in actual.iter().zip(expected.iter()) {
        match (a, e) {
            (Token::StartTag(at), Token::StartTag(et)) => {
                let mut aa = at.attrs.clone();
                let mut ea = et.attrs.clone();
                aa.sort_by(|x, y| x.name.cmp(&y.name));
                ea.sort_by(|x, y| x.name.cmp(&y.name));
                if at.name != et.name || at.self_closing != et.self_closing || aa != ea {
                    return false;
                }
            }
            (Token::EndTag(at), Token::EndTag(et)) => {
                if at.name != et.name {
                    return false;
                }
            }
            (a_tok, e_tok) if a_tok != e_tok => return false,
            _ => {}
        }
    }
    true
}

#[test]
#[allow(clippy::too_many_lines)]
fn html5lib_tokenizer_suite() {
    let dir = fixture_root().join("tokenizer");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("tokenizer fixture dir must exist")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "test"))
        .collect();
    files.sort();

    let (mut total_pass, mut total_fail, mut total_skip) = (0_usize, 0_usize, 0_usize);
    let mut sample_failures = Vec::new();
    println!("\n=== html5lib-tests Tokenizer Report ===");

    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let content = fs::read_to_string(&path).unwrap();
        // Skip entire file only if top-level JSON itself fails; track surrogate skips per test.
        let Ok((Json::Obj(root), _)) = parse_json(&content) else {
            println!("  {name:<26} | PARSE ERROR");
            total_skip += 1;
            continue;
        };
        if name == "xmlViolation.test" {
            println!("  {name:<26} | SKIPPED (XML coercion suite)");
            continue;
        }
        let Some(tests) = root.get("tests").and_then(Json::as_array) else {
            continue;
        };
        let (mut pass, mut fail, mut skip) = (0_usize, 0_usize, 0_usize);

        for case in tests {
            let Some(obj) = case.as_object() else {
                skip += 1;
                continue;
            };
            let desc = obj.get("description").and_then(Json::as_str).unwrap_or("");
            let double_escaped = obj
                .get("doubleEscaped")
                .and_then(Json::as_bool)
                .unwrap_or(false);
            let Some(raw_input) = obj.get("input").and_then(Json::as_str) else {
                skip += 1;
                continue;
            };
            let input = if double_escaped {
                let Some(s) = unescape_double(raw_input) else {
                    skip += 1;
                    continue;
                };
                s
            } else if raw_input.contains('\u{FFFD}') && name == "unicodeCharsProblematic.test" {
                skip += 1;
                continue;
            } else {
                raw_input.to_owned()
            };
            let Some(expected_arr) = obj.get("output").and_then(Json::as_array) else {
                skip += 1;
                continue;
            };
            let Some(expected) = parse_expected_output(expected_arr, double_escaped) else {
                skip += 1;
                continue;
            };
            let states: Vec<TokenizerState> = obj
                .get("initialStates")
                .and_then(Json::as_array)
                .map_or_else(
                    || vec![TokenizerState::Data],
                    |arr| {
                        arr.iter()
                            .filter_map(Json::as_str)
                            .filter_map(map_initial_state)
                            .collect()
                    },
                );
            let last_start_tag = obj
                .get("lastStartTag")
                .and_then(Json::as_str)
                .map(str::to_owned);

            let mut all_ok = true;
            for st in states {
                let opts = TokenizerOptions {
                    initial_state: st,
                    last_start_tag: last_start_tag.clone(),
                    in_foreign_content: st == TokenizerState::CdataSection,
                    ..TokenizerOptions::default()
                };
                let (actual_raw, _) = tokenize(&input, opts);
                let actual = normalize_tokens(&actual_raw);
                if !tokens_match(&actual, &expected) {
                    all_ok = false;
                    if sample_failures.len() < 15 {
                        sample_failures.push(format!(
                            "[{name}] {desc} | state={st:?} | in={input:?}\n  expected={expected:?}\n  actual  ={actual:?}"
                        ));
                    }
                    break;
                }
            }
            if all_ok {
                pass += 1;
            } else {
                fail += 1;
            }
        }
        println!("  {name:<26} | pass={pass:>4} fail={fail:>4} skip={skip:>4}");
        total_pass += pass;
        total_fail += fail;
        total_skip += skip;
    }
    let total_run = total_pass + total_fail;
    let pct = if total_run > 0 {
        (total_pass as f64) * 100.0 / (total_run as f64)
    } else {
        0.0
    };
    println!("  TOTAL TOKENIZER            | pass={total_pass:>4} fail={total_fail:>4} skip={total_skip:>4} ({pct:.1}%)");
    for s in &sample_failures {
        println!("  SAMPLE: {s}");
    }
    // Strict verified floor — never lower silently.
    assert!(
        total_pass >= 6788 && total_fail <= 25,
        "tokenizer regression: pass={total_pass} fail={total_fail}"
    );
}

#[test]
fn html5lib_tree_construction_suite() {
    let dir = fixture_root().join("tree-construction");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("tree-construction fixture dir must exist")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dat"))
        .collect();
    files.sort();

    let (mut total_pass, mut total_fail, mut total_skip_frag, mut total_skip_script) =
        (0_usize, 0_usize, 0_usize, 0_usize);
    let mut sample_failures = Vec::new();
    println!("\n=== WPT / html5lib-tests Tree Construction Report ===");

    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let content = fs::read_to_string(&path).unwrap();
        let cases = parse_dat_file(&content);
        let (mut pass, mut fail, mut skip_f, mut skip_s) = (0_usize, 0_usize, 0_usize, 0_usize);

        for case in cases {
            if case.is_fragment {
                skip_f += 1;
                continue;
            }
            if case.script_on {
                skip_s += 1;
                continue;
            }
            let opts = ParseOptions {
                scripting_enabled: false,
                ..ParseOptions::default()
            };
            let res = parse_document_with_options(&case.data, opts);
            res.document
                .validate_invariants()
                .expect("parsed tree must preserve arena invariants");
            let actual = res.document.to_html5lib_tree_string();
            if actual == case.document {
                pass += 1;
            } else {
                fail += 1;
                if sample_failures.len() < 15 {
                    sample_failures.push(format!(
                        "[{name}] in={:?}\n  expected:\n{}\n  actual:\n{}",
                        case.data, case.document, actual
                    ));
                }
            }
        }
        println!(
            "  {name:<30} | pass={pass:>3} fail={fail:>3} skip_frag={skip_f:>2} skip_scr={skip_s:>2}"
        );
        total_pass += pass;
        total_fail += fail;
        total_skip_frag += skip_f;
        total_skip_script += skip_s;
    }

    let total_run = total_pass + total_fail;
    let pct = if total_run > 0 {
        (total_pass as f64) * 100.0 / (total_run as f64)
    } else {
        0.0
    };
    println!(
        "  TOTAL TREE CONSTRUCTION        | pass={total_pass:>3} fail={total_fail:>3} skip_frag={total_skip_frag:>2} skip_scr={total_skip_script:>2} ({pct:.1}%)"
    );
    for s in &sample_failures {
        println!("  SAMPLE: {s}");
    }
    // Strict verified floor — never lower silently.
    assert!(
        total_pass >= 1358,
        "tree construction regression: pass={total_pass} fail={total_fail}"
    );
}
