//! Official WPT `html/syntax/parsing` `#document-fragment` and `template.dat` runner
//! executed through `helix-dom` (direct `helix_html::TreeSink` integration).

use std::fs;
use std::path::PathBuf;

use helix_dom::{parse_html_fragment_standalone, Document};
use helix_html::{FragmentContext, Namespace, ParseOptions};

struct DatCase {
    data: String,
    fragment_ctx: Option<String>,
    document: String,
    script_on: bool,
}

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("html5lib-tests")
        .join("tree-construction")
}

fn is_header(line: &str) -> bool {
    matches!(
        line,
        "#data"
            | "#description"
            | "#errors"
            | "#new-errors"
            | "#document-fragment"
            | "#script-on"
            | "#script-off"
            | "#document"
    )
}

fn parse_dat(src: &str) -> Vec<DatCase> {
    let lines: Vec<&str> = src.lines().collect();
    let mut out = Vec::new();
    let mut i = 0_usize;
    while i < lines.len() {
        if lines[i] != "#data" {
            i += 1;
            continue;
        }
        i += 1;
        let mut data_lines = Vec::new();
        while i < lines.len() && !is_header(lines[i]) {
            data_lines.push(lines[i]);
            i += 1;
        }
        let mut fragment_ctx = None;
        let mut script_on = false;
        let mut doc_lines = Vec::new();
        while i < lines.len() && lines[i] != "#data" {
            match lines[i] {
                "#document-fragment" => {
                    i += 1;
                    if i < lines.len() && !is_header(lines[i]) {
                        fragment_ctx = Some(lines[i].to_owned());
                        i += 1;
                    }
                    while i < lines.len() && !is_header(lines[i]) {
                        i += 1;
                    }
                }
                "#script-on" => {
                    script_on = true;
                    i += 1;
                }
                "#document" => {
                    i += 1;
                    while i < lines.len() && !is_header(lines[i]) {
                        if !lines[i].is_empty() {
                            doc_lines.push(lines[i]);
                        }
                        i += 1;
                    }
                }
                _ => i += 1,
            }
        }
        out.push(DatCase {
            data: data_lines.join("\n"),
            fragment_ctx,
            document: doc_lines.join("\n"),
            script_on,
        });
    }
    out
}

fn parse_fragment_context(raw: &str) -> FragmentContext {
    if let Some(name) = raw.strip_prefix("svg ") {
        FragmentContext::new(name, Namespace::Svg)
    } else if let Some(name) = raw.strip_prefix("math ") {
        FragmentContext::new(name, Namespace::MathMl)
    } else {
        FragmentContext::html(raw)
    }
}

#[test]
fn wpt_fragment_parsing_suite() {
    let dir = fixture_dir();
    let mut files: Vec<_> = fs::read_dir(&dir)
        .expect("tree-construction fixture dir must exist")
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dat"))
        .collect();
    files.sort();

    let (mut total_pass, mut total_fail) = (0_usize, 0_usize);
    let mut samples = Vec::new();
    println!("\n=== WPT #document-fragment Report (helix-dom) ===");

    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let content = fs::read_to_string(&path).unwrap();
        let (mut pass, mut fail) = (0_usize, 0_usize);
        for case in parse_dat(&content) {
            let Some(ref ctx_raw) = case.fragment_ctx else {
                continue;
            };
            if case.script_on {
                continue;
            }
            let ctx = parse_fragment_context(ctx_raw);
            let res = parse_html_fragment_standalone(&ctx, &case.data, ParseOptions::default());
            let (doc, frag) = res.document;
            doc.validate_invariants()
                .expect("fragment DOM invariants must hold");
            let actual = doc.fragment_to_html5lib_tree_string(frag);
            if actual == case.document {
                pass += 1;
            } else {
                fail += 1;
                if samples.len() < 12 {
                    samples.push(format!(
                        "[{name}] ctx={ctx_raw} in={:?}\n  expected:\n{}\n  actual:\n{}",
                        case.data, case.document, actual
                    ));
                }
            }
        }
        if pass + fail > 0 {
            println!("  {name:<30} | pass={pass:>3} fail={fail:>3}");
        }
        total_pass += pass;
        total_fail += fail;
    }
    let total = total_pass + total_fail;
    let pct = if total > 0 {
        (total_pass as f64) * 100.0 / (total as f64)
    } else {
        0.0
    };
    println!(
        "  TOTAL WPT FRAGMENTS            | pass={total_pass:>3} fail={total_fail:>3} ({pct:.1}%)"
    );
    for s in &samples {
        println!("  SAMPLE: {s}");
    }
    assert!(
        total_pass >= 127,
        "WPT fragment regression: pass={total_pass} fail={total_fail}"
    );
}

#[test]
fn wpt_template_document_suite_via_dom() {
    let path = fixture_dir().join("template.dat");
    let content = fs::read_to_string(&path).unwrap();
    let (mut pass, mut fail) = (0_usize, 0_usize);
    let mut samples = Vec::new();
    for case in parse_dat(&content) {
        if case.fragment_ctx.is_some() || case.script_on {
            continue;
        }
        let res = Document::parse_html(&case.data);
        res.document
            .validate_invariants()
            .expect("template DOM invariants must hold");
        let actual = res.document.to_html5lib_tree_string();
        if actual == case.document {
            pass += 1;
        } else {
            fail += 1;
            if samples.len() < 8 {
                samples.push(format!(
                    "in={:?}\n  expected:\n{}\n  actual:\n{}",
                    case.data, case.document, actual
                ));
            }
        }
    }
    let total = pass + fail;
    let pct = if total > 0 {
        (pass as f64) * 100.0 / (total as f64)
    } else {
        0.0
    };
    println!("\n=== WPT template.dat (helix-dom) ===");
    println!("  template.dat                   | pass={pass:>3} fail={fail:>3} ({pct:.1}%)");
    for s in &samples {
        println!("  SAMPLE: {s}");
    }
    assert!(
        pass >= 83,
        "WPT template.dat regression: pass={pass} fail={fail}"
    );
}
