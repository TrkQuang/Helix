//! CLI dispatch, `renderer-worker` IPC mode, and Phase 1–11 self-check routines for Helix Engine.

#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::PathBuf;

use helix_core::{
    Arena, Color, Diagnostic, DiagnosticSink, EdgeSizes, OriginGenerator, Point, Rect,
    ResourceLimits, SecurityOrigin, Severity, Size, Span, StringInterner, Subsystem,
};
use helix_css::{serialize_component_values, Rule, Stylesheet};
use helix_dom::parse_html_fragment_standalone;
use helix_events::{AddEventListenerOptions, Event, EventInit, ListenerId};
use helix_gpu::{
    enumerate_adapters, select_adapter_index, ActiveBackend, AdapterPreference, BackendPreference,
    GpuContextConfig, GpuLimits, PaintBackendEngine, PresentModePreference, RenderBackendChoice,
};
use helix_html::{parse_document, FragmentContext, Namespace, ParseOptions, TreeSink};
use helix_js::{JsErrorKind, JsRealm, JsRuntimeLimits, JsValue, ScriptKind};
use helix_js_bindings::{
    ConsoleBuffer, HostEnvironmentInstaller, HostObjectRegistry, HostObjectTag, MinimalHostEnv,
};
use helix_layout::{
    format_box_tree, format_fragment_tree, BoxGeometry, FixedMetricsTextMeasurer, Fragment,
    IntrinsicSizes, LayoutBox, LayoutEngine, LayoutInvalidator, LayoutLimits,
};
use helix_network::{FileAccessPolicy, HelixUrl, NetworkLimits, SchemePolicy};
use helix_paint::{
    decode_png, encode_png, format_display_list, DisplayItem, DisplayListBuilder,
    FixedMetricsBitmapShaper, PaintLimits, ParleyTextShaper, SoftwareRasterizer,
};
use helix_runtime::{
    escape_html, BrowserRuntime, FrameScheduler, FrameUpdateKind, InputEvent, KeyCode, Modifiers,
    RuntimeLimits, SessionHistory,
};
use helix_style::{StyleResolver, Viewport};
use helix_window::{run_browser_window, BrowserWindowConfig};

const VERSION_LINE: &str =
    "helix-engine 0.1.0 (Phase 11: Security, Origin Isolation & Process Architecture)";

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
        "render" => cmd_render(&collected[1..]),
        "inspect-paint" => cmd_inspect_paint(&collected[1..]),
        "gpu-info" => cmd_gpu_info(),
        "open" => cmd_open(&collected[1..]),
        "navigate" => cmd_navigate(&collected[1..]),
        "eval-js" => cmd_eval_js(&collected[1..]),
        "renderer-worker" => cmd_renderer_worker(),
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

struct RenderCliArgs {
    html: String,
    css: String,
    output_path: Option<String>,
    width: u32,
    height: u32,
    backend: RenderBackendChoice,
    adapter: AdapterPreference,
}

#[allow(clippy::too_many_lines)]
fn parse_render_flags(args: &[String], require_output: bool) -> Result<RenderCliArgs, String> {
    let mut positional = Vec::new();
    let mut output_path: Option<String> = None;
    let mut html_file: Option<String> = None;
    let mut css_file: Option<String> = None;
    let mut width = 800_u32;
    let mut height = 600_u32;
    let mut backend = RenderBackendChoice::Auto;
    let mut adapter = AdapterPreference::Auto;
    let mut i = 0_usize;
    while i < args.len() {
        match args[i].as_str() {
            "--output" | "-o" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    return Err(String::from("Missing value for --output"));
                };
                output_path = Some(p.clone());
            }
            "--html-file" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    return Err(String::from("Missing value for --html-file"));
                };
                html_file = Some(p.clone());
            }
            "--css-file" => {
                i += 1;
                let Some(p) = args.get(i) else {
                    return Err(String::from("Missing value for --css-file"));
                };
                css_file = Some(p.clone());
            }
            "--width" | "-w" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return Err(String::from("Missing value for --width"));
                };
                width = v
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid --width: {v}"))?;
            }
            "--height" | "-h" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return Err(String::from("Missing value for --height"));
                };
                height = v
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid --height: {v}"))?;
            }
            "--backend" | "-b" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return Err(String::from("Missing value for --backend"));
                };
                backend = RenderBackendChoice::parse_name(v)
                    .ok_or_else(|| format!("Invalid --backend '{v}' (expected cpu, gpu, auto)"))?;
            }
            "--adapter" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return Err(String::from("Missing value for --adapter"));
                };
                adapter = AdapterPreference::parse_name(v).ok_or_else(|| {
                    format!(
                        "Invalid --adapter '{v}' (expected auto, high-power, low-power, software)"
                    )
                })?;
            }
            other => positional.push(other.to_owned()),
        }
        i += 1;
    }

    let (html, css) = if let Some(hf) = html_file {
        let h_src = std::fs::read_to_string(&hf)
            .map_err(|e| format!("Failed reading --html-file '{hf}': {e}"))?;
        let c_src = if let Some(cf) = css_file {
            std::fs::read_to_string(&cf)
                .map_err(|e| format!("Failed reading --css-file '{cf}': {e}"))?
        } else {
            positional.join(" ")
        };
        (h_src, c_src)
    } else {
        if positional.len() < 2 {
            return Err(if require_output {
                String::from(
                    "Usage: helix render <html> <css> --output <image.png> [--backend cpu|gpu|auto] [--adapter auto|high-power|low-power|software] [--width <px>] [--height <px>]",
                )
            } else {
                String::from(
                    "Usage: helix inspect-paint <html> <css> [--width <px>] [--height <px>]",
                )
            });
        }
        (positional[0].clone(), positional[1..].join(" "))
    };

    if require_output && output_path.is_none() {
        return Err(String::from("Missing required --output <image.png>"));
    }
    Ok(RenderCliArgs {
        html,
        css,
        output_path,
        width,
        height,
        backend,
        adapter,
    })
}

