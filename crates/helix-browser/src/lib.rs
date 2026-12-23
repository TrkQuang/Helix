//! CLI dispatch and Phase 1–5 self-check routines for Helix Engine.

#![forbid(unsafe_code)]

use std::fmt::Write as _;

use helix_core::{
    Arena, Color, Diagnostic, DiagnosticSink, EdgeSizes, OriginGenerator, Rect, ResourceLimits,
    SecurityOrigin, Severity, Span, StringInterner, Subsystem,
};
use helix_css::{serialize_component_values, Rule, Stylesheet};
use helix_dom::parse_html_fragment_standalone;
use helix_events::{AddEventListenerOptions, Event, EventInit, ListenerId};
use helix_html::{parse_document, FragmentContext, Namespace, ParseOptions, TreeSink};
use helix_layout::{
    format_box_tree, format_fragment_tree, BoxGeometry, FixedMetricsTextMeasurer, Fragment,
    IntrinsicSizes, LayoutBox, LayoutEngine, LayoutInvalidator, LayoutLimits,
};
use helix_style::{StyleResolver, Viewport};

const VERSION_LINE: &str = "helix-engine 0.1.0 (Phase 5: Independent Layout Engine)";

/// Result of running a `helix` CLI command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    /// Text printed to stdout or stderr.
    pub text: String,
    /// Process exit code (`0` on success).
    pub exit_code: i32,
}

/// Executes a CLI invocation given arguments after the executable name.
#[allow(clippy::too_many_lines)]
pub fn run_cli<I, S>(args: I) -> CommandOutput
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let collected: Vec<String> = args.into_iter().map(|s| s.as_ref().to_owned()).collect();
    let Some(cmd) = collected.first().map(String::as_str) else {
        return CommandOutput {
            text: format_help(),
            exit_code: 0,
        };
    };

    match cmd {
        "--version" | "-V" | "version" => CommandOutput {
            text: format!("{VERSION_LINE}\n"),
            exit_code: 0,
        },
        "--help" | "-h" | "help" => CommandOutput {
            text: format_help(),
            exit_code: 0,
        },
        "info" => CommandOutput {
            text: format_info(),
            exit_code: 0,
        },
        "self-check" => match run_self_check() {
            Ok(report) => CommandOutput {
                text: report,
                exit_code: 0,
            },
            Err(err) => CommandOutput {
                text: format!("SELF-CHECK FAIL: {err}\n"),
                exit_code: 1,
            },
        },
        "parse-html" => cmd_parse_html(&collected[1..]),
        "parse-fragment" => cmd_parse_fragment(&collected[1..]),
        "parse-css" => cmd_parse_css(&collected[1..]),
        "inspect-dom" => cmd_inspect_dom(&collected[1..]),
        "compute-style" => cmd_compute_style(&collected[1..]),
        "layout" => cmd_layout(&collected[1..]),
        "inspect-layout" => cmd_inspect_layout(&collected[1..]),
        other => CommandOutput {
            text: format!("Unknown command: {other}\n\n{}", format_help()),
            exit_code: 2,
        },
    }
}

