//! CSSOM bindings (`element.style` and `window.getComputedStyle`) backed strictly by
//! `helix-css` (`parse_declaration_list`) and `helix-style` (`StyleResolver` + `ComputedStyleMap`).
//!
//! Zero second CSS parser is created here; unsupported properties honestly return `""`.

use std::rc::Rc;

use helix_core::Color;
use helix_css::{
    parse_declaration_list, serialize_component_values, BoxSizingValue, CssLimits, DisplayValue,
    OverflowValue, PositionValue, TextAlignValue, VisibilityValue, WhiteSpaceValue,
};
use helix_js::{JsError, JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, require_args, to_dom_string, DomExceptionName};
use helix_style::{
    ComputedLengthPercentage, ComputedLengthPercentageAuto, ComputedLineHeight, ComputedSize,
    ComputedStyle, CustomPropertyValue, StyleResolver, Viewport,
};

use crate::dom_bindings::require_node_key;
use crate::dom_host::SharedDomHost;

/// Returns `true` when mutating `prop` can only affect paint (never layout geometry).
pub fn is_paint_only_property(prop: &str) -> bool {
    matches!(
        prop,
        "color"
            | "background-color"
            | "opacity"
            | "visibility"
            | "border-color"
            | "border-top-color"
            | "border-right-color"
            | "border-bottom-color"
            | "border-left-color"
    )
}

/// Converts a camelCase DOM property name (e.g. `backgroundColor`) to kebab-case (`background-color`).
/// Custom properties (`--*`) preserve case verbatim.
pub fn normalize_css_property_name(name: &str) -> String {
    if name.starts_with("--") {
        return name.to_owned();
    }
    let mut out = String::with_capacity(name.len() + 4);
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_inline_entries(raw: &str) -> Vec<(String, String, bool)> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let parsed = parse_declaration_list(raw, CssLimits::default());
    let mut out: Vec<(String, String, bool)> = Vec::new();
    for decl in parsed.declarations {
        let name = if decl.is_custom_property {
            decl.name
        } else {
            decl.name.to_ascii_lowercase()
        };
        let val = serialize_component_values(&decl.value).trim().to_owned();
        if let Some(existing) = out.iter_mut().find(|(n, _, _)| n == &name) {
            existing.1 = val;
            existing.2 = decl.important;
        } else {
            out.push((name, val, decl.important));
        }
    }
    out
}