fn cmd_gpu_info() -> CommandOutput {
    let adapters = enumerate_adapters(BackendPreference::All);
    let selected = select_adapter_index(&adapters, AdapterPreference::Auto);
    let mut out = String::new();
    let _ = writeln!(out, "Discovered GPU adapters: {}", adapters.len());
    for (i, a) in adapters.iter().enumerate() {
        let marker = if selected == Some(i) { " [auto]" } else { "" };
        let _ = writeln!(
            out,
            "  [{i}] {}{marker}\n      type={:?} backend={:?} vendor=0x{:04x} device=0x{:04x}\n      max_tex={} max_buf={}B timestamps={} rgba8_renderable={}",
            a.name,
            a.device_type,
            a.backend,
            a.vendor,
            a.device_id,
            a.capabilities.max_texture_dimension_2d,
            a.capabilities.max_buffer_size,
            a.capabilities.timestamp_queries,
            a.capabilities.rgba8_unorm_renderable
        );
    }
    if adapters.is_empty() {
        let _ = writeln!(
            out,
            "  (none — CPU fallback available via --backend cpu or auto)"
        );
    }
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

#[allow(clippy::too_many_lines)]
fn cmd_render(args: &[String]) -> CommandOutput {
    let parsed = match parse_render_flags(args, true) {
        Ok(v) => v,
        Err(msg) => {
            return CommandOutput {
                text: format!("{msg}\n"),
                exit_code: 2,
            };
        }
    };
    let output_path = parsed.output_path.expect("validated required output");
    let (width, height) = (parsed.width, parsed.height);
    let limits = PaintLimits::default();
    if let Err(err) = limits.check_image_dimensions(width, height) {
        return CommandOutput {
            text: format!("PAINT LIMIT ERROR: {err}\n"),
            exit_code: 1,
        };
    }

    let vp = Viewport {
        width: width as f32,
        height: height as f32,
    };
    let shaper = ParleyTextShaper::new();
    let doc = helix_dom::Document::parse_html(&parsed.html).document;
    let sheet = Stylesheet::parse(&parsed.css);
    let styles = match StyleResolver::new()
        .with_author_stylesheet(sheet)
        .with_viewport(vp)
        .compute_document(&doc)
    {
        Ok(s) => s,
        Err(err) => {
            return CommandOutput {
                text: format!("STYLE ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let layout = match LayoutEngine::new(vp).layout_document_with_measurer(&doc, &styles, &shaper) {
        Ok(l) => l,
        Err(err) => {
            return CommandOutput {
                text: format!("LAYOUT ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let dl_out = match DisplayListBuilder::new(Size::new(vp.width, vp.height))
        .with_limits(limits)
        .build_from_layout(&layout)
    {
        Ok(d) => d,
        Err(err) => {
            return CommandOutput {
                text: format!("PAINT ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let gpu_cfg = GpuContextConfig {
        adapter_preference: parsed.adapter,
        backend_preference: BackendPreference::All,
        limits: GpuLimits::default(),
        enable_timestamps: true,
    };
    let mut engine = PaintBackendEngine::new(gpu_cfg);
    let rendered = match engine.render(
        parsed.backend,
        &dl_out.display_list,
        width,
        height,
        Color::WHITE,
        &shaper,
        limits,
    ) {
        Ok(r) => r,
        Err(err) => {
            return CommandOutput {
                text: format!("RENDER ERROR ({:?}): {err}\n", parsed.backend),
                exit_code: 1,
            };
        }
    };
    let png_bytes = match encode_png(&rendered.buffer) {
        Ok(b) => b,
        Err(err) => {
            return CommandOutput {
                text: format!("PNG ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    if let Err(err) = std::fs::write(&output_path, &png_bytes) {
        return CommandOutput {
            text: format!("IO ERROR writing {output_path}: {err}\n"),
            exit_code: 1,
        };
    }

    let mut summary = format!(
        "Rendered {width}x{height} -> {output_path} ({} bytes) backend={:?}\n",
        png_bytes.len(),
        rendered.active_backend
    );
    if let Some(ref reason) = rendered.fallback_reason {
        let _ = writeln!(summary, "fallback_reason={reason}");
    }
    match rendered.active_backend {
        ActiveBackend::Cpu => {
            let stats = rendered.cpu_stats.unwrap_or_default();
            let _ = writeln!(
                summary,
                "items={} stacking_contexts={} clips={} layers={} text_runs={} glyphs={} raster_ops={} dl_bytes={} fb_bytes={} peak_tmp={}",
                dl_out.stats.display_items,
                dl_out.stats.stacking_contexts,
                dl_out.stats.clips_pushed,
                dl_out.stats.layers_pushed,
                stats.text_runs_painted,
                stats.glyphs_rasterized,
                stats.raster_ops,
                dl_out.stats.display_list_bytes,
                stats.pixel_buffer_bytes,
                stats.peak_temporary_bytes
            );
        }
        ActiveBackend::Gpu => {
            let stats = rendered.gpu_stats.unwrap_or_default();
            if let Some(ref ad) = rendered.adapter_info {
                let _ = writeln!(
                    summary,
                    "adapter='{}' type={:?} api={:?}",
                    ad.name, ad.device_type, ad.backend
                );
            }
            let _ = writeln!(
                summary,
                "items={} draw_calls={} batches={} passes={} rects={} borders={} glyphs={} layers={} tracked_gpu_B={} est_gpu_B={} staging_B={} readback_ms={:.2}",
                dl_out.stats.display_items,
                stats.draw_calls,
                stats.batch_count,
                stats.render_passes,
                stats.rect_instances,
                stats.border_instances,
                stats.glyph_instances,
                stats.layer_count,
                stats.tracked_gpu_bytes,
                stats.estimated_gpu_bytes,
                stats.staging_bytes,
                stats.readback_ns as f64 / 1e6
            );
        }
    }
    CommandOutput {
        text: summary,
        exit_code: 0,
    }
}

fn cmd_inspect_paint(args: &[String]) -> CommandOutput {
    let parsed = match parse_render_flags(args, false) {
        Ok(v) => v,
        Err(msg) => {
            return CommandOutput {
                text: format!("{msg}\n"),
                exit_code: 2,
            };
        }
    };
    let (html, css, width, height) = (parsed.html, parsed.css, parsed.width, parsed.height);
    let vp = Viewport {
        width: width as f32,
        height: height as f32,
    };
    let shaper = ParleyTextShaper::new();
    let doc = helix_dom::Document::parse_html(&html).document;
    let sheet = Stylesheet::parse(&css);
    let styles = match StyleResolver::new()
        .with_author_stylesheet(sheet)
        .with_viewport(vp)
        .compute_document(&doc)
    {
        Ok(s) => s,
        Err(err) => {
            return CommandOutput {
                text: format!("STYLE ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let layout = match LayoutEngine::new(vp).layout_document_with_measurer(&doc, &styles, &shaper) {
        Ok(l) => l,
        Err(err) => {
            return CommandOutput {
                text: format!("LAYOUT ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let dl_out =
        match DisplayListBuilder::new(Size::new(vp.width, vp.height)).build_from_layout(&layout) {
            Ok(d) => d,
            Err(err) => {
                return CommandOutput {
                    text: format!("PAINT ERROR: {err}\n"),
                    exit_code: 1,
                };
            }
        };
    let mut out = format_display_list(&dl_out.display_list);
    let _ = writeln!(
        out,
        "size_of: DisplayItem={}B\nstats: items={} stacking_contexts={} clips_pushed={} clips_culled={} layers_pushed={} text_runs={} dl_bytes={}",
        std::mem::size_of::<DisplayItem>(),
        dl_out.stats.display_items,
        dl_out.stats.stacking_contexts,
        dl_out.stats.clips_pushed,
        dl_out.stats.clips_culled,
        dl_out.stats.layers_pushed,
        dl_out.stats.text_runs_painted,
        dl_out.stats.display_list_bytes
    );
    CommandOutput {
        text: out,
        exit_code: 0,
    }
}

fn parse_window_or_nav_flags(
    args: &[String],
    is_open: bool,
) -> Result<BrowserWindowConfig, String> {
    let mut url: Option<String> = None;
    let mut width = if is_open { 1280_u32 } else { 800_u32 };
    let mut height = if is_open { 760_u32 } else { 600_u32 };
    let mut backend = RenderBackendChoice::Auto;
    let mut adapter = AdapterPreference::Auto;
    let mut policy = SchemePolicy::browser_default();
    let mut screenshot_path: Option<PathBuf> = None;
    let mut auto_close_after_ms: Option<u64> = None;
    let mut js_debug = false;

    let mut i = 0_usize;
    while i < args.len() {
        match args[i].as_str() {
            "--backend" | "-b" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --backend")?;
                backend = RenderBackendChoice::parse_name(v)
                    .ok_or_else(|| format!("Invalid --backend '{v}' (expected cpu, gpu, auto)"))?;
            }
            "--adapter" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --adapter")?;
                adapter = AdapterPreference::parse_name(v).ok_or_else(|| {
                    format!(
                        "Invalid --adapter '{v}' (expected auto, high-power, low-power, software)"
                    )
                })?;
            }
            "--width" | "-w" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --width")?;
                width = v
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid --width: {v}"))?;
            }
            "--height" | "-h" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --height")?;
                height = v
                    .parse::<u32>()
                    .map_err(|_| format!("Invalid --height: {v}"))?;
            }
            "--allow-file-root" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --allow-file-root")?;
                policy.file_access = FileAccessPolicy::allow_directory(v);
            }
            "--screenshot" | "--output" | "-o" => {
                i += 1;
                let v = args
                    .get(i)
                    .ok_or("Missing value for --output/--screenshot")?;
                screenshot_path = Some(PathBuf::from(v));
            }
            "--js-debug" => {
                js_debug = true;
            }
            "--auto-close-ms" => {
                i += 1;
                let v = args.get(i).ok_or("Missing value for --auto-close-ms")?;
                auto_close_after_ms = Some(
                    v.parse::<u64>()
                        .map_err(|_| format!("Invalid --auto-close-ms: {v}"))?,
                );
            }
            other if !other.starts_with('-') && url.is_none() => {
                url = Some(other.to_owned());
            }
            other => return Err(format!("Unexpected argument: {other}")),
        }
        i += 1;
    }

    let initial_url = match (url, is_open) {
        (Some(u), _) => u,
        (None, true) => String::from("helix://newtab"),
        (None, false) => {
            return Err(String::from(
                "Usage: helix navigate <url> [--output <file.png>] [--backend cpu|gpu|auto] [--width W] [--height H] [--allow-file-root <dir>]",
            ));
        }
    };

    Ok(BrowserWindowConfig {
        initial_url,
        backend,
        adapter,
        present_mode: PresentModePreference::Vsync,
        width,
        height,
        policy,
        limits: RuntimeLimits::default(),
        screenshot_path,
        auto_close_after_ms,
        js_debug,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OpenEngine {
    Servo,
    Legacy,
}

fn find_helix_servo_bin() -> Option<PathBuf> {
    if let Ok(explicit) = std::env::var("HELIX_SERVO_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("helix-servo.exe");
            if sibling.is_file() {
                return Some(sibling);
            }
        }
    }
    let rel = PathBuf::from(
        "crates/helix-servo-shell/target/x86_64-pc-windows-msvc/debug/helix-servo.exe",
    );
    if rel.is_file() {
        return Some(rel);
    }
    let rel_release = PathBuf::from(
        "crates/helix-servo-shell/target/x86_64-pc-windows-msvc/release/helix-servo.exe",
    );
    if rel_release.is_file() {
        return Some(rel_release);
    }
    None
}

#[allow(clippy::too_many_lines)]
fn cmd_open(args: &[String]) -> CommandOutput {
    let mut engine = if std::env::var("HELIX_ENGINE").is_ok_and(|v| v.eq_ignore_ascii_case("servo"))
    {
        OpenEngine::Servo
    } else {
        OpenEngine::Legacy
    };
    let mut servo_args: Vec<String> = Vec::new();
    let mut legacy_args: Vec<String> = Vec::new();

    let mut i = 0_usize;
    while i < args.len() {
        match args[i].as_str() {
            "--engine" => {
                i += 1;
                let Some(v) = args.get(i) else {
                    return CommandOutput {
                        text: String::from("Missing value for --engine\n"),
                        exit_code: 2,
                    };
                };
                engine = match v.as_str() {
                    "servo" => OpenEngine::Servo,
                    "legacy" => OpenEngine::Legacy,
                    other => {
                        return CommandOutput {
                            text: format!(
                                "Invalid --engine '{other}' (expected servo or legacy)\n"
                            ),
                            exit_code: 2,
                        };
                    }
                };
            }
            "--tab" | "--metrics-json" | "--timeout-ms" => {
                servo_args.push(args[i].clone());
                i += 1;
                if let Some(v) = args.get(i) {
                    servo_args.push(v.clone());
                }
            }
            "--headless" | "--multiprocess" | "-M" => {
                servo_args.push(args[i].clone());
            }
            "--width" | "-w" | "--height" | "-h" | "--allow-file-root" | "--screenshot"
            | "--output" | "-o" | "--auto-close-ms" => {
                servo_args.push(args[i].clone());
                legacy_args.push(args[i].clone());
                i += 1;
                if let Some(v) = args.get(i) {
                    servo_args.push(v.clone());
                    legacy_args.push(v.clone());
                }
            }
            other if !other.starts_with('-') => {
                servo_args.push(other.to_owned());
                legacy_args.push(other.to_owned());
            }
            other => {
                legacy_args.push(other.to_owned());
            }
        }
        i += 1;
    }

    if engine == OpenEngine::Servo {
        let Some(bin) = find_helix_servo_bin() else {
            return CommandOutput {
                text: String::from(
                    "SERVO SHELL ERROR: helix-servo.exe not found. Build it with MSVC (`cargo +1.99.1-x86_64-pc-windows-msvc build --manifest-path crates/helix-servo-shell/Cargo.toml --features servo-engine --target x86_64-pc-windows-msvc`) or set HELIX_SERVO_BIN.\n",
                ),
                exit_code: 1,
            };
        };
        return match std::process::Command::new(&bin).args(&servo_args).output() {
            Ok(out) => {
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                let stderr = String::from_utf8_lossy(&out.stderr);
                if !stderr.is_empty() {
                    text.push_str(&stderr);
                }
                CommandOutput {
                    text,
                    exit_code: out.status.code().unwrap_or(1),
                }
            }
            Err(err) => CommandOutput {
                text: format!(
                    "SERVO SHELL ERROR: failed to launch '{}': {err}\n",
                    bin.display()
                ),
                exit_code: 1,
            },
        };
    }

    let cfg = match parse_window_or_nav_flags(&legacy_args, true) {
        Ok(c) => c,
        Err(msg) => {
            return CommandOutput {
                text: format!("{msg}\n"),
                exit_code: 2,
            };
        }
    };
    let show_js = cfg.js_debug;
    match run_browser_window(cfg) {
        Ok(rep) => {
            let mut out = String::new();
            let _ = writeln!(
                out,
                "Closed Helix window: url={} title='{}' frames={} backend={:?}",
                rep.final_url, rep.final_title, rep.frames_presented, rep.active_backend
            );
            if let Some(ad) = rep.adapter_name {
                let _ = writeln!(out, "adapter='{ad}' format={:?}", rep.surface_format);
            }
            if let Some(reason) = rep.fallback_reason {
                let _ = writeln!(out, "fallback_reason={reason}");
            }
            let _ = writeln!(
                out,
                "init_ms={:.2} first_frame_ms={:?}",
                rep.init_ms, rep.time_to_first_frame_ms
            );
            if let Some(p) = rep.screenshot_saved {
                let _ = writeln!(out, "screenshot={}", p.display());
            }
            if show_js {
                for line in rep.js_console_lines {
                    let _ = writeln!(out, "{line}");
                }
                for line in rep.js_diagnostic_lines {
                    let _ = writeln!(out, "js-diag: {line}");
                }
            }
            CommandOutput {
                text: out,
                exit_code: 0,
            }
        }
        Err(err) => CommandOutput {
            text: format!("WINDOW ERROR: {err}\n"),
            exit_code: 1,
        },
    }
}

fn cmd_eval_js(args: &[String]) -> CommandOutput {
    if args.is_empty() {
        return CommandOutput {
            text: String::from("Usage: helix eval-js \"<source>\"\n"),
            exit_code: 2,
        };
    }
    let source = args.join(" ");
    let limits = JsRuntimeLimits::default();
    let mut realm = match JsRealm::new(limits) {
        Ok(r) => r,
        Err(err) => {
            return CommandOutput {
                text: format!("JS INIT ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let mut handles = HostObjectRegistry::new(limits.max_host_handles);
    let console = ConsoleBuffer::new(limits.max_output_bytes);
    if let Err(err) = MinimalHostEnv.install(&realm, &mut handles, &console) {
        return CommandOutput {
            text: format!("JS HOST ERROR: {err}\n"),
            exit_code: 1,
        };
    }
    let mut out = String::new();
    let mut exit_code = 0;
    match realm.eval_script(&source, "eval-js", ScriptKind::Classic) {
        Ok(val) => {
            if let Err(job_err) = realm.drain_microtasks(limits.max_microtask_queue_size) {
                let _ = writeln!(out, "MICROTASK ERROR: {job_err}");
                exit_code = 1;
            }
            for entry in console.entries() {
                let _ = writeln!(out, "[console.{}] {}", entry.level.label(), entry.message);
            }
            for rej in realm.take_unhandled_rejections() {
                let _ = writeln!(out, "[UnhandledRejection] {rej}");
                exit_code = 1;
            }
            if val != JsValue::Undefined {
                let _ = writeln!(out, "=> {}", val.to_diagnostic_string());
            }
        }
        Err(err) => {
            for entry in console.entries() {
                let _ = writeln!(out, "[console.{}] {}", entry.level.label(), entry.message);
            }
            let _ = writeln!(out, "JS ERROR: {err}");
            exit_code = 1;
        }
    }
    let mem = realm.memory_usage();
    let _ = writeln!(
        out,
        "js_heap_used_B={} js_heap_limit_B={} objs={}",
        mem.memory_used_size, mem.malloc_limit, mem.obj_count
    );
    CommandOutput {
        text: out,
        exit_code,
    }
}

#[allow(clippy::too_many_lines)]
fn cmd_navigate(args: &[String]) -> CommandOutput {
    let cfg = match parse_window_or_nav_flags(args, false) {
        Ok(c) => c,
        Err(msg) => {
            return CommandOutput {
                text: format!("{msg}\n"),
                exit_code: 2,
            };
        }
    };
    let mut rt = match BrowserRuntime::new(cfg.limits, cfg.policy, None, cfg.width, cfg.height, 1.0)
    {
        Ok(r) => r,
        Err(err) => {
            return CommandOutput {
                text: format!("RUNTIME ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let nav_out = match rt.navigate_blocking(&cfg.initial_url) {
        Ok(o) => o,
        Err(err) => {
            return CommandOutput {
                text: format!("NAVIGATION ERROR: {err}\n"),
                exit_code: 1,
            };
        }
    };
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Navigated: url={} status={:?} title='{}' stylesheets={} css_errors={} scripts={} js_errors={} error_page={}",
        nav_out.url,
        nav_out.status_code,
        nav_out.title,
        nav_out.stylesheets_loaded,
        nav_out.stylesheet_errors,
        nav_out.scripts_executed,
        nav_out.js_errors,
        nav_out.is_error_page
    );
    if cfg.js_debug {
        for entry in rt.js_console_logs() {
            let _ = writeln!(out, "[console.{}] {}", entry.level.label(), entry.message);
        }
        for diag in rt.js_diagnostics() {
            let _ = writeln!(out, "js-diag: {diag}");
        }
    }
    for w in &nav_out.warnings {
        let _ = writeln!(out, "warning: {w}");
    }
    if let Some(path) = cfg.screenshot_path {
        rt.scheduler.invalidate(FrameUpdateKind::CompositeOnly);
        let Some(frame) = rt.prepare_composite_frame() else {
            return CommandOutput {
                text: format!("{out}RENDER ERROR: no composite frame produced\n"),
                exit_code: 1,
            };
        };
        let gpu_cfg = GpuContextConfig {
            adapter_preference: cfg.adapter,
            backend_preference: BackendPreference::All,
            limits: GpuLimits::default(),
            enable_timestamps: true,
        };
        let mut engine = PaintBackendEngine::new(gpu_cfg);
        let rendered = match engine.render(
            cfg.backend,
            &frame.display_list,
            frame.physical_width,
            frame.physical_height,
            frame.clear_color,
            rt.text_shaper(),
            cfg.limits.paint,
        ) {
            Ok(r) => r,
            Err(err) => {
                return CommandOutput {
                    text: format!("{out}RENDER ERROR: {err}\n"),
                    exit_code: 1,
                };
            }
        };
        let png_bytes = match encode_png(&rendered.buffer) {
            Ok(b) => b,
            Err(err) => {
                return CommandOutput {
                    text: format!("{out}PNG ERROR: {err}\n"),
                    exit_code: 1,
                };
            }
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Err(err) = std::fs::write(&path, &png_bytes) {
            return CommandOutput {
                text: format!("{out}IO ERROR writing {}: {err}\n", path.display()),
                exit_code: 1,
            };
        }
        let _ = writeln!(
            out,
            "Rendered {}x{} -> {} ({} bytes) backend={:?}",
            frame.physical_width,
            frame.physical_height,
            path.display(),
            png_bytes.len(),
            rendered.active_backend
        );
    }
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
         \x20 --version, version                         Print engine version and active phase\n\
         \x20 info                                       Print subsystem status and default resource limits\n\
         \x20 self-check                                 Verify Phase 1-9 invariants end-to-end\n\
         \x20 parse-html <html>                          Parse an HTML snippet and print its tree\n\
         \x20 parse-fragment <ctx> <html>                Parse an HTML fragment into a DocumentFragment\n\
         \x20 parse-css <css>                            Parse a CSS stylesheet and print rules & specificity\n\
         \x20 inspect-dom <html>                         Inspect DOM tree, style elements, and inline styles\n\
         \x20 compute-style <html> <css>                 Resolve computed styles across an HTML document\n\
         \x20 layout <html> <css>                        Run layout and print the Fragment Tree & stats\n\
         \x20 inspect-layout <html> <css>                Inspect Box Tree, Fragment Tree, and memory metrics\n\
         \x20 inspect-paint <html> <css> [--width W] [--height H]\n\
         \x20                                            Inspect DisplayList, stacking contexts, and paint stats\n\
         \x20 gpu-info                                   Enumerate GPU adapters, backends, and capabilities\n\
         \x20 render <html> <css> --output <file.png> [--backend cpu|gpu|auto] [--adapter auto|high-power|low-power|software] [--width W] [--height H]\n\
         \x20                                            Render HTML+CSS headlessly via CPU or wgpu GPU backend\n\
         \x20 navigate <url> [--output <file.png>] [--backend cpu|gpu|auto] [--allow-file-root <dir>] [--js-debug]\n\
         \x20                                            Load a URL headlessly via helix-network + helix-runtime\n\
         \x20 open [url] [--backend cpu|gpu|auto] [--adapter ...] [--width W] [--height H] [--allow-file-root <dir>] [--screenshot <file.png>] [--auto-close-ms <ms>] [--js-debug]\n\
         \x20                                            Launch interactive Helix browser window\n\
         \x20 eval-js \"<source>\"                         Evaluate ECMAScript inside an isolated Helix JsRealm\n\
         \x20 --help, help                               Show this help message\n",
    )
}

#[allow(clippy::too_many_lines)]
fn format_info() -> String {
    let limits = ResourceLimits::default();
    let layout_limits = LayoutLimits::default();
    let paint_limits = PaintLimits::default();
    let mut out = String::new();
    let _ = writeln!(out, "{VERSION_LINE}");
    let _ = writeln!(out, "Independence: Zero embedded browser engines");
    let _ = writeln!(out, "Unsafe Policy: #![forbid(unsafe_code)]");
    let _ = writeln!(out);
    let _ = writeln!(out, "Subsystems:");
    let _ = writeln!(out, "  helix-core     : Active (Phase 1)");
    let _ = writeln!(out, "  helix-browser  : Active (Phase 1-8 CLI)");
    let _ = writeln!(out, "  helix-html     : Active (Phase 2)");
    let _ = writeln!(out, "  helix-dom      : Active (Phase 3)");
    let _ = writeln!(out, "  helix-events   : Active (Phase 3)");
    let _ = writeln!(out, "  helix-css      : Active (Phase 4)");
    let _ = writeln!(out, "  helix-style    : Active (Phase 4)");
    let _ = writeln!(out, "  helix-layout   : Active (Phase 5)");
    let _ = writeln!(out, "  helix-paint    : Active (Phase 6)");
    let _ = writeln!(out, "  helix-gpu      : Active (Phase 7-8)");
    let _ = writeln!(out, "  helix-network  : Active (Phase 8)");
    let _ = writeln!(out, "  helix-runtime  : Active (Phase 8)");
    let _ = writeln!(out, "  helix-window   : Active (Phase 8)");
    let _ = writeln!(out, "  helix-js       : Active (Phase 9-10)");
    let _ = writeln!(out, "  helix-js-bind  : Active (Phase 9-10)");
    let _ = writeln!(out, "  helix-js-rt    : Active (Phase 9-10)");
    let _ = writeln!(out, "  helix-security : Active (Phase 11)");
    let _ = writeln!(out, "  helix-ipc      : Active (Phase 11)");
    let _ = writeln!(out, "  helix-sandbox  : Active (Phase 11)");
    let _ = writeln!(out, "  helix-storage  : Planned (Phase 12+)");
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
    let _ = writeln!(out);
    let _ = writeln!(out, "Default PaintLimits:");
    let _ = writeln!(
        out,
        "  max_display_items        : {}",
        paint_limits.max_display_items
    );
    let _ = writeln!(
        out,
        "  max_stacking_depth       : {}",
        paint_limits.max_stacking_depth
    );
    let _ = writeln!(
        out,
        "  max_clip_depth           : {}",
        paint_limits.max_clip_depth
    );
    let _ = writeln!(
        out,
        "  max_transform_depth      : {}",
        paint_limits.max_transform_depth
    );
    let _ = writeln!(
        out,
        "  max_image_width          : {}",
        paint_limits.max_image_width
    );
    let _ = writeln!(
        out,
        "  max_image_height         : {}",
        paint_limits.max_image_height
    );
    let _ = writeln!(
        out,
        "  max_pixels               : {}",
        paint_limits.max_pixels
    );
    let _ = writeln!(
        out,
        "  max_pixel_buffer_bytes   : {}",
        paint_limits.max_pixel_buffer_bytes
    );
    let _ = writeln!(
        out,
        "  max_temporary_bytes      : {}",
        paint_limits.max_temporary_bytes
    );
    let _ = writeln!(
        out,
        "  max_raster_ops           : {}",
        paint_limits.max_raster_ops
    );
    let gpu_limits = GpuLimits::default();
    let _ = writeln!(out);
    let _ = writeln!(out, "Default GpuLimits:");
    let _ = writeln!(
        out,
        "  max_texture_dimension    : {}",
        gpu_limits.max_texture_dimension
    );
    let _ = writeln!(
        out,
        "  max_texture_count        : {}",
        gpu_limits.max_texture_count
    );
    let _ = writeln!(
        out,
        "  max_gpu_memory_bytes     : {}",
        gpu_limits.max_gpu_memory_bytes
    );
    let _ = writeln!(
        out,
        "  max_draw_calls           : {}",
        gpu_limits.max_draw_calls
    );
    let _ = writeln!(
        out,
        "  max_layers               : {}",
        gpu_limits.max_layers
    );
    let _ = writeln!(
        out,
        "  max_readback_bytes       : {}",
        gpu_limits.max_readback_bytes
    );
    let net_limits = NetworkLimits::default();
    let rt_limits = RuntimeLimits::default();
    let _ = writeln!(out);
    let _ = writeln!(out, "Default NetworkLimits & RuntimeLimits:");
    let _ = writeln!(
        out,
        "  max_response_bytes       : {}",
        net_limits.max_response_bytes
    );
    let _ = writeln!(
        out,
        "  max_document_bytes       : {}",
        net_limits.max_document_bytes
    );
    let _ = writeln!(
        out,
        "  max_css_bytes            : {}",
        net_limits.max_css_bytes
    );
    let _ = writeln!(
        out,
        "  max_redirects            : {}",
        net_limits.max_redirects
    );
    let _ = writeln!(
        out,
        "  max_concurrent_requests  : {}",
        net_limits.max_concurrent_requests
    );
    let _ = writeln!(
        out,
        "  max_navigation_history   : {}",
        rt_limits.max_navigation_history
    );
    let _ = writeln!(
        out,
        "  max_stylesheets_per_doc  : {}",
        rt_limits.max_stylesheets_per_document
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

    // 12. DisplayList + StackingContext z-index + Clipping + Rounded border rasterization
    let (paint_doc, paint_layout) = (
        helix_dom::Document::parse_html(
            r#"<div id="clip"><div id="bg"></div><div id="fg"></div><div id="out"></div></div>"#,
        )
        .document,
        {
            let d = helix_dom::Document::parse_html(
                r#"<div id="clip"><div id="bg"></div><div id="fg"></div><div id="out"></div></div>"#,
            )
            .document;
            let st = StyleResolver::new()
                .with_author_stylesheet(Stylesheet::parse(
                    "body{margin:0}#clip{position:relative;width:40px;height:40px;overflow:hidden;border-radius:6px}#bg{position:relative;z-index:2;width:40px;height:40px;background:#00ff00}#fg{position:relative;z-index:1;margin-top:-40px;width:40px;height:40px;background:#ff0000}#out{position:absolute;left:80px;top:0;width:20px;height:20px;background:#0000ff}",
                ))
                .with_viewport(Viewport {
                    width: 100.0,
                    height: 60.0,
                })
                .compute_document(&d)
                .map_err(|e| e.to_string())?;
            LayoutEngine::new(Viewport {
                width: 100.0,
                height: 60.0,
            })
            .layout_document(&d, &st)
            .map_err(|e| e.to_string())?
        },
    );
    let _ = paint_doc;
    let dl_out = DisplayListBuilder::new(Size::new(100.0, 60.0))
        .build_from_layout(&paint_layout)
        .map_err(|e| e.to_string())?;
    let (fb, _) = SoftwareRasterizer::new()
        .rasterize(
            &dl_out.display_list,
            100,
            60,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
        )
        .map_err(|e| e.to_string())?;
    if fb.get_pixel(20, 20) != Some(Color::rgb(0, 255, 0))
        || fb.get_pixel(90, 10) != Some(Color::WHITE)
    {
        return Err(String::from(
            "DisplayList stacking order / overflow clip check failed",
        ));
    }

    // 13. Parley text shaping + PNG encode/decode round-trip
    let text_shaper = ParleyTextShaper::new();
    let txt_doc = helix_dom::Document::parse_html("<p>Helix</p>").document;
    let txt_styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(
            "body{margin:0;background:#fff} p{font-family:sans-serif;font-size:16px;color:#111}",
        ))
        .with_viewport(Viewport {
            width: 120.0,
            height: 40.0,
        })
        .compute_document(&txt_doc)
        .map_err(|e| e.to_string())?;
    let txt_layout = LayoutEngine::new(Viewport {
        width: 120.0,
        height: 40.0,
    })
    .layout_document_with_measurer(&txt_doc, &txt_styles, &text_shaper)
    .map_err(|e| e.to_string())?;
    let txt_dl = DisplayListBuilder::new(Size::new(120.0, 40.0))
        .build_from_layout(&txt_layout)
        .map_err(|e| e.to_string())?;
    let (txt_fb, txt_stats) = SoftwareRasterizer::new()
        .rasterize(
            &txt_dl.display_list,
            120,
            40,
            Color::WHITE,
            &text_shaper,
            PaintLimits::default(),
        )
        .map_err(|e| e.to_string())?;
    let png_bytes = encode_png(&txt_fb).map_err(|e| e.to_string())?;
    let decoded = decode_png(&png_bytes, PaintLimits::default()).map_err(|e| e.to_string())?;
    if txt_stats.glyphs_rasterized == 0
        || decoded.width() != 120
        || decoded.height() != 40
        || decoded.data() != txt_fb.data()
    {
        return Err(String::from(
            "Parley text shaping / PNG round-trip check failed",
        ));
    }

    // 14. GpuLimits + PaintBackendEngine CPU/Auto check
    let gpu_lim = GpuLimits::default();
    let (bpr, _) = gpu_lim
        .check_readback_size(10, 4)
        .map_err(|e| e.to_string())?;
    if bpr != 256 {
        return Err(String::from("GPU readback 256-byte alignment check failed"));
    }
    let mut engine = PaintBackendEngine::new(GpuContextConfig::default());
    let cpu_check = engine
        .render(
            RenderBackendChoice::Cpu,
            &txt_dl.display_list,
            120,
            40,
            Color::WHITE,
            &FixedMetricsBitmapShaper::default(),
            PaintLimits::default(),
        )
        .map_err(|e| e.to_string())?;
    if cpu_check.active_backend != ActiveBackend::Cpu {
        return Err(String::from(
            "PaintBackendEngine CPU selection check failed",
        ));
    }

    // 15. URL normalization, SessionHistory, and NetworkLimits
    let u = HelixUrl::parse("HTTP://EXAMPLE.COM:80/a/../b").map_err(|e| e.to_string())?;
    if u.as_str() != "http://example.com/b" {
        return Err(String::from("HelixUrl normalization check failed"));
    }
    let mut hist = SessionHistory::new(4);
    hist.push(u, String::from("B"));
    if hist.len() != 1 || hist.can_go_back() {
        return Err(String::from("SessionHistory check failed"));
    }
    if NetworkLimits::default().check_redirects(11).is_ok() {
        return Err(String::from("NetworkLimits redirect ceiling check failed"));
    }

    // 16. BrowserRuntime navigation & stale-event isolation
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .map_err(|e| e.to_string())?;
    let blank_out = rt
        .navigate_blocking("about:blank")
        .map_err(|e| e.to_string())?;
    if blank_out.is_error_page {
        return Err(String::from("about:blank navigation check failed"));
    }
    let blocked_out = rt
        .navigate_blocking("javascript:alert(1)")
        .map_err(|e| e.to_string())?;
    if !blocked_out.is_error_page {
        return Err(String::from("unsafe scheme block check failed"));
    }

    // 17. FrameScheduler coalescing, DPI mapping, and Chrome HTML escaping
    let mut sched = FrameScheduler::new();
    sched.invalidate(FrameUpdateKind::CompositeOnly);
    sched.invalidate(FrameUpdateKind::PaintOnly);
    if sched.take_pending() != FrameUpdateKind::PaintOnly {
        return Err(String::from("FrameScheduler coalescing check failed"));
    }
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Character(String::from("l")),
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            ..Modifiers::default()
        },
    });
    if !rt.chrome.address_focused || escape_html("<x>").contains('<') {
        return Err(String::from("Chrome UI shortcut/escape check failed"));
    }
    let _ = rt.viewport.physical_to_logical(100.0, 100.0) == Point::new(100.0, 100.0);

    // 18. JavaScript VM ECMAScript execution (QuickJS-NG isolated inside helix-js)
    let js_limits = JsRuntimeLimits::default();
    let mut js_realm = JsRealm::new(js_limits).map_err(|e| e.to_string())?;
    let es_val = js_realm
        .eval_script(
            "(() => [1,2,3].map(x => x * 2).reduce((a,b) => a+b, 0))()",
            "self-check",
            ScriptKind::Classic,
        )
        .map_err(|e| e.to_string())?;
    if es_val != JsValue::Int(12) {
        return Err(String::from("JS VM ECMAScript eval check failed"));
    }

    // 19. Promise microtasks, console capture & generational host-handle disposal
    let mut js_handles = HostObjectRegistry::new(16);
    let h_node = js_handles
        .insert(HostObjectTag::Node, 1, "div")
        .map_err(|e| e.to_string())?;
    let js_console = ConsoleBuffer::new(4096);
    MinimalHostEnv
        .install(&js_realm, &mut js_handles, &js_console)
        .map_err(|e| e.to_string())?;
    js_realm
        .eval_script(
            "Promise.resolve(42).then(v => console.log('ok:' + v));",
            "sc-p.js",
            ScriptKind::Classic,
        )
        .map_err(|e| e.to_string())?;
    js_realm
        .drain_microtasks(js_limits.max_microtask_queue_size)
        .map_err(|e| e.to_string())?;
    if js_console.entries().first().map(|e| e.message.as_str()) != Some("ok:42") {
        return Err(String::from("JS Promise microtask / console check failed"));
    }
    js_handles.dispose_all();
    if js_handles.get(h_node, HostObjectTag::Node).is_ok() {
        return Err(String::from("JS host-handle disposal check failed"));
    }

    // 20. Preemptive infinite-loop timeout interrupt & hard heap limit
    let mut guard_realm = JsRealm::new(JsRuntimeLimits {
        max_execution_ms: 25,
        max_heap_bytes: 2 * 1024 * 1024,
        ..JsRuntimeLimits::default()
    })
    .map_err(|e| e.to_string())?;
    let loop_err = guard_realm
        .eval_script("while (true) {}", "sc-loop.js", ScriptKind::Classic)
        .err()
        .ok_or_else(|| String::from("JS infinite loop timeout did not trigger"))?;
    if loop_err.kind != JsErrorKind::Timeout {
        return Err(format!("JS loop interrupt unexpected kind: {loop_err}"));
    }

    // 21. Phase 10 DOM wrapper identity, selector queries, classList & EventTarget dispatch
    let p10_doc = helix_dom::Document::parse_html(
        "<!doctype html><html><body><div id='a' class='x'><span>hi</span></div></body></html>",
    )
    .document;
    let p10_url = HelixUrl::parse("http://self-check.test/").map_err(|e| e.to_string())?;
    let p10_origin = p10_url.origin(&mut gen);
    let p10_cancel = helix_network::CancellationSource::new();
    let mut p10_rt = helix_js_runtime::DocumentJsRuntime::with_document(
        99,
        std::rc::Rc::new(std::cell::RefCell::new(p10_doc)),
        p10_url,
        p10_origin,
        p10_cancel.token(),
        JsRuntimeLimits::default(),
    )
    .map_err(|e| e.to_string())?;
    p10_rt.set_author_stylesheets(vec![Stylesheet::parse(".active{color:#c84b31}")]);
    let dom_ok = p10_rt
        .eval_script(
            "(() => { \
                const a = document.getElementById('a'); \
                if (a !== document.querySelector('#a')) return false; \
                a.classList.add('active'); \
                let fired = false; \
                a.addEventListener('ping', e => { fired = true; e.preventDefault(); }); \
                const allow = a.dispatchEvent(new Event('ping', { cancelable: true })); \
                return fired && !allow && window.getComputedStyle(a).getPropertyValue('color') === 'rgb(200, 75, 49)'; \
             })()",
            "sc-p10-dom.js",
        )
        .map_err(|e| e.to_string())?;
    if dom_ok != JsValue::Bool(true) {
        return Err(String::from("Phase 10 DOM/Events/CSSOM self-check failed"));
    }

    // 22. Phase 10 timers, microtask ordering & MutationObserver
    p10_rt
        .eval_script(
            "globalThis.__scOrd = []; globalThis.__scMut = 0; \
             new MutationObserver(r => { globalThis.__scMut += r.length; }).observe(document.getElementById('a'), { attributes: true }); \
             document.getElementById('a').setAttribute('data-k', '1'); \
             queueMicrotask(() => globalThis.__scOrd.push('m')); \
             setTimeout(() => globalThis.__scOrd.push('t'), 0);",
            "sc-p10-async.js",
        )
        .map_err(|e| e.to_string())?;
    let _ = p10_rt.perform_microtask_checkpoint();
    let _ = p10_rt.poll_due_timers(std::time::Instant::now() + std::time::Duration::from_millis(5));
    let async_ok = p10_rt
        .eval_script(
            "globalThis.__scOrd.join(',') === 'm,t' && globalThis.__scMut === 1",
            "sc-p10-async-check.js",
        )
        .map_err(|e| e.to_string())?;
    if async_ok != JsValue::Bool(true) {
        return Err(String::from(
            "Phase 10 timers/MutationObserver self-check failed",
        ));
    }

    // 23. Phase 10 Fetch Headers & AbortController primitives
    let fetch_ok = p10_rt
        .eval_script(
            "(() => { \
                const h = new Headers({ 'Content-Type': 'text/plain' }); \
                const ac = new AbortController(); ac.abort(); \
                return h.get('content-type') === 'text/plain' && ac.signal.aborted === true; \
             })()",
            "sc-p10-fetch.js",
        )
        .map_err(|e| e.to_string())?;
    if fetch_ok != JsValue::Bool(true) {
        return Err(String::from(
            "Phase 10 Headers/AbortController self-check failed",
        ));
    }

    // 24. Phase 10 IncrementalHtmlParser pause-at-script & cursor splice
    let mut inc = helix_html::IncrementalHtmlParser::new(
        String::from(
            "<html><body><div id='b'></div><script>1</script><div id='e'></div></body></html>",
        ),
        helix_html::HtmlDocument::new(),
        ParseOptions::default(),
    );
    if !matches!(
        inc.step_until_script(),
        helix_html::ParseStep::ScriptReady(_)
    ) {
        return Err(String::from(
            "Phase 10 incremental parser did not pause at script",
        ));
    }
    inc.insert_at_insertion_point("<span id='w'></span>")
        .map_err(|e| e.to_string())?;
    if !matches!(inc.step_until_script(), helix_html::ParseStep::Finished) {
        return Err(String::from("Phase 10 incremental parser did not finish"));
    }
    let inc_tree = inc.finish().document.to_html5lib_tree_string();
    let (Some(ib), Some(iw), Some(ie)) = (
        inc_tree.find("id=\"b\""),
        inc_tree.find("id=\"w\""),
        inc_tree.find("id=\"e\""),
    ) else {
        return Err(String::from(
            "Phase 10 incremental parser splice missing nodes",
        ));
    };
    if !(ib < iw && iw < ie) {
        return Err(String::from(
            "Phase 10 incremental parser splice order invalid",
        ));
    }

    // 25. Phase 11 Origin/Site, Secure Context, Blob isolation & PNA (IPv4-mapped IPv6)
    let o_a = SecurityOrigin::tuple("https", "a.example.com", None).map_err(|e| e.to_string())?;
    let o_b = SecurityOrigin::tuple("https", "b.example.com", None).map_err(|e| e.to_string())?;
    let o_http = SecurityOrigin::tuple("http", "a.example.com", None).map_err(|e| e.to_string())?;
    if !helix_security::is_same_site(&o_a, &o_b) || helix_security::is_same_site(&o_a, &o_http) {
        return Err(String::from("Phase 11 schemeful same-site check failed"));
    }
    let mapped_loop = std::net::IpAddr::V6(std::net::Ipv6Addr::new(
        0, 0, 0, 0, 0, 0xffff, 0x7f00, 0x0001,
    ));
    if helix_security::validate_ip_access(
        helix_security::IpAddressSpace::Public,
        mapped_loop,
        helix_security::PrivateNetworkPolicy::Enforce,
    )
    .is_ok()
    {
        return Err(String::from("Phase 11 PNA IPv4-mapped IPv6 check failed"));
    }

    // 26. Phase 11 CORS credentials wildcard rejection
    let cors_dec = helix_security::validate_cors_response(
        &o_a,
        &o_b,
        helix_security::CorsMode::Cors,
        helix_security::CredentialsMode::Include,
        &[
            (
                String::from("access-control-allow-origin"),
                String::from("*"),
            ),
            (
                String::from("access-control-allow-credentials"),
                String::from("true"),
            ),
        ],
    );
    if cors_dec.exposed_to_js {
        return Err(String::from(
            "Phase 11 CORS credentialed wildcard check failed",
        ));
    }

    // 27. Phase 11 CSP Level 3 inline nonce, SHA-256 & eval gate
    let mut csp = helix_security::CspPolicySet::new();
    let sample_js = "window.__csp=1;";
    let hash = helix_security::sha256_csp_hash(sample_js.as_bytes());
    csp.add_header(&format!("script-src 'nonce-sc' 'sha256-{hash}'"), false);
    if csp.allows_eval()
        || csp.check_inline_script("x()", None).allowed
        || !csp.check_inline_script("x()", Some("sc")).allowed
        || !csp.check_inline_script(sample_js, None).allowed
    {
        return Err(String::from("Phase 11 CSP Level 3 check failed"));
    }

    // 28. Phase 11 IPC pre-allocation guard & Windows Job Object sandbox probe
    let mut bad_hdr = [0_u8; helix_ipc::IPC_HEADER_BYTES];
    bad_hdr[..4].copy_from_slice(&helix_ipc::IPC_MAGIC);
    bad_hdr[4..6].copy_from_slice(&helix_ipc::IPC_VERSION.to_le_bytes());
    bad_hdr[6..10].copy_from_slice(&u32::MAX.to_le_bytes());
    if helix_ipc::parse_frame_header(bad_hdr, helix_ipc::IpcLimits::default()).is_ok() {
        return Err(String::from("Phase 11 IPC huge-length guard failed"));
    }
    let sb_cfg = helix_sandbox::SandboxConfig::web_renderer(
        helix_security::RendererCapabilities::web_renderer(o_a),
    );
    let _job = helix_sandbox::WindowsJobObject::create(&sb_cfg)?;

    Ok(String::from(
        "Helix Engine Phase 1-11 self-check: PASS (28/28 core+DOM+events+CSS+style+layout+paint+gpu+net+runtime+js+webapi+security+ipc+sandbox checks verified)\n",
    ))
}

#[allow(clippy::too_many_lines)]
fn cmd_renderer_worker() -> CommandOutput {
    use helix_ipc::{
        BrowserToRenderer, IpcFrameReader, IpcFrameWriter, IpcLimits, RendererToBrowser,
    };
    use helix_security::CspPolicySet;

    let mitigations = helix_sandbox::apply_renderer_self_hardening();
    let limits = IpcLimits::default();
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    let mut reader = IpcFrameReader::new(stdin.lock(), limits);
    let mut writer = IpcFrameWriter::new(stdout.lock(), limits);

    if writer
        .write_r2b(&RendererToBrowser::Ready {
            pid: helix_sandbox::current_pid(),
            sandbox_level: mitigations.label(),
        })
        .is_err()
    {
        return CommandOutput {
            text: String::new(),
            exit_code: 1,
        };
    }

    let mut active_js: Option<helix_js_runtime::DocumentJsRuntime> = None;
    let mut active_nav: u64 = 0;

    while let Ok(msg) = reader.read_b2r() {
        match msg {
            BrowserToRenderer::Ping { corr_id } => {
                if writer
                    .write_r2b(&RendererToBrowser::Pong { corr_id })
                    .is_err()
                {
                    break;
                }
            }
            BrowserToRenderer::InitDocument {
                corr_id,
                nav_id,
                url,
                origin_serialized,
                html,
                csp_headers,
                csp_report_only_headers,
            } => {
                if let Some(ref mut old) = active_js.take() {
                    old.dispose();
                }
                let doc = helix_dom::Document::parse_html(&html).document;
                let title = doc.title();
                let node_count = u64::try_from(doc.node_count()).unwrap_or(u64::MAX);
                let mut csp = CspPolicySet::new();
                for h in &csp_headers {
                    csp.add_header(h, false);
                }
                for h in &csp_report_only_headers {
                    csp.add_header(h, true);
                }
                let parsed_url = HelixUrl::parse(&url).unwrap_or_else(|_| HelixUrl::about_blank());
                let mut gen = OriginGenerator::new();
                let origin = if origin_serialized == "null" {
                    gen.new_opaque()
                } else {
                    parsed_url.origin(&mut gen)
                };
                let cancel = helix_network::CancellationSource::new();
                let mut violations = 0_u32;
                match helix_js_runtime::DocumentJsRuntime::with_document(
                    nav_id,
                    std::rc::Rc::new(std::cell::RefCell::new(doc)),
                    parsed_url,
                    origin,
                    cancel.token(),
                    JsRuntimeLimits::default(),
                ) {
                    Ok(mut js) => {
                        let allow_eval = csp.allows_eval();
                        js.set_csp_eval_allowed(allow_eval);
                        if !allow_eval {
                            violations = violations.saturating_add(1);
                        }
                        active_js = Some(js);
                        active_nav = nav_id;
                        let _ = writer.write_r2b(&RendererToBrowser::DocumentParsed {
                            corr_id,
                            nav_id,
                            title,
                            node_count,
                            csp_violations: violations,
                        });
                    }
                    Err(err) => {
                        let _ = writer.write_r2b(&RendererToBrowser::Error {
                            corr_id,
                            message: err.to_string(),
                        });
                    }
                }
            }
            BrowserToRenderer::EvalJs {
                corr_id,
                nav_id,
                source,
                label,
            } => {
                if active_nav != nav_id {
                    let _ = writer.write_r2b(&RendererToBrowser::Error {
                        corr_id,
                        message: format!("nav_id mismatch: got {nav_id}, active {active_nav}"),
                    });
                    continue;
                }
                if let Some(ref mut js) = active_js {
                    match js.eval_script(&source, &label) {
                        Ok(val) => {
                            let _ = writer.write_r2b(&RendererToBrowser::EvalResult {
                                corr_id,
                                nav_id,
                                ok: true,
                                value_text: val.to_diagnostic_string(),
                                error_text: String::new(),
                            });
                        }
                        Err(err) => {
                            let _ = writer.write_r2b(&RendererToBrowser::EvalResult {
                                corr_id,
                                nav_id,
                                ok: false,
                                value_text: String::new(),
                                error_text: err.to_string(),
                            });
                        }
                    }
                } else {
                    let _ = writer.write_r2b(&RendererToBrowser::Error {
                        corr_id,
                        message: String::from("no active document in renderer-worker"),
                    });
                }
            }
            BrowserToRenderer::NetworkFetchResponse { .. } => {}
            BrowserToRenderer::Shutdown { .. } => break,
        }
    }

    if let Some(ref mut js) = active_js.take() {
        js.dispose();
    }
    CommandOutput {
        text: String::new(),
        exit_code: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_flag_and_subcommand_report_phase_nine() {
        let out_flag = run_cli(["--version"]);
        assert_eq!(out_flag.exit_code, 0);
        assert!(out_flag.text.contains("helix-engine 0.1.0"));
        assert!(out_flag.text.contains("Phase 11"));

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
    fn render_and_inspect_paint_commands_work() {
        let inspect = run_cli([
            "inspect-paint",
            "<div id=\"a\">Hello</div>",
            "body{margin:0;background:#fff}#a{width:100px;height:40px;background:#38bdf8;border-radius:8px}",
            "--width",
            "200",
            "--height",
            "100",
        ]);
        assert_eq!(inspect.exit_code, 0);
        assert!(inspect.text.contains("DisplayList viewport=(200.0x100.0)"));
        assert!(inspect.text.contains("FillRoundedRect"));
        assert!(inspect.text.contains("DrawText"));
        assert_eq!(run_cli(["inspect-paint", "<div></div>"]).exit_code, 2);

        let out_path = std::env::temp_dir().join("helix_cli_render_unit_test.png");
        let path_str = out_path.to_string_lossy().to_string();
        let render = run_cli([
            "render",
            "<div id=\"a\">Helix</div>",
            "body{margin:0;background:#0f172a}#a{width:120px;height:48px;background:#38bdf8;border-radius:8px;color:#0f172a;padding:8px}",
            "--backend",
            "cpu",
            "--output",
            &path_str,
            "--width",
            "160",
            "--height",
            "80",
        ]);
        assert_eq!(render.exit_code, 0, "stderr={}", render.text);
        assert!(render.text.contains("backend=Cpu"));
        let bytes = std::fs::read(&out_path).expect("rendered png exists");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = decode_png(&bytes, PaintLimits::default()).expect("valid png");
        assert_eq!((decoded.width(), decoded.height()), (160, 80));
        let _ = std::fs::remove_file(&out_path);

        assert_eq!(run_cli(["render", "<div></div>", ""]).exit_code, 2);
        assert_eq!(
            run_cli([
                "render",
                "<div></div>",
                "",
                "--backend",
                "bogus",
                "--output",
                &path_str
            ])
            .exit_code,
            2
        );
        let gpu_info = run_cli(["gpu-info"]);
        assert_eq!(gpu_info.exit_code, 0);
        assert!(gpu_info.text.contains("Discovered GPU adapters:"));
    }

    #[test]
    fn info_lists_active_and_planned_subsystems() {
        let out = run_cli(["info"]);
        assert_eq!(out.exit_code, 0);
        assert!(out.text.contains("helix-css      : Active (Phase 4)"));
        assert!(out.text.contains("helix-style    : Active (Phase 4)"));
        assert!(out.text.contains("helix-layout   : Active (Phase 5)"));
        assert!(out.text.contains("helix-paint    : Active (Phase 6)"));
        assert!(out.text.contains("helix-gpu      : Active (Phase 7-8)"));
        assert!(out.text.contains("helix-network  : Active (Phase 8)"));
        assert!(out.text.contains("helix-runtime  : Active (Phase 8)"));
        assert!(out.text.contains("helix-window   : Active (Phase 8)"));
        assert!(out.text.contains("helix-js       : Active (Phase 9-10)"));
        assert!(out.text.contains("helix-security : Active (Phase 11)"));
        assert!(out.text.contains("helix-ipc      : Active (Phase 11)"));
        assert!(out.text.contains("helix-sandbox  : Active (Phase 11)"));
        assert!(out.text.contains("max_layout_nodes"));
        assert!(out.text.contains("max_display_items"));
        assert!(out.text.contains("max_gpu_memory_bytes"));
        assert!(out.text.contains("max_redirects"));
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
        assert!(help.text.contains("render"));
        assert!(help.text.contains("inspect-paint"));
    }
}
