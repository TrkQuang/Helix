//! Resource limit enforcement tests (all 8 `LayoutLimits` ceilings) and deterministic layout fuzzing.

use std::fmt::Write as _;

use helix_core::HelixError;
use helix_css::Stylesheet;
use helix_dom::Document;
use helix_layout::{LayoutEngine, LayoutLimits};
use helix_style::{StyleResolver, Viewport};

fn run_with_limits(
    html: &str,
    css: &str,
    limits: LayoutLimits,
) -> Result<helix_layout::LayoutOutput, HelixError> {
    let doc = Document::parse_html(html).document;
    let styles = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)?;
    LayoutEngine::new(Viewport {
        width: 800.0,
        height: 600.0,
    })
    .with_limits(limits)
    .layout_document(&doc, &styles)
}

fn assert_limit_err(res: Result<helix_layout::LayoutOutput, HelixError>, expected_resource: &str) {
    match res {
        Err(HelixError::LimitExceeded { resource, .. }) => {
            assert_eq!(
                resource, expected_resource,
                "expected limit '{expected_resource}', got '{resource}'"
            );
        }
        Err(other) => panic!("expected LimitExceeded('{expected_resource}'), got {other:?}"),
        Ok(_) => panic!("expected LimitExceeded('{expected_resource}'), got Ok"),
    }
}

