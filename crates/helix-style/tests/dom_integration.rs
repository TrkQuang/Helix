//! End-to-end integration tests for `StyleResolver`, `<style>`, inline styles, `@layer`, and document isolation.

use helix_core::Color;
use helix_css::{DisplayValue, Stylesheet};
use helix_dom::Document;
use helix_style::{ComputedLengthPercentageAuto, StyleResolver};

#[test]
fn resolves_style_element_external_sheet_inline_layer_and_vars() {
    let html = r#"
        <!doctype html>
        <html>
          <head>
            <style>
              @layer reset, theme;
              @layer reset { .card { color: red; background-color: black !important; } }
              @layer theme { .card { color: blue; background-color: white !important; } }
              :root { --accent: #38bdf8; font-size: 16px; }
              .card { display: flex; }
              .title { color: var(--accent); font-size: 1.5rem; }
            </style>
          </head>
          <body>
            <div id="c" class="card" style="margin: 8px 16px">
              <h1 class="title">Helix</h1>
            </div>
            <template>
              <style>.card { display: none !important; }</style>
            </template>
          </body>
        </html>
    "#;
    let doc = Document::parse_html(html).document;
    let external = Stylesheet::parse(".title { font-weight: 600; }");
    let map = StyleResolver::new()
        .with_author_stylesheet(external)
        .compute_document(&doc)
        .unwrap();

    let head = doc.get_elements_by_tag_name(doc.root(), "head")[0];
    let card = doc.get_element_by_id(doc.root(), "c").unwrap();
    let title = doc.get_elements_by_class_name(doc.root(), "title")[0];

    // UA stylesheet hides <head>
    assert_eq!(map.get(&doc, head).unwrap().display(), DisplayValue::None);
    // Normal layer: theme beats reset (`blue`); !important layer: reset beats theme (`black`).
    // Inert <template><style> must NOT leak into main document!
    let card_style = map.get(&doc, card).unwrap();
    assert_eq!(card_style.display(), DisplayValue::Flex);
    assert_eq!(card_style.color(), Color::rgb(0, 0, 255));
    assert_eq!(card_style.background_color(), Color::BLACK);
    assert_eq!(
        card_style.reset.margin[0],
        ComputedLengthPercentageAuto::Px(8.0)
    );
    assert_eq!(
        card_style.reset.margin[1],
        ComputedLengthPercentageAuto::Px(16.0)
    );

    let title_style = map.get(&doc, title).unwrap();
    assert_eq!(title_style.color(), Color::rgb(0x38, 0xbd, 0xf8));
    assert_eq!(title_style.font_size(), 24.0);
    assert_eq!(title_style.font_weight(), 600);

    // Cross-document lookup MUST return None.
    let other_doc = Document::parse_html("<div></div>").document;
    assert!(map.get(&other_doc, card).is_none());
}

#[test]
fn bloom_filter_on_and_off_produce_identical_styles() {
    let html = r#"<div class="a"><section id="s"><p class="p">Hello</p><span>World</span></section></div>"#;
    let css = r"
        .a #s p.p { color: red; }
        .missing #s p.p { color: green; }
        div > section > span { opacity: 0.25; }
    ";
    let doc = Document::parse_html(html).document;
    let on = StyleResolver::new()
        .with_bloom_filter(true)
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();
    let off = StyleResolver::new()
        .with_bloom_filter(false)
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();

    for node in doc.descendants_preorder(doc.root()) {
        if doc.element_name(node).is_some() {
            assert_eq!(on.get(&doc, node), off.get(&doc, node));
        }
    }
    assert!(on.stats.bloom_rejections >= 1);
}

#[test]
fn resolves_border_radius_rare_data_units_inherit_and_initial() {
    let doc = Document::parse_html(
        r#"<div id="p"><div id="c"></div><div id="r"></div><div id="d"></div></div>"#,
    )
    .document;
    let css = r"
        #p { font-size: 20px; border-radius: 1em 50% / 10px 25%; }
        #c { border-radius: inherit; }
        #r { border-radius: 8px; border-top-left-radius: initial; }
    ";
    let map = StyleResolver::new()
        .with_author_stylesheet(Stylesheet::parse(css))
        .compute_document(&doc)
        .unwrap();

    let p = doc.get_element_by_id(doc.root(), "p").unwrap();
    let c = doc.get_element_by_id(doc.root(), "c").unwrap();
    let r = doc.get_element_by_id(doc.root(), "r").unwrap();
    let d = doc.get_element_by_id(doc.root(), "d").unwrap();

    let pr = map.get(&doc, p).unwrap().border_radius();
    assert_eq!(pr[0][0], helix_style::ComputedLengthPercentage::Px(20.0));
    assert_eq!(pr[0][1], helix_style::ComputedLengthPercentage::Px(10.0));
    assert_eq!(
        pr[1][0],
        helix_style::ComputedLengthPercentage::Percentage(50.0)
    );
    assert_eq!(
        pr[1][1],
        helix_style::ComputedLengthPercentage::Percentage(25.0)
    );
    assert_eq!(map.get(&doc, c).unwrap().border_radius(), pr);
    assert_eq!(
        map.get(&doc, r).unwrap().border_radius()[0][0],
        helix_style::ComputedLengthPercentage::ZERO
    );
    assert_eq!(
        map.get(&doc, r).unwrap().border_radius()[1][0],
        helix_style::ComputedLengthPercentage::Px(8.0)
    );
    assert!(map.get(&doc, d).unwrap().reset.border_radius.is_none());
    assert_eq!(
        map.get(&doc, d).unwrap().border_radius(),
        &helix_style::ZERO_BORDER_RADIUS
    );
}