fn serialize_inline_entries(entries: &[(String, String, bool)]) -> String {
    entries
        .iter()
        .map(|(n, v, imp)| {
            if *imp {
                format!("{n}: {v} !important")
            } else {
                format!("{n}: {v}")
            }
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn format_color(c: Color) -> String {
    if c.a == 255 {
        format!("rgb({}, {}, {})", c.r, c.g, c.b)
    } else {
        let alpha = f64::from(c.a) / 255.0;
        format!("rgba({}, {}, {}, {:.2})", c.r, c.g, c.b, alpha)
    }
}

fn format_size(s: ComputedSize) -> String {
    match s {
        ComputedSize::Auto => String::from("auto"),
        ComputedSize::None => String::from("none"),
        ComputedSize::Px(px) => format_px(px),
        ComputedSize::Percentage(p) => format!("{p}%"),
    }
}

fn format_lp(v: ComputedLengthPercentage) -> String {
    match v {
        ComputedLengthPercentage::Px(px) => format_px(px),
        ComputedLengthPercentage::Percentage(p) => format!("{p}%"),
    }
}

fn format_lpa(v: ComputedLengthPercentageAuto) -> String {
    match v {
        ComputedLengthPercentageAuto::Auto => String::from("auto"),
        ComputedLengthPercentageAuto::Px(px) => format_px(px),
        ComputedLengthPercentageAuto::Percentage(p) => format!("{p}%"),
    }
}

fn format_px(px: f32) -> String {
    if (px - px.round()).abs() < 0.001 {
        format!("{}px", px.round() as i64)
    } else {
        format!("{px:.2}px")
    }
}

/// Formats a single computed CSS property value from [`ComputedStyle`].
/// Returns `""` honestly for unsupported property names.
pub fn format_computed_property(style: &ComputedStyle, raw_name: &str) -> String {
    let prop = normalize_css_property_name(raw_name);
    if prop.starts_with("--") {
        return match style.custom_property(&prop) {
            Some(CustomPropertyValue::Valid(tokens)) => {
                serialize_component_values(tokens).trim().to_owned()
            }
            _ => String::new(),
        };
    }
    match prop.as_str() {
        "color" => format_color(style.color()),
        "background-color" => format_color(style.background_color()),
        "display" => match style.display() {
            DisplayValue::None => "none",
            DisplayValue::Block => "block",
            DisplayValue::Inline => "inline",
            DisplayValue::InlineBlock => "inline-block",
            DisplayValue::Flex => "flex",
            DisplayValue::InlineFlex => "inline-flex",
            DisplayValue::Grid => "grid",
            DisplayValue::Table => "table",
            DisplayValue::TableRow => "table-row",
            DisplayValue::TableCell => "table-cell",
            DisplayValue::ListItem => "list-item",
        }
        .to_owned(),
        "position" => match style.position() {
            PositionValue::Static => "static",
            PositionValue::Relative => "relative",
            PositionValue::Absolute => "absolute",
            PositionValue::Fixed => "fixed",
            PositionValue::Sticky => "sticky",
        }
        .to_owned(),
        "width" => format_size(style.reset.width),
        "height" => format_size(style.reset.height),
        "min-width" => format_size(style.reset.min_width),
        "max-width" => format_size(style.reset.max_width),
        "min-height" => format_size(style.reset.min_height),
        "max-height" => format_size(style.reset.max_height),
        "margin-top" => format_lpa(style.reset.margin[0]),
        "margin-right" => format_lpa(style.reset.margin[1]),
        "margin-bottom" => format_lpa(style.reset.margin[2]),
        "margin-left" => format_lpa(style.reset.margin[3]),
        "padding-top" => format_lp(style.reset.padding[0]),
        "padding-right" => format_lp(style.reset.padding[1]),
        "padding-bottom" => format_lp(style.reset.padding[2]),
        "padding-left" => format_lp(style.reset.padding[3]),
        "border-top-width" => format_px(style.reset.border_width[0]),
        "border-right-width" => format_px(style.reset.border_width[1]),
        "border-bottom-width" => format_px(style.reset.border_width[2]),
        "border-left-width" => format_px(style.reset.border_width[3]),
        "border-top-color" => format_color(style.reset.border_color[0]),
        "border-right-color" => format_color(style.reset.border_color[1]),
        "border-bottom-color" => format_color(style.reset.border_color[2]),
        "border-left-color" => format_color(style.reset.border_color[3]),
        "font-size" => format_px(style.font_size()),
        "font-weight" => style.font_weight().to_string(),
        "line-height" => match style.inherited.line_height {
            ComputedLineHeight::Normal => String::from("normal"),
            ComputedLineHeight::Number(n) => format!("{n}"),
            ComputedLineHeight::Px(px) => format_px(px),
        },
        "text-align" => match style.inherited.text_align {
            TextAlignValue::Start => "start",
            TextAlignValue::End => "end",
            TextAlignValue::Left => "left",
            TextAlignValue::Right => "right",
            TextAlignValue::Center => "center",
            TextAlignValue::Justify => "justify",
        }
        .to_owned(),
        "visibility" => match style.inherited.visibility {
            VisibilityValue::Visible => "visible",
            VisibilityValue::Hidden => "hidden",
            VisibilityValue::Collapse => "collapse",
        }
        .to_owned(),
        "opacity" => format!("{}", style.opacity()),
        "overflow-x" => format_overflow(style.reset.overflow_x),
        "overflow-y" => format_overflow(style.reset.overflow_y),
        "box-sizing" => match style.reset.box_sizing {
            BoxSizingValue::ContentBox => "content-box",
            BoxSizingValue::BorderBox => "border-box",
        }
        .to_owned(),
        "white-space" => match style.inherited.white_space {
            WhiteSpaceValue::Normal => "normal",
            WhiteSpaceValue::Nowrap => "nowrap",
            WhiteSpaceValue::Pre => "pre",
            WhiteSpaceValue::PreWrap => "pre-wrap",
            WhiteSpaceValue::PreLine => "pre-line",
            WhiteSpaceValue::BreakSpaces => "break-spaces",
        }
        .to_owned(),
        _ => String::new(),
    }
}

fn format_overflow(o: OverflowValue) -> String {
    match o {
        OverflowValue::Visible => "visible",
        OverflowValue::Hidden => "hidden",
        OverflowValue::Clip => "clip",
        OverflowValue::Scroll => "scroll",
        OverflowValue::Auto => "auto",
    }
    .to_owned()
}

/// Ensures the lazy `ComputedStyleMap` cache on `DomHostState` is up to date.
fn ensure_computed_styles(host: &SharedDomHost) -> Result<(), JsError> {
    let mut st = host.borrow_mut();
    st.ensure_alive()?;
    if !st.computed_cache_dirty && st.computed_cache.is_some() {
        return Ok(());
    }
    let (w, h, _) = st.viewport_metrics;
    let mut resolver = StyleResolver::new().with_viewport(Viewport {
        width: w,
        height: h,
    });
    for sheet in &st.author_stylesheets {
        resolver = resolver.with_author_stylesheet(sheet.clone());
    }
    let map = resolver
        .compute_document(&st.doc.borrow())
        .map_err(|e| DomExceptionName::InvalidStateError.into_js_error(e.to_string()))?;
    st.computed_cache = Some(map);
    st.computed_cache_dirty = false;
    Ok(())
}

/// Registers `CSSStyleDeclaration` and `getComputedStyle` bridge functions.
#[allow(clippy::too_many_lines)]
pub fn build_cssom_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();

    // styleGet(key, prop) -> string
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("styleGet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "style.getPropertyValue")?;
                require_args("style.getPropertyValue", args, 2)?;
                let prop = normalize_css_property_name(&to_dom_string(arg_at(args, 1))?);
                let st = h.borrow();
                let id = st.resolve_node_key(&key)?;
                let raw = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map_or_default(ToOwned::to_owned);
                let val = parse_inline_entries(&raw)
                    .into_iter()
                    .find(|(n, _, _)| n == &prop)
                    .map_or_else(String::new, |(_, v, _)| v);
                Ok(JsValue::String(val))
            }),
        ));
    }

    // styleSet(key, prop, value, priority?)
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("styleSet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "style.setProperty")?;
                require_args("style.setProperty", args, 3)?;
                let prop = normalize_css_property_name(&to_dom_string(arg_at(args, 1))?);
                let value = to_dom_string(arg_at(args, 2))?.trim().to_owned();
                let important = args.get(3).is_some_and(|v| {
                    to_dom_string(v).is_ok_and(|s| s.eq_ignore_ascii_case("important"))
                });

                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let raw = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map_or_default(ToOwned::to_owned);
                let old_attr = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map(ToOwned::to_owned);
                let mut entries = parse_inline_entries(&raw);
                if value.is_empty() {
                    entries.retain(|(n, _, _)| n != &prop);
                } else if let Some(existing) = entries.iter_mut().find(|(n, _, _)| n == &prop) {
                    existing.1 = value;
                    existing.2 = important;
                } else {
                    entries.push((prop.clone(), value, important));
                }
                let serialized = serialize_inline_entries(&entries);
                if serialized.is_empty() {
                    st.doc.borrow_mut().remove_attribute(id, "style");
                } else {
                    st.doc
                        .borrow_mut()
                        .set_attribute(id, "style", &serialized)
                        .map_err(|e| {
                            DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                        })?;
                }
                let max_rec = st.limits.max_mutation_records;
                let doc_rc = Rc::clone(&st.doc);
                st.mutation_observers.notify_attribute(
                    &doc_rc.borrow(),
                    id,
                    "style",
                    old_attr.as_deref(),
                    max_rec,
                );
                if is_paint_only_property(&prop) {
                    st.invalidation.mark_style_paint();
                } else {
                    st.invalidation.mark_structural();
                }
                st.computed_cache_dirty = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }

    // styleRemove(key, prop) -> old value string
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("styleRemove"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "style.removeProperty")?;
                require_args("style.removeProperty", args, 2)?;
                let prop = normalize_css_property_name(&to_dom_string(arg_at(args, 1))?);
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let raw = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map_or_default(ToOwned::to_owned);
                let old_attr = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map(ToOwned::to_owned);
                let mut entries = parse_inline_entries(&raw);
                let mut removed = String::new();
                if let Some(pos) = entries.iter().position(|(n, _, _)| n == &prop) {
                    removed = entries.remove(pos).1;
                    let serialized = serialize_inline_entries(&entries);
                    if serialized.is_empty() {
                        st.doc.borrow_mut().remove_attribute(id, "style");
                    } else {
                        st.doc
                            .borrow_mut()
                            .set_attribute(id, "style", &serialized)
                            .map_err(|e| {
                                DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                            })?;
                    }
                    let max_rec = st.limits.max_mutation_records;
                    let doc_rc = Rc::clone(&st.doc);
                    st.mutation_observers.notify_attribute(
                        &doc_rc.borrow(),
                        id,
                        "style",
                        old_attr.as_deref(),
                        max_rec,
                    );
                    if is_paint_only_property(&prop) {
                        st.invalidation.mark_style_paint();
                    } else {
                        st.invalidation.mark_structural();
                    }
                    st.computed_cache_dirty = true;
                }
                Ok(JsValue::String(removed))
            }),
        ));
    }

    // styleList(key) -> array of property names
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("styleList"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "style.keys")?;
                let st = h.borrow();
                let id = st.resolve_node_key(&key)?;
                let raw = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map_or_default(ToOwned::to_owned);
                let names = parse_inline_entries(&raw)
                    .into_iter()
                    .map(|(n, _, _)| JsValue::String(n))
                    .collect();
                Ok(JsValue::Array(names))
            }),
        ));
    }

    // styleCssTextGet / Set
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("styleCssTextGet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "style.cssText")?;
                let st = h.borrow();
                let id = st.resolve_node_key(&key)?;
                let raw = st
                    .doc
                    .borrow()
                    .get_attribute(id, "style")
                    .map_or_default(ToOwned::to_owned);
                Ok(JsValue::String(serialize_inline_entries(
                    &parse_inline_entries(&raw),
                )))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("styleCssTextSet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "style.cssText")?;
                let text = to_dom_string(arg_at(args, 1))?;
                let mut st = h.borrow_mut();
                let id = st.resolve_node_key(&key)?;
                let entries = parse_inline_entries(&text);
                let serialized = serialize_inline_entries(&entries);
                if serialized.is_empty() {
                    st.doc.borrow_mut().remove_attribute(id, "style");
                } else {
                    st.doc
                        .borrow_mut()
                        .set_attribute(id, "style", &serialized)
                        .map_err(|e| {
                            DomExceptionName::InvalidStateError.into_js_error(e.to_string())
                        })?;
                }
                st.invalidation.mark_structural();
                st.computed_cache_dirty = true;
                Ok(JsValue::Undefined)
            }),
        ));
    }

    // computedGet(key, prop) -> string
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("computedGet"),
            Box::new(move |args| {
                let key = require_node_key(args, 0, "getComputedStyle")?;
                require_args("getComputedStyle", args, 2)?;
                let prop = to_dom_string(arg_at(args, 1))?;
                ensure_computed_styles(&h)?;
                let st = h.borrow();
                let id = st.resolve_node_key(&key)?;
                let doc = st.doc.borrow();
                let val = st
                    .computed_cache
                    .as_ref()
                    .and_then(|map| map.get(&doc, id))
                    .map_or_else(String::new, |s| format_computed_property(s, &prop));
                Ok(JsValue::String(val))
            }),
        ));
    }

    fns
}
