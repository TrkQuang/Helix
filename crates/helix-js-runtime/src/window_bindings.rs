//! `Window`, `Location`, and `Navigator` bridge bindings backed by `HelixUrl`,
//! `BrowserViewport` metrics, and `PendingNavigationCommand`.

use std::rc::Rc;

use helix_js::{JsHostCallback, JsValue};
use helix_js_bindings::{arg_at, require_args, to_dom_string, DomExceptionName};
use helix_network::HelixUrl;

use crate::dom_host::{PendingNavigationCommand, SharedDomHost};

fn location_parts(url: &HelixUrl, origin_str: &str) -> JsValue {
    let raw = url.as_str();
    let protocol = format!("{}:", url.scheme());
    let hostname = url.host_str().unwrap_or("").to_owned();
    let port = url
        .port_or_known_default()
        .and_then(|p| {
            let is_default =
                (url.scheme() == "http" && p == 80) || (url.scheme() == "https" && p == 443);
            if is_default || !raw.contains(&format!(":{p}")) {
                None
            } else {
                Some(p.to_string())
            }
        })
        .unwrap_or_default();
    let host = if port.is_empty() {
        hostname.clone()
    } else {
        format!("{hostname}:{port}")
    };

    let after_scheme = raw.split_once("://").map_or("", |(_, rest)| rest);
    let path_query_hash = after_scheme
        .find('/')
        .map_or("/", |idx| &after_scheme[idx..]);
    let (before_hash, hash) = path_query_hash
        .split_once('#')
        .map_or((path_query_hash, String::new()), |(b, h)| {
            (b, format!("#{h}"))
        });
    let (pathname, search) = before_hash
        .split_once('?')
        .map_or((before_hash.to_owned(), String::new()), |(p, q)| {
            (p.to_owned(), format!("?{q}"))
        });

    JsValue::Object(vec![
        (String::from("href"), JsValue::String(raw.to_owned())),
        (String::from("protocol"), JsValue::String(protocol)),
        (String::from("host"), JsValue::String(host)),
        (String::from("hostname"), JsValue::String(hostname)),
        (String::from("port"), JsValue::String(port)),
        (String::from("pathname"), JsValue::String(pathname)),
        (String::from("search"), JsValue::String(search)),
        (String::from("hash"), JsValue::String(hash)),
        (
            String::from("origin"),
            JsValue::String(origin_str.to_owned()),
        ),
    ])
}

/// Registers `Window`, `Location`, and `Navigator` bridge functions.
#[allow(clippy::too_many_lines)]
pub fn build_window_bridge_fns(host: &SharedDomHost) -> Vec<(String, JsHostCallback)> {
    let mut fns: Vec<(String, JsHostCallback)> = Vec::new();

    {
        let h = Rc::clone(host);
        fns.push((
            String::from("locInfo"),
            Box::new(move |_| {
                let st = h.borrow();
                st.ensure_alive()?;
                Ok(location_parts(&st.doc_url, &st.origin.serialize()))
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("locNavigate"),
            Box::new(move |args| {
                require_args("location.assign", args, 2)?;
                let mode = to_dom_string(arg_at(args, 0))?;
                let raw_target = to_dom_string(arg_at(args, 1))?;
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                let resolved = st
                    .doc_url
                    .resolve_relative(&raw_target)
                    .map_err(|e| DomExceptionName::SyntaxError.into_js_error(e.to_string()))?;
                if !resolved.is_http_or_https() && !resolved.is_about_blank() && !resolved.is_file()
                {
                    return Err(DomExceptionName::SecurityError.into_js_error(format!(
                        "blocked unsafe navigation scheme '{}'",
                        resolved.scheme()
                    )));
                }
                if st.doc_url.is_http_or_https() && resolved.is_file() {
                    return Err(DomExceptionName::SecurityError
                        .into_js_error("remote document cannot navigate to file://"));
                }
                st.pending_navigation = Some(if mode == "replace" {
                    PendingNavigationCommand::Replace(resolved.as_str().to_owned())
                } else {
                    PendingNavigationCommand::Assign(resolved.as_str().to_owned())
                });
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("locReload"),
            Box::new(move |_| {
                let mut st = h.borrow_mut();
                st.ensure_alive()?;
                st.pending_navigation = Some(PendingNavigationCommand::Reload);
                Ok(JsValue::Undefined)
            }),
        ));
    }
    {
        let h = Rc::clone(host);
        fns.push((
            String::from("winMetrics"),
            Box::new(move |_| {
                let st = h.borrow();
                st.ensure_alive()?;
                let (w, ht, dpr) = st.viewport_metrics;
                Ok(JsValue::Object(vec![
                    (String::from("innerWidth"), JsValue::Float(f64::from(w))),
                    (String::from("innerHeight"), JsValue::Float(f64::from(ht))),
                    (
                        String::from("devicePixelRatio"),
                        JsValue::Float(f64::from(dpr)),
                    ),
                ]))
            }),
        ));
    }
    {
        fns.push((
            String::from("navInfo"),
            Box::new(move |_| {
                let platform = if cfg!(target_os = "windows") {
                    "Win32"
                } else if cfg!(target_os = "macos") {
                    "MacIntel"
                } else {
                    "Linux x86_64"
                };
                Ok(JsValue::Object(vec![
                    (
                        String::from("userAgent"),
                        JsValue::String(String::from("Helix/0.1")),
                    ),
                    (
                        String::from("appName"),
                        JsValue::String(String::from("Helix")),
                    ),
                    (
                        String::from("platform"),
                        JsValue::String(String::from(platform)),
                    ),
                    (
                        String::from("language"),
                        JsValue::String(String::from("en-US")),
                    ),
                    (
                        String::from("languages"),
                        JsValue::Array(vec![JsValue::String(String::from("en-US"))]),
                    ),
                    (String::from("onLine"), JsValue::Bool(true)),
                    (String::from("cookieEnabled"), JsValue::Bool(false)),
                ]))
            }),
        ));
    }

    fns
}