fn cmd_parse_html(args: &[String]) -> CommandOutput {
    if args.is_empty() {
        return CommandOutput {
            text: String::from("Usage: helix parse-html <html>\n"),
            exit_code: 2,
        };
    }
    let input = args.join(" ");
    let res = parse_document(&input);
    let mut out = String::new();
    let _ = writeln!(out, "{}", res.document.to_html5lib_tree_string());
    let _ = writeln!(
        out,
        "nodes={} interned_tags={} quirks={:?} diagnostics={} dropped={}",
        res.document.node_count(),
        res.document.interned_name_count(),
        res.document.quirks_mode(),
        res.diagnostics.entries().len(),
        res.diagnostics.dropped_count()
    );
    if let Some(err) = res.aborted {
        let _ = writeln!(out, "ABORTED: {err}");
        return CommandOutput {
            text: out,
            exit_code: 1,
        };
    }
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn cmd_parse_fragment(args: &[String]) -> CommandOutput {
    if args.len() < 2 {
        return CommandOutput {
            text: String::from("Usage: helix parse-fragment <context-tag> <html>\n"),
            exit_code: 2,
        };
    }
    let raw_ctx = &args[0];
    let ctx = if let Some(name) = raw_ctx.strip_prefix("svg:") {
        FragmentContext::new(name, Namespace::Svg)
    } else if let Some(name) = raw_ctx.strip_prefix("math:") {
        FragmentContext::new(name, Namespace::MathMl)
    } else {
        FragmentContext::html(raw_ctx)
    };
    let input = args[1..].join(" ");
    let res = parse_html_fragment_standalone(&ctx, &input, ParseOptions::default());
    let (doc, frag) = res.document;
    let mut out = String::new();
    let _ = writeln!(out, "{}", doc.fragment_to_html5lib_tree_string(frag));
    let _ = writeln!(
        out,
        "context={} nodes={} diagnostics={} dropped={}",
        ctx.tag_name,
        doc.node_count(),
        res.diagnostics.entries().len(),
        res.diagnostics.dropped_count()
    );
    CommandOutput {
        text: out,
        exit_code: i32::from(res.aborted.is_some()),
    }
}

fn cmd_parse_css(args: &[String]) -> CommandOutput {
    if args.is_empty() {
        return CommandOutput {
            text: String::from("Usage: helix parse-css <css>\n"),
            exit_code: 2,
        };
    }
    let input = args.join(" ");
    let sheet = Stylesheet::parse(&input);
    let mut out = String::new();
    for rule in &sheet.rules {
        match rule {
            Rule::Qualified(q) => {
                let prelude = serialize_component_values(&q.prelude);
                let spec = q.selector_list.as_ref().map_or_else(
                    || String::from("invalid"),
                    |l| {
                        let s = l.max_specificity();
                        format!("({},{},{})", s.id, s.class, s.type_count)
                    },
                );
                let _ = writeln!(out, "RULE {prelude} [specificity={spec}]");
                for d in &q.declarations {
                    let imp = if d.important { " !important" } else { "" };
                    let _ = writeln!(
                        out,
                        "  {}: {}{imp}",
                        d.name,
                        serialize_component_values(&d.value)
                    );
                }
            }
            Rule::At(at) => {
                let _ = writeln!(
                    out,
                    "AT @{:?} ({}) {}",
                    at.kind,
                    at.name,
                    serialize_component_values(&at.prelude)
                );
            }
        }
    }
    let _ = writeln!(
        out,
        "rules={} diagnostics={} dropped={}",
        sheet.rules.len(),
        sheet.diagnostics.entries().len(),
        sheet.diagnostics.dropped_count()
    );
    if let Some(err) = sheet.aborted {
        let _ = writeln!(out, "ABORTED: {err}");
        return CommandOutput {
            text: out,
            exit_code: 1,
        };
    }
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn cmd_inspect_dom(args: &[String]) -> CommandOutput {
    if args.is_empty() {
        return CommandOutput {
            text: String::from("Usage: helix inspect-dom <html>\n"),
            exit_code: 2,
        };
    }
    let input = args.join(" ");
    let doc = helix_dom::Document::parse_html(&input).document;
    let mut elements = 0_usize;
    let mut style_tags = 0_usize;
    let mut inline_styles = 0_usize;
    for node in doc.descendants_preorder(doc.root()) {
        if let Some((ns, name)) = doc.element_name(node) {
            elements += 1;
            if ns == Namespace::Html && name == "style" {
                style_tags += 1;
            }
            if doc.has_attribute(node, "style") {
                inline_styles += 1;
            }
        }
    }
    let mut out = String::new();
    let _ = writeln!(out, "{}", doc.to_html5lib_tree_string());
    let _ = writeln!(
        out,
        "nodes={} elements={} style_elements={} inline_style_attrs={} quirks={:?}",
        doc.node_count(),
        elements,
        style_tags,
        inline_styles,
        doc.quirks_mode()
    );
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn cmd_compute_style(args: &[String]) -> CommandOutput {
    if args.len() < 2 {
        return CommandOutput {
            text: String::from("Usage: helix compute-style <html> <css>\n"),
            exit_code: 2,
        };
    }
    let html = &args[0];
    let css = args[1..].join(" ");
    let doc = helix_dom::Document::parse_html(html).document;
    let sheet = Stylesheet::parse(&css);
    let computed = match StyleResolver::new()
        .with_author_stylesheet(sheet)
        .compute_document(&doc)
    {
        Ok(map) => map,
        Err(err) => {
            return CommandOutput {
                text: format!("STYLE ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let mut out = String::new();
    for node in doc.descendants_preorder(doc.root()) {
        let Some((_, tag)) = doc.element_name(node) else {
            continue;
        };
        let Some(style) = computed.get(&doc, node) else {
            continue;
        };
        let id = doc
            .element_id(node)
            .map_or_else(String::new, |v| format!("#{v}"));
        let c = style.color();
        let bg = style.background_color();
        let _ = writeln!(
            out,
            "<{tag}{id}> display={:?} color=rgba({},{},{},{}) bg=rgba({},{},{},{}) font-size={}px font-weight={} opacity={}",
            style.display(),
            c.r,
            c.g,
            c.b,
            c.a,
            bg.r,
            bg.g,
            bg.b,
            bg.a,
            style.font_size(),
            style.font_weight(),
            style.opacity()
        );
    }
    let s = computed.stats;
    let _ = writeln!(
        out,
        "elements={} candidates={} bloom_rejections={} matched={} inherited_shares={} inline_styles={}",
        s.elements_styled,
        s.candidate_rules_examined,
        s.bloom_rejections,
        s.rules_matched,
        s.inherited_style_shares,
        s.inline_styles_parsed
    );
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn run_layout_pipeline(
    html: &str,
    css: &str,
) -> Result<(helix_dom::Document, helix_layout::LayoutOutput), String> {
    let doc = helix_dom::Document::parse_html(html).document;
    let sheet = Stylesheet::parse(css);
    let styles = StyleResolver::new()
        .with_author_stylesheet(sheet)
        .compute_document(&doc)
        .map_err(|e| format!("STYLE ERROR: {e}"))?;
    let out = LayoutEngine::new(Viewport::default())
        .layout_document(&doc, &styles)
        .map_err(|e| format!("LAYOUT ERROR: {e}"))?;
    Ok((doc, out))
}

fn cmd_layout(args: &[String]) -> CommandOutput {
    if args.len() < 2 {
        return CommandOutput {
            text: String::from("Usage: helix layout <html> <css>\n"),
            exit_code: 2,
        };
    }
    let html = &args[0];
    let css = args[1..].join(" ");
    let (_doc, layout_out) = match run_layout_pipeline(html, &css) {
        Ok(res) => res,
        Err(msg) => {
            return CommandOutput {
                text: format!("{msg}\n"),
                exit_code: 1,
            };
        }
    };
    let s = layout_out.stats;
    let mut out = String::new();
    let _ = write!(out, "{}", format_fragment_tree(&layout_out.fragment_tree));
    let _ = writeln!(
        out,
        "boxes={} fragments={} lines={} text_runs={} passes={} visited={} recalculated={} reused={}",
        s.layout_boxes,
        s.fragments,
        s.line_boxes,
        s.text_runs,
        s.layout_passes,
        s.nodes_visited,
        s.nodes_recalculated,
        s.nodes_reused
    );
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn cmd_inspect_layout(args: &[String]) -> CommandOutput {
    if args.len() < 2 {
        return CommandOutput {
            text: String::from("Usage: helix inspect-layout <html> <css>\n"),
            exit_code: 2,
        };
    }
    let html = &args[0];
    let css = args[1..].join(" ");
    let (_doc, layout_out) = match run_layout_pipeline(html, &css) {
        Ok(res) => res,
        Err(msg) => {
            return CommandOutput {
                text: format!("{msg}\n"),
                exit_code: 1,
            };
        }
    };
    let s = layout_out.stats;
    let mut out = String::new();
    let _ = writeln!(out, "=== Box Tree ===");
    let _ = write!(out, "{}", format_box_tree(&layout_out.box_tree));
    let _ = writeln!(out, "=== Fragment Tree ===");
    let _ = write!(out, "{}", format_fragment_tree(&layout_out.fragment_tree));
    let _ = writeln!(out, "=== Memory & Stats ===");
    let _ = writeln!(
        out,
        "size_of: LayoutBox={}B Fragment={}B BoxGeometry={}B IntrinsicSizes={}B",
        std::mem::size_of::<LayoutBox>(),
        std::mem::size_of::<Fragment>(),
        std::mem::size_of::<BoxGeometry>(),
        std::mem::size_of::<IntrinsicSizes>()
    );
    let _ = writeln!(
        out,
        "arena_bytes: box_tree={}B fragment_tree={}B peak_temp={}B",
        layout_out.box_tree.memory_bytes(),
        layout_out.fragment_tree.memory_bytes(),
        s.peak_temporary_bytes
    );
    let _ = writeln!(
        out,
        "boxes={} fragments={} lines={} text_runs={} passes={} visited={} recalculated={} reused={} intrinsic_hits={} intrinsic_misses={}",
        s.layout_boxes,
        s.fragments,
        s.line_boxes,
        s.text_runs,
        s.layout_passes,
        s.nodes_visited,
        s.nodes_recalculated,
        s.nodes_reused,
        s.intrinsic_cache_hits,
        s.intrinsic_cache_misses
    );
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn format_help() -> String {
    String::from(
        "Usage: helix <command>\n\
         \n\
         Commands:\n\
         \x20 --version, version           Print engine version and active phase\n\
         \x20 info                         Print subsystem status and default resource limits\n\
         \x20 self-check                   Verify Phase 1-5 invariants end-to-end\n\
         \x20 parse-html <html>            Parse an HTML snippet and print its tree\n\
         \x20 parse-fragment <ctx> <html>  Parse an HTML fragment into a DocumentFragment\n\
         \x20 parse-css <css>              Parse a CSS stylesheet and print rules & specificity\n\
         \x20 inspect-dom <html>           Inspect DOM tree, style elements, and inline styles\n\
         \x20 compute-style <html> <css>   Resolve computed styles across an HTML document\n\
         \x20 layout <html> <css>          Run layout and print the Fragment Tree & stats\n\
         \x20 inspect-layout <html> <css>  Inspect Box Tree, Fragment Tree, and memory metrics\n\
         \x20 --help, help                 Show this help message\n",
    )
}

fn format_info() -> String {
    let limits = ResourceLimits::default();
    let layout_limits = LayoutLimits::default();
    let mut out = String::new();
    let _ = writeln!(out, "{VERSION_LINE}");
    let _ = writeln!(out, "Independence: Zero embedded browser engines");
    let _ = writeln!(out, "Unsafe Policy: #![forbid(unsafe_code)]");
    let _ = writeln!(out);
    let _ = writeln!(out, "Subsystems:");
    let _ = writeln!(out, "  helix-core     : Active (Phase 1)");
    let _ = writeln!(out, "  helix-browser  : Active (Phase 1-5 CLI)");
    let _ = writeln!(out, "  helix-html     : Active (Phase 2)");
    let _ = writeln!(out, "  helix-dom      : Active (Phase 3)");
    let _ = writeln!(out, "  helix-events   : Active (Phase 3)");
    let _ = writeln!(out, "  helix-css      : Active (Phase 4)");
    let _ = writeln!(out, "  helix-style    : Active (Phase 4)");
    let _ = writeln!(out, "  helix-layout   : Active (Phase 5)");
    let _ = writeln!(out, "  helix-paint    : Planned (Phase 6)");
    let _ = writeln!(out, "  helix-gpu      : Planned (Phase 7)");
    let _ = writeln!(out, "  helix-js       : Planned (Phase 8-9)");
    let _ = writeln!(out, "  helix-network  : Planned (Phase 10)");
    let _ = writeln!(out, "  helix-fetch    : Planned (Phase 10)");
    let _ = writeln!(out, "  helix-storage  : Planned (Phase 10+)");
    let _ = writeln!(out, "  helix-security : Planned (Phase 11)");
    let _ = writeln!(out);
    let _ = writeln!(out, "Default ResourceLimits:");
    let _ = writeln!(out, "  max_dom_depth        : {}", limits.max_dom_depth);
    let _ = writeln!(out, "  max_dom_nodes        : {}", limits.max_dom_nodes);
    let _ = writeln!(
        out,
        "  max_stylesheet_bytes : {}",
        limits.max_stylesheet_bytes
    );
    let _ = writeln!(out, "  max_diagnostics      : {}", limits.max_diagnostics);
    let _ = writeln!(out, "  max_layout_passes    : {}", limits.max_layout_passes);
    let _ = writeln!(out);
    let _ = writeln!(out, "Default LayoutLimits:");
    let _ = writeln!(
        out,
        "  max_layout_nodes         : {}",
        layout_limits.max_layout_nodes
    );
    let _ = writeln!(
        out,
        "  max_fragments            : {}",
        layout_limits.max_fragments
    );
    let _ = writeln!(
        out,
        "  max_layout_depth         : {}",
        layout_limits.max_layout_depth
    );
    let _ = writeln!(
        out,
        "  max_line_boxes           : {}",
        layout_limits.max_line_boxes
    );
    let _ = writeln!(
        out,
        "  max_text_runs            : {}",
        layout_limits.max_text_runs
    );
    let _ = writeln!(
        out,
        "  max_intrinsic_iterations : {}",
        layout_limits.max_intrinsic_iterations
    );
    let _ = writeln!(
        out,
        "  max_temporary_bytes      : {}",
        layout_limits.max_temporary_bytes
    );
    out
}

/// Runs an end-to-end Phase 1–5 verification across core, DOM, events, CSS, style, and layout.
///
/// # Errors
///
/// Returns a descriptive failure string if any invariant check fails.
#[allow(clippy::too_many_lines)]
pub fn run_self_check() -> Result<String, String> {
    // 1. Arena lifecycle & stale-handle rejection
    let mut arena = Arena::new();
    let a = arena.insert(10_i32).map_err(|e| e.to_string())?;
    let b = arena.insert(20_i32).map_err(|e| e.to_string())?;
    if let Some((va, vb)) = arena.get2_mut(a, b) {
        std::mem::swap(va, vb);
    } else {
        return Err(String::from(
            "arena get2_mut failed for distinct live indices",
        ));
    }
    if arena.remove(a) != Some(20) || arena.get(a).is_some() {
        return Err(String::from("arena stale-handle check failed"));
    }

    // 2. StringInterner ASCII folding
    let mut interner = StringInterner::new();
    let div_lower = interner.intern("div");
    if interner.intern_ascii_lowercase("DIV") != div_lower {
        return Err(String::from("interner ASCII folding check failed"));
    }

    // 3. Geometry intersection & inset clamp
    let outer = Rect::new(0.0, 0.0, 100.0, 50.0);
    let inner = outer.inset(EdgeSizes::uniform(10.0));
    if outer.intersection(inner) != Some(inner) {
        return Err(String::from("geometry intersection check failed"));
    }

    // 4. Color hex parsing
    let accent = Color::from_hex("#38bdf8").map_err(|e| e.to_string())?;
    if !accent.is_opaque() {
        return Err(String::from("color opacity check failed"));
    }

    // 5. Security origin normalization & uniqueness
    let mut gen = OriginGenerator::new();
    let o1 = gen.new_opaque();
    let o2 = gen.new_opaque();
    if o1.is_same_origin(&o2) || o1.serialize() != "null" {
        return Err(String::from("opaque origin uniqueness check failed"));
    }
    let t1 =
        SecurityOrigin::tuple("HTTPS", "HELIX.INVALID", Some(443)).map_err(|e| e.to_string())?;
    let t2 = SecurityOrigin::tuple("https", "helix.invalid", None).map_err(|e| e.to_string())?;
    if !t1.is_same_origin(&t2) {
        return Err(String::from("tuple origin normalization check failed"));
    }

    // 6. Resource limits & bounded diagnostic sink
    let limits = ResourceLimits::default();
    limits
        .check_dom_depth(limits.max_dom_depth)
        .map_err(|e| e.to_string())?;
    if limits.check_dom_depth(limits.max_dom_depth + 1).is_ok() {
        return Err(String::from("resource limit enforcement check failed"));
    }
    let mut sink = DiagnosticSink::new(1);
    let sample = Span::new(0, 5);
    if sample.slice("helix-engine") != Some("helix") {
        return Err(String::from("span slicing check failed"));
    }
    sink.record(Diagnostic {
        subsystem: Subsystem::Core,
        severity: Severity::Info,
        code: "core.self-check",
        message: String::from("ok"),
        span: Some(sample),
    });
    sink.record(Diagnostic {
        subsystem: Subsystem::Core,
        severity: Severity::Warning,
        code: "core.dropped",
        message: String::from("overflow"),
        span: None,
    });
    if sink.dropped_count() != 1 || sink.total_count() != 2 {
        return Err(String::from("diagnostic sink bounding check failed"));
    }

    // 7. DOM tree + Event propagation
    let mut dom = helix_dom::Document::new();
    let parent = dom.create_element("div").map_err(|e| e.to_string())?;
    let child = dom.create_element("span").map_err(|e| e.to_string())?;
    dom.append_child(dom.root(), parent)
        .map_err(|e| e.to_string())?;
    dom.append_child(parent, child).map_err(|e| e.to_string())?;
    dom.add_event_listener(
        parent,
        "ping",
        ListenerId(1),
        AddEventListenerOptions::default(),
    );
    let mut fired = 0_usize;
    let mut ev = Event::new(
        "ping",
        EventInit {
            bubbles: true,
            cancelable: false,
            composed: false,
        },
    );
    dom.dispatch_event(child, &mut ev, |_d, _e, _id| fired += 1)
        .map_err(|e| e.to_string())?;
    if fired != 1 {
        return Err(String::from("DOM event bubbling check failed"));
    }

    // 8. CSS parsing + selector specificity
    let css = Stylesheet::parse("div#app:where(.ignored) > p.hi { color: #38bdf8; }");
    let Some(Rule::Qualified(q)) = css.rules.first() else {
        return Err(String::from("CSS rule parse check failed"));
    };
    let Some(ref sel_list) = q.selector_list else {
        return Err(String::from("CSS selector parse check failed"));
    };
    if sel_list.max_specificity() != helix_css::Specificity::new(1, 1, 2) {
        return Err(String::from("CSS Selectors 4 specificity check failed"));
    }

    // 9. Cascade @layer + !important inversion + custom properties + DOM style resolution
    let styled_doc =
        helix_dom::Document::parse_html(r#"<div id="a" class="c"><p class="hi">Hello</p></div>"#)
            .document;
    let style_sheet = Stylesheet::parse(
        "@layer base, theme; @layer base { .c { color: red; background-color: black !important; } } \
         @layer theme { .c { color: blue; background-color: white !important; } } \
         :root { --fg: #38bdf8; } .hi { color: var(--fg); }",
    );
    let style_map = StyleResolver::new()
        .with_author_stylesheet(style_sheet)
        .compute_document(&styled_doc)
        .map_err(|e| e.to_string())?;
    let div_a = styled_doc
        .get_element_by_id(styled_doc.root(), "a")
        .ok_or_else(|| String::from("self-check #a missing"))?;
    let p_hi = styled_doc.get_elements_by_class_name(styled_doc.root(), "hi")[0];
    if style_map
        .get(&styled_doc, div_a)
        .map(helix_style::ComputedStyle::color)
        != Some(Color::rgb(0, 0, 255))
        || style_map
            .get(&styled_doc, div_a)
            .map(helix_style::ComputedStyle::background_color)
            != Some(Color::BLACK)
    {
        return Err(String::from("CSS @layer / !important cascade check failed"));
    }
    if style_map
        .get(&styled_doc, p_hi)
        .map(helix_style::ComputedStyle::color)
        != Some(Color::rgb(0x38, 0xbd, 0xf8))
    {
        return Err(String::from("CSS custom property var() check failed"));
    }

    // 10. BFC margin collapsing + IFC line wrapping
    let (bfc_doc, bfc_out) = run_layout_pipeline(
        r#"<div id="a" style="margin-bottom:20px;height:10px"></div><div id="b" style="margin-top:30px;height:10px"></div><p id="p" style="width:60px;font-size:10px">alpha beta gamma</p>"#,
        "body { margin: 0; }",
    )?;
    let find_frag_rect = |doc: &helix_dom::Document,
                          out: &helix_layout::LayoutOutput,
                          id: &str|
     -> Result<helix_layout::Fragment, String> {
        let target = doc
            .get_element_by_id(doc.root(), id)
            .ok_or_else(|| format!("self-check #{id} missing"))?;
        let root = out
            .fragment_tree
            .root()
            .ok_or_else(|| String::from("self-check empty fragment tree"))?;
        let mut stack = vec![root];
        while let Some(fid) = stack.pop() {
            let f = out
                .fragment_tree
                .get(fid)
                .ok_or_else(|| String::from("self-check missing fragment"))?;
            if f.dom_node == Some(target) {
                return Ok(f.clone());
            }
            for c in out.fragment_tree.children(fid) {
                stack.push(c);
            }
        }
        Err(format!("self-check fragment #{id} missing"))
    };
    let fb = find_frag_rect(&bfc_doc, &bfc_out, "b")?;
    if (fb.geometry.content_rect.origin.y - 40.0).abs() > 0.1 || bfc_out.stats.line_boxes < 2 {
        return Err(String::from("BFC margin collapse / IFC wrap check failed"));
    }

    // 11. Flexbox Level 1 + position: absolute + overflow: hidden + incremental reuse
    let (flex_doc, mut flex_out) = run_layout_pipeline(
        r#"<div id="f"><div id="x"></div><div id="y"></div><div id="abs"></div></div>"#,
        "body{margin:0} #f{display:flex;position:relative;width:220px;height:60px;gap:20px;overflow:hidden} #x{flex:1;height:20px} #y{flex:1;height:20px} #abs{position:absolute;right:5px;bottom:5px;width:30px;height:10px}",
    )?;
    let fx = find_frag_rect(&flex_doc, &flex_out, "x")?;
    let ff = find_frag_rect(&flex_doc, &flex_out, "f")?;
    let fabs = find_frag_rect(&flex_doc, &flex_out, "abs")?;
    if (fx.geometry.content_rect.size.width - 100.0).abs() > 0.1
        || ff.clip_rect.is_none()
        || (fabs.geometry.content_rect.origin.x - 185.0).abs() > 0.1
    {
        return Err(String::from(
            "Flexbox / absolute positioning / overflow clip check failed",
        ));
    }
    let mut invalidator = LayoutInvalidator::new();
    let measurer = FixedMetricsTextMeasurer::default();
    LayoutEngine::new(Viewport::default())
        .relayout_incremental(&mut flex_out, &mut invalidator, &measurer)
        .map_err(|e| e.to_string())?;
    if flex_out.stats.nodes_recalculated != 0 || flex_out.stats.nodes_reused == 0 {
        return Err(String::from("incremental relayout reuse check failed"));
    }

    Ok(String::from(
        "Helix Engine Phase 1-5 self-check: PASS (11/11 core+DOM+events+CSS+style+layout checks verified)\n",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_flag_and_subcommand_report_phase_five() {
        let out_flag = run_cli(["--version"]);
        assert_eq!(out_flag.exit_code, 0);
        assert!(out_flag.text.contains("helix-engine 0.1.0"));
        assert!(out_flag.text.contains("Phase 5"));

        let out_cmd = run_cli(["version"]);
        assert_eq!(out_cmd, out_flag);
    }

    #[test]
    fn parse_html_command_outputs_tree_and_stats() {
        let out = run_cli(["parse-html", "<p>Hello &amp; <b>world</b>"]);
        assert_eq!(out.exit_code, 0);
        assert!(out.text.contains("\"Hello & \""));
        assert!(out.text.contains("<b>"));
        assert!(out.text.contains("nodes="));

        let missing = run_cli(["parse-html"]);
        assert_eq!(missing.exit_code, 2);
    }

    #[test]
    fn parse_fragment_command_outputs_fragment_tree() {
        let out = run_cli(["parse-fragment", "tr", "<td>A</td><td>B</td>"]);
        assert_eq!(out.exit_code, 0);
        assert!(out.text.contains("<td>"));
        assert!(out.text.contains("context=tr"));

        let missing = run_cli(["parse-fragment", "div"]);
        assert_eq!(missing.exit_code, 2);
    }

    #[test]
    fn parse_css_inspect_dom_and_compute_style_commands_work() {
        let css_out = run_cli(["parse-css", "div.card > p { color: #ff0088 !important; }"]);
        assert_eq!(css_out.exit_code, 0);
        assert!(css_out.text.contains("specificity=(0,1,2)"));
        assert!(css_out.text.contains("!important"));
        assert_eq!(run_cli(["parse-css"]).exit_code, 2);

        let dom_out = run_cli([
            "inspect-dom",
            "<style>p{color:red}</style><p style=\"margin:4px\">Hi</p>",
        ]);
        assert_eq!(dom_out.exit_code, 0);
        assert!(dom_out.text.contains("style_elements=1"));
        assert!(dom_out.text.contains("inline_style_attrs=1"));
        assert_eq!(run_cli(["inspect-dom"]).exit_code, 2);

        let style_out = run_cli([
            "compute-style",
            "<div id=\"a\"><p class=\"hi\">Hi</p></div>",
            ":root { --c: #38bdf8; } .hi { color: var(--c); }",
        ]);
        assert_eq!(style_out.exit_code, 0);
        assert!(style_out.text.contains("rgba(56,189,248,255)"));
        assert_eq!(run_cli(["compute-style", "<div></div>"]).exit_code, 2);
    }

    #[test]
    fn layout_and_inspect_layout_commands_work() {
        let layout_out = run_cli([
            "layout",
            "<div id=\"f\"><div id=\"a\">Hi</div><div id=\"b\">There</div></div>",
            "body{margin:0}#f{display:flex;width:200px}#a{flex:1}#b{flex:1}",
        ]);
        assert_eq!(layout_out.exit_code, 0);
        assert!(layout_out.text.contains("Box content="));
        assert!(layout_out.text.contains("boxes="));
        assert_eq!(run_cli(["layout", "<div></div>"]).exit_code, 2);

        let inspect_out = run_cli([
            "inspect-layout",
            "<div id=\"a\">Hello</div>",
            "body{margin:0}#a{width:120px;height:40px}",
        ]);
        assert_eq!(inspect_out.exit_code, 0);
        assert!(inspect_out.text.contains("=== Box Tree ==="));
        assert!(inspect_out.text.contains("=== Fragment Tree ==="));
        assert!(inspect_out.text.contains("=== Memory & Stats ==="));
        assert!(inspect_out.text.contains("size_of: LayoutBox="));
        assert_eq!(run_cli(["inspect-layout", "<div></div>"]).exit_code, 2);
    }

    #[test]
    fn info_lists_active_and_planned_subsystems() {
        let out = run_cli(["info"]);
        assert_eq!(out.exit_code, 0);
        assert!(out.text.contains("helix-css      : Active (Phase 4)"));
        assert!(out.text.contains("helix-style    : Active (Phase 4)"));
        assert!(out.text.contains("helix-layout   : Active (Phase 5)"));
        assert!(out.text.contains("max_layout_nodes"));
        assert!(out.text.contains("Planned"));
        assert!(out.text.contains("max_dom_depth"));
    }

    #[test]
    fn self_check_succeeds() {
        let out = run_cli(["self-check"]);
        assert_eq!(out.exit_code, 0);
        assert!(out.text.contains("PASS"));
    }

    #[test]
    fn unknown_command_returns_nonzero() {
        let out = run_cli(["does-not-exist"]);
        assert_ne!(out.exit_code, 0);
        assert!(out.text.contains("does-not-exist"));
    }

    #[test]
    fn help_and_empty_args_succeed() {
        let empty = run_cli(std::iter::empty::<&str>());
        assert_eq!(empty.exit_code, 0);
        assert!(empty.text.contains("Usage"));

        let help = run_cli(["--help"]);
        assert_eq!(help.exit_code, 0);
        assert!(help.text.contains("compute-style"));
        assert!(help.text.contains("inspect-layout"));
    }
}
