//! Reproducible Phase 3 release microbenchmark for `helix-dom` and `helix-events`.
//!
//! Run in release mode:
//! `cargo run --release --example dom_bench -p helix-dom`

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::hint::black_box;
use std::time::Instant;

use helix_dom::Document;
use helix_events::{AddEventListenerOptions, Event, EventInit, ListenerId};

const TREE_NODES: usize = 100_000;
const MUTATION_OPS: usize = 20_000;
const EVENT_DISPATCHES: usize = 50_000;

fn bench_create_append_and_traverse() {
    let mut doc = Document::new();
    let container = doc.create_element("div").unwrap();
    doc.append_child(doc.root(), container).unwrap();

    let start_create = Instant::now();
    for _ in 0..TREE_NODES {
        let el = doc.create_element("span").unwrap();
        doc.append_child(container, el).unwrap();
    }
    let create_ms = start_create.elapsed().as_secs_f64() * 1e3;
    let ns_per_create = start_create.elapsed().as_secs_f64() * 1e9 / (TREE_NODES as f64);

    let start_trav = Instant::now();
    let count = doc.descendants_preorder(doc.root()).count();
    black_box(count);
    let trav_ms = start_trav.elapsed().as_secs_f64() * 1e3;
    let ns_per_visit = start_trav.elapsed().as_secs_f64() * 1e9 / (count as f64);

    println!(
        "dom_create_append        | {TREE_NODES:>7} nodes | {create_ms:>7.3} ms | {ns_per_create:>6.2} ns/node | node_size={} B",
        std::mem::size_of::<helix_dom::Node>()
    );
    println!(
        "dom_preorder_traversal   | {count:>7} nodes | {trav_ms:>7.3} ms | {ns_per_visit:>6.2} ns/node | O(1) extra space"
    );
}

fn bench_mutations() {
    let mut doc = Document::new();
    let container = doc.create_element("div").unwrap();
    doc.append_child(doc.root(), container).unwrap();
    let anchor = doc.create_element("hr").unwrap();
    doc.append_child(container, anchor).unwrap();

    let start = Instant::now();
    for _ in 0..MUTATION_OPS {
        let el = doc.create_element("p").unwrap();
        doc.insert_before(container, el, Some(anchor)).unwrap();
        let copy = doc.clone_node(el, false).unwrap();
        doc.replace_child(container, copy, el).unwrap();
        doc.remove_child(container, copy).unwrap();
    }
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let ns = start.elapsed().as_secs_f64() * 1e9 / (MUTATION_OPS as f64);
    println!("dom_mutation_cycle       | {MUTATION_OPS:>7} cycles| {ms:>7.3} ms | {ns:>6.2} ns/cycle (create+insert+clone+replace+remove)");
}

fn bench_events() {
    let mut doc = Document::new();
    let mut parent = doc.root();
    let mut leaf = parent;
    let cap = AddEventListenerOptions {
        capture: true,
        once: false,
        passive: false,
    };
    let bub = AddEventListenerOptions::default();

    for i in 0..10_u64 {
        let el = doc.create_element("div").unwrap();
        doc.append_child(parent, el).unwrap();
        doc.add_event_listener(el, "click", ListenerId(i * 2), cap);
        doc.add_event_listener(el, "click", ListenerId(i * 2 + 1), bub);
        parent = el;
        leaf = el;
    }

    let mut fired = 0_usize;
    let init = EventInit {
        bubbles: true,
        cancelable: true,
        composed: false,
    };
    let start = Instant::now();
    for _ in 0..EVENT_DISPATCHES {
        let mut ev = Event::new("click", init);
        let _ = doc.dispatch_event(leaf, &mut ev, |_d, _e, _id| {
            fired += 1;
        });
    }
    let ms = start.elapsed().as_secs_f64() * 1e3;
    let ns = start.elapsed().as_secs_f64() * 1e9 / (EVENT_DISPATCHES as f64);
    black_box(fired);
    println!("event_dispatch_10deep    | {EVENT_DISPATCHES:>7} evts  | {ms:>7.3} ms | {ns:>6.2} ns/evt  | fired={fired}");
}

fn bench_parse_html_into_dom() {
    let mut html = String::from(
        "<!DOCTYPE html><html><head><title>Large</title></head><body>\
         <main><h1>Catalog</h1><table><thead><tr><th>ID</th><th>Name</th><th>Price</th></tr></thead><tbody>",
    );
    for i in 0..1_000 {
        let _ = write!(
            html,
            "<tr data-row=\"{i}\"><td>{i}</td><td><a href=\"/item/{i}\">Item &amp; #{i}</a></td><td>${}.99</td></tr>",
            i % 99
        );
    }
    html.push_str("</tbody></table></main></body></html>");
    let iters = 100_usize;
    let start = Instant::now();
    let mut total_nodes = 0_usize;
    for _ in 0..iters {
        let res = Document::parse_html(black_box(&html));
        total_nodes += res.document.node_count();
    }
    let elapsed = start.elapsed();
    let mb = (html.len() * iters) as f64 / (1024.0 * 1024.0);
    let mbs = mb / elapsed.as_secs_f64();
    let us = elapsed.as_secs_f64() * 1e6 / (iters as f64);
    black_box(total_nodes);
    println!(
        "dom_parse_html_large     | {:>7} B x {iters} | {mbs:>6.1} MB/s | {us:>7.2} us/doc | nodes/doc={}",
        html.len(),
        total_nodes / iters
    );
}

fn main() {
    println!("Helix Engine Phase 3 DOM & Events Benchmark (release)");
    println!("=====================================================");
    bench_create_append_and_traverse();
    bench_mutations();
    bench_events();
    bench_parse_html_into_dom();
}
