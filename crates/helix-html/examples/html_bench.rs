//! Reproducible Phase 2 release microbenchmark for `helix-html`.
//!
//! Run in release mode:
//! `cargo run --release --example html_bench -p helix-html`

#![forbid(unsafe_code)]

use std::hint::black_box;
use std::time::Instant;

use helix_html::{parse_document, tokenize, TokenizerOptions, TreeSink};

fn build_small_page() -> String {
    String::from(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Helix Engine &mdash; Sample</title>\
         <style>body{margin:0;color:#111}main{max-width:720px}</style></head>\
         <body><header><nav><a href=\"/\">Home</a> | <a href=\"/docs\">Docs</a></nav></header>\
         <main><article><h1>Welcome &amp; Overview</h1>\
         <p>Helix is an <b>independent</b> browser engine written in <code>Rust</code>.</p>\
         <ul><li>Tokenizer</li><li>Tree Builder</li><li>Character References &copy;</li></ul>\
         </article></main><footer><small>2026 Helix</small></footer></body></html>",
    )
}

fn build_large_structured(rows: usize) -> String {
    let mut s = String::from(
        "<!DOCTYPE html><html><head><title>Large</title></head><body>\
         <main><h1>Catalog</h1><table><thead><tr><th>ID</th><th>Name</th><th>Price</th></tr></thead><tbody>",
    );
    for i in 0..rows {
        use std::fmt::Write as _;
        let _ = write!(
            s,
            "<tr data-row=\"{i}\"><td>{i}</td><td><a href=\"/item/{i}\">Item &amp; #{i}</a></td><td>${}.99</td></tr>",
            i % 99
        );
    }
    s.push_str("</tbody></table></main></body></html>");
    s
}

fn build_entity_heavy(reps: usize) -> String {
    let chunk = "<p>&amp; &lt; &gt; &quot; &copy; &mdash; &ndash; &hellip; &#65; &#x1F600; &#128; &NotEqualTilde;</p>";
    let mut s = String::from("<!DOCTYPE html><html><body>");
    for _ in 0..reps {
        s.push_str(chunk);
    }
    s.push_str("</body></html>");
    s
}

fn build_malformed(reps: usize) -> String {
    let chunk = "<b>1<p>2</b>3</p><table>abc<tr><td>x<td>y</table><div><span></div>";
    let mut s = String::new();
    for _ in 0..reps {
        s.push_str(chunk);
    }
    s
}

fn run_bench(label: &str, html: &str, iters: usize) {
    let (tok_sample, _) = tokenize(html, TokenizerOptions::default());
    let sample_parse = parse_document(html);
    let nodes = sample_parse.document.node_count();
    let atoms = sample_parse.document.interned_name_count();
    let diags = sample_parse.diagnostics.total_count();
    let tokens = tok_sample.len();

    let start_tok = Instant::now();
    for _ in 0..iters {
        let (toks, _) = tokenize(black_box(html), TokenizerOptions::default());
        black_box(toks.len());
    }
    let tok_elapsed = start_tok.elapsed();

    let start_parse = Instant::now();
    for _ in 0..iters {
        let res = parse_document(black_box(html));
        black_box(res.document.node_count());
    }
    let parse_elapsed = start_parse.elapsed();

    let total_mb = (html.len() * iters) as f64 / (1024.0 * 1024.0);
    let tok_mbs = total_mb / tok_elapsed.as_secs_f64();
    let parse_mbs = total_mb / parse_elapsed.as_secs_f64();
    let parse_us = (parse_elapsed.as_secs_f64() * 1e6) / (iters as f64);

    println!(
        "{label:<22} | {:>7} B x {iters:>4} | tok: {:>6.1} MB/s | parse: {:>6.1} MB/s ({:>7.2} us/doc) | toks={tokens} nodes={nodes} atoms={atoms} diags={diags}",
        html.len(),
        tok_mbs,
        parse_mbs,
        parse_us,
    );
}

fn main() {
    println!("Helix Engine Phase 2 HTML Parser Benchmark (release)");
    println!("====================================================");
    run_bench("small_semantic", &build_small_page(), 5_000);
    run_bench("large_structured", &build_large_structured(1_000), 100);
    run_bench("entity_heavy", &build_entity_heavy(500), 200);
    run_bench("malformed_recovery", &build_malformed(500), 200);
}