#[test]
fn enforces_all_eight_layout_limits() {
    // 1. max_layout_nodes
    let res = run_with_limits(
        "<div><div></div><div></div><div></div><div></div></div>",
        "",
        LayoutLimits {
            max_layout_nodes: 3,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_nodes");

    // 2. max_fragments
    let res = run_with_limits(
        "<div><div></div><div></div><div></div><div></div></div>",
        "",
        LayoutLimits {
            max_fragments: 3,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_fragments");

    // 3. max_layout_depth
    let mut deep = String::new();
    for _ in 0..15 {
        deep.push_str("<div>");
    }
    for _ in 0..15 {
        deep.push_str("</div>");
    }
    let res = run_with_limits(
        &deep,
        "",
        LayoutLimits {
            max_layout_depth: 6,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_depth");

    // 4. max_layout_passes
    let res = run_with_limits(
        "<div>Hi</div>",
        "",
        LayoutLimits {
            max_layout_passes: 0,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_passes");

    // 5. max_line_boxes
    let res = run_with_limits(
        "<p style=\"width:40px;font-size:12px\">alpha beta gamma delta epsilon zeta</p>",
        "",
        LayoutLimits {
            max_line_boxes: 2,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_line_boxes");

    // 6. max_text_runs
    let res = run_with_limits(
        "<p>one two three four five six seven eight</p>",
        "",
        LayoutLimits {
            max_text_runs: 3,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_text_runs");

    // 7. max_intrinsic_iterations
    let res = run_with_limits(
        "<div style=\"display:flex\"><div>A</div><div>B</div><div>C</div><div>D</div><div>E</div></div>",
        "",
        LayoutLimits {
            max_intrinsic_iterations: 2,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_intrinsic_iterations");

    // 8. max_temporary_bytes
    let res = run_with_limits(
        "<div style=\"display:flex\"><div>A</div><div>B</div><div>C</div></div>",
        "",
        LayoutLimits {
            max_temporary_bytes: 16,
            ..LayoutLimits::default()
        },
    );
    assert_limit_err(res, "layout_temporary_bytes");
}

#[derive(Clone)]
struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn pick<'a>(&mut self, items: &'a [&str]) -> &'a str {
        let idx = usize::try_from(self.next() % items.len() as u64).unwrap_or(0);
        items[idx]
    }
}

fn assert_all_geometry_finite(out: &helix_layout::LayoutOutput) {
    let Some(root) = out.fragment_tree.root() else {
        return;
    };
    let mut stack = vec![root];
    let mut seen = 0_usize;
    while let Some(fid) = stack.pop() {
        seen += 1;
        assert!(seen <= out.fragment_tree.node_count() + 1, "cycle detected");
        let f = out.fragment_tree.get(fid).unwrap();
        let c = f.geometry.content_rect;
        assert!(c.origin.x.is_finite() && c.origin.y.is_finite());
        assert!(c.size.width.is_finite() && c.size.height.is_finite());
        assert!(c.size.width >= 0.0 && c.size.height >= 0.0);
        let o = f.scrollable_overflow;
        assert!(o.origin.x.is_finite() && o.origin.y.is_finite());
        assert!(o.size.width.is_finite() && o.size.height.is_finite());
        if let Some(clip) = f.clip_rect {
            assert!(clip.origin.x.is_finite() && clip.origin.y.is_finite());
            assert!(clip.size.width.is_finite() && clip.size.height.is_finite());
        }
        for child in out.fragment_tree.children(fid) {
            stack.push(child);
        }
    }
}

#[test]
fn deterministic_layout_fuzz_corpus_has_no_panics_or_non_finite_geometry() {
    let displays = [
        "block",
        "inline",
        "inline-block",
        "flex",
        "none",
        "inline-flex",
    ];
    let positions = ["static", "relative", "absolute", "fixed"];
    let overflows = ["visible", "hidden", "clip", "auto"];
    let white_spaces = ["normal", "nowrap", "pre", "pre-wrap", "pre-line"];
    let flex_dirs = ["row", "row-reverse", "column", "column-reverse"];
    let flex_wraps = ["nowrap", "wrap", "wrap-reverse"];
    let aligns = ["flex-start", "flex-end", "center", "stretch"];
    let justifies = [
        "flex-start",
        "flex-end",
        "center",
        "space-between",
        "space-around",
        "space-evenly",
    ];
    let widths = ["auto", "0px", "1px", "50%", "120px", "99999px", "-10px"];
    let margins = ["0", "auto", "-20px", "15px", "10%", "500px"];
    let flex_vals = ["0 0 auto", "1", "0.1 0.1 20px", "2 5 100px", "0 0 50%"];
    let texts = [
        "",
        "   \n\t  ",
        "Hi",
        "SUPERCALIFRAGILISTICEXPIALIDOCIOUS_UNBREAKABLE_TOKEN",
        "a b c\nd e\r\nf   g",
        "日本語 テスト UTF8 🚀",
    ];

    let mut rng = XorShift64(0xDEAD_BEEF_CAFE_BABEu64);
    let limits = LayoutLimits {
        max_layout_nodes: 2_000,
        max_fragments: 4_000,
        max_layout_depth: 64,
        max_layout_passes: 8,
        max_line_boxes: 1_000,
        max_text_runs: 2_000,
        max_intrinsic_iterations: 2_000,
        max_temporary_bytes: 2 * 1024 * 1024,
    };

    for case in 0..240 {
        let mut html = String::new();
        let mut css = String::from("body{margin:0}");
        let mut open = 0_usize;
        let elems = 4 + usize::try_from(rng.next() % 18).unwrap_or(0);

        for i in 0..elems {
            let tag = rng.pick(&["div", "span", "p", "section"]);
            let _ = write!(html, "<{tag} id=\"e{i}\">");
            open += 1;
            let txt = rng.pick(&texts);
            html.push_str(txt);

            let _ = write!(
                css,
                "#e{i}{{display:{};position:{};overflow:{};white-space:{};flex-direction:{};flex-wrap:{};align-items:{};justify-content:{};width:{};height:{};margin:{};margin-left:{};padding:{}px;border:{}px solid #000;flex:{};order:{};gap:{}px;top:{}px;left:{}px;box-sizing:{}}}",
                rng.pick(&displays),
                rng.pick(&positions),
                rng.pick(&overflows),
                rng.pick(&white_spaces),
                rng.pick(&flex_dirs),
                rng.pick(&flex_wraps),
                rng.pick(&aligns),
                rng.pick(&justifies),
                rng.pick(&widths),
                rng.pick(&widths),
                rng.pick(&margins),
                rng.pick(&margins),
                rng.next() % 12,
                rng.next() % 4,
                rng.pick(&flex_vals),
                (i32::try_from(rng.next() % 7).unwrap_or(0)) - 3,
                rng.next() % 15,
                (i32::try_from(rng.next() % 40).unwrap_or(0)) - 10,
                (i32::try_from(rng.next() % 40).unwrap_or(0)) - 10,
                rng.pick(&["content-box", "border-box"]),
            );

            if rng.next().is_multiple_of(2) && open > 0 {
                html.push_str("</div>");
                open -= 1;
            }
        }
        while open > 0 {
            html.push_str("</div>");
            open -= 1;
        }

        let res = run_with_limits(&html, &css, limits);
        match res {
            Ok(out) => assert_all_geometry_finite(&out),
            Err(HelixError::LimitExceeded { .. }) => {
                // Legitimate resource bound hit during randomized case.
            }
            Err(other) => panic!("fuzz case {case} failed unexpectedly: {other:?}"),
        }
    }
}

#[test]
fn deeply_nested_blocks_hit_depth_limit_instead_of_stack_overflow() {
    let mut html = String::new();
    for _ in 0..400 {
        html.push_str("<div>");
    }
    html.push_str("leaf");
    for _ in 0..400 {
        html.push_str("</div>");
    }
    let res = run_with_limits(&html, "", LayoutLimits::default());
    assert_limit_err(res, "layout_depth");
}
