//! CLI dispatch and Phase 1 self-check routines for Helix Engine.

#![forbid(unsafe_code)]

use std::fmt::Write as _;

use helix_core::{
    Arena, Color, Diagnostic, DiagnosticSink, EdgeSizes, OriginGenerator, Rect, ResourceLimits,
    SecurityOrigin, Severity, Span, StringInterner, Subsystem,
};
use helix_dom::parse_html_fragment_standalone;
use helix_events::{AddEventListenerOptions, Event, EventInit, ListenerId};
use helix_html::{parse_document, FragmentContext, Namespace, ParseOptions, TreeSink};

const VERSION_LINE: &str = "helix-engine 0.1.0 (Phase 3: DOM & Events)";

/// Result of running a `helix` CLI command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutput {
    /// Text printed to stdout or stderr.
    pub text: String,
    /// Process exit code (`0` on success).
    pub exit_code: i32,
}

/// Executes a CLI invocation given arguments after the executable name.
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
        "parse-html" => {
            if collected.len() < 2 {
                return CommandOutput {
                    text: String::from("Usage: helix parse-html <html>\n"),
                    exit_code: 2,
                };
            }
            let input = collected[1..].join(" ");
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
        "parse-fragment" => {
            if collected.len() < 3 {
                return CommandOutput {
                    text: String::from("Usage: helix parse-fragment <context-tag> <html>\n"),
                    exit_code: 2,
                };
            }
            let raw_ctx = &collected[1];
            let ctx = if let Some(name) = raw_ctx.strip_prefix("svg:") {
                FragmentContext::new(name, Namespace::Svg)
            } else if let Some(name) = raw_ctx.strip_prefix("math:") {
                FragmentContext::new(name, Namespace::MathMl)
            } else {
                FragmentContext::html(raw_ctx)
            };
            let input = collected[2..].join(" ");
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
        other => CommandOutput {
            text: format!("Unknown command: {other}\n\n{}", format_help()),
            exit_code: 2,
        },
    }
}

fn format_help() -> String {
    String::from(
        "Usage: helix <command>\n\
         \n\
         Commands:\n\
         \x20 --version, version   Print engine version and active phase\n\
         \x20 info                 Print subsystem status and default resource limits\n\
         \x20 self-check           Verify Phase 1 helix-core invariants end-to-end\n\
         \x20 parse-html <html>    Parse an HTML snippet and print its tree\n\
         \x20 parse-fragment <ctx> <html>  Parse an HTML fragment into a DocumentFragment\n\
         \x20 --help, help         Show this help message\n",
    )
}

fn format_info() -> String {
    let limits = ResourceLimits::default();
    let mut out = String::new();
    let _ = writeln!(out, "{VERSION_LINE}");
    let _ = writeln!(out, "Independence: Zero embedded browser engines");
    let _ = writeln!(out, "Unsafe Policy: #![forbid(unsafe_code)]");
    let _ = writeln!(out);
    let _ = writeln!(out, "Subsystems:");
    let _ = writeln!(out, "  helix-core     : Active (Phase 1)");
    let _ = writeln!(out, "  helix-browser  : Active (Phase 1-3 CLI)");
    let _ = writeln!(out, "  helix-html     : Active (Phase 2)");
    let _ = writeln!(out, "  helix-dom      : Active (Phase 3)");
    let _ = writeln!(out, "  helix-events   : Active (Phase 3)");
    let _ = writeln!(out, "  helix-css      : Planned (Phase 4)");
    let _ = writeln!(out, "  helix-style    : Planned (Phase 4)");
    let _ = writeln!(out, "  helix-layout   : Planned (Phase 5)");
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
    out
}

/// Runs an end-to-end Phase 1 verification exercising every `helix-core` primitive.
///
/// # Errors
///
/// Returns a descriptive failure string if any invariant check fails.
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

    Ok(String::from(
        "Helix Engine Phase 1-3 self-check: PASS (7/7 core+DOM+events checks verified)\n",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_flag_and_subcommand_report_phase_one() {
        let out_flag = run_cli(["--version"]);
        assert_eq!(out_flag.exit_code, 0);
        assert!(out_flag.text.contains("helix-engine 0.1.0"));
        assert!(out_flag.text.contains("Phase 3"));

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
    fn info_lists_active_and_planned_subsystems() {
        let out = run_cli(["info"]);
        assert_eq!(out.exit_code, 0);
        assert!(out.text.contains("helix-core"));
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
        assert!(help.text.contains("self-check"));
    }
}
