//! Milestone 1 tests: Web IDL conversions, `ArrayBuffer` round-trip, private bootstrap hooks,
//! `WeakRef`/`FinalizationRegistry` availability, and generational handle interning.

use helix_js::{JsRealm, JsRuntimeLimits, JsValue, ScriptKind};
use helix_js_bindings::{
    optional_string, require_args, to_boolean, to_dom_string, to_long, to_nullable_dom_string,
    to_unsigned_long, DomExceptionName, HostObjectRegistry, HostObjectTag, InterfaceRegistry,
};

#[test]
fn webidl_conversions_preserve_types_and_enforce_errors() {
    assert_eq!(to_dom_string(&JsValue::Undefined).unwrap(), "undefined");
    assert_eq!(to_dom_string(&JsValue::Null).unwrap(), "null");
    assert_eq!(to_dom_string(&JsValue::Bool(true)).unwrap(), "true");
    assert_eq!(to_dom_string(&JsValue::Int(42)).unwrap(), "42");
    assert!(to_dom_string(&JsValue::Symbol(String::from("x"))).is_err());

    assert_eq!(to_nullable_dom_string(&JsValue::Null).unwrap(), None);
    assert_eq!(to_nullable_dom_string(&JsValue::Undefined).unwrap(), None);
    assert_eq!(
        to_nullable_dom_string(&JsValue::String(String::from("hi"))).unwrap(),
        Some(String::from("hi"))
    );

    assert_eq!(optional_string(&[], 0, "def").unwrap(), "def");
    assert_eq!(
        optional_string(&[JsValue::Undefined], 0, "def").unwrap(),
        "def"
    );
    assert_eq!(optional_string(&[JsValue::Null], 0, "def").unwrap(), "null");

    assert!(!to_boolean(&JsValue::Undefined));
    assert!(!to_boolean(&JsValue::Null));
    assert!(!to_boolean(&JsValue::String(String::new())));
    assert!(to_boolean(&JsValue::String(String::from("a"))));
    assert!(!to_boolean(&JsValue::Float(f64::NAN)));
    assert!(to_boolean(&JsValue::Bytes(Vec::new())));

    assert_eq!(to_long(&JsValue::Float(42.9)).unwrap(), 42);
    assert_eq!(to_unsigned_long(&JsValue::Int(-1)).unwrap(), u32::MAX);
    assert!(require_args("foo", &[], 1).is_err());

    let reg = InterfaceRegistry::phase10_defaults();
    assert!(reg.inherits_from("HTMLElement", "EventTarget"));
    assert!(reg.inherits_from("Document", "Node"));
    assert!(reg.inherits_from("MouseEvent", "Event"));
    assert!(!reg.inherits_from("Location", "EventTarget"));
}

#[test]
fn private_bootstrap_hooks_arraybuffer_weakref_and_dom_exceptions() {
    let mut realm = JsRealm::new(JsRuntimeLimits::default()).expect("realm");
    assert!(
        realm.supports_weak_ref(),
        "QuickJS-NG 0.15 supports WeakRef"
    );

    let script = r#"
        globalThis.getSecret = () => __helix_bridge.echoBytes(new Uint8Array([1, 2, 3, 4]).buffer);
        globalThis.triggerDomErr = () => __helix_bridge.failHierarchy();
        globalThis.triggerTypeErr = () => __helix_bridge.failType();
        return {
            ping(v) { return v + "_ok"; }
        };
    "#;
    realm
        .install_host_bootstrap(
            script,
            vec![
                (
                    String::from("echoBytes"),
                    Box::new(|args| match args.first() {
                        Some(JsValue::Bytes(b)) => Ok(JsValue::Bytes(b.clone())),
                        other => Err(DomExceptionName::TypeError
                            .into_js_error(format!("expected ArrayBuffer, got {other:?}"))),
                    }),
                ),
                (
                    String::from("failHierarchy"),
                    Box::new(|_| {
                        Err(DomExceptionName::HierarchyRequestError.into_js_error("bad hierarchy"))
                    }),
                ),
                (
                    String::from("failType"),
                    Box::new(|_| Err(DomExceptionName::TypeError.into_js_error("bad arg type"))),
                ),
            ],
        )
        .expect("install bootstrap");

    // Verify private bridge did NOT leak onto globalThis.
    let leaked = realm
        .eval_script("typeof __helix_bridge", "leak.js", ScriptKind::Classic)
        .expect("leak check");
    assert_eq!(leaked, JsValue::String(String::from("undefined")));

    // Verify hook invocation works.
    let res = realm
        .invoke_hook("ping", &[JsValue::String(String::from("helix"))])
        .expect("invoke hook");
    assert_eq!(res, JsValue::String(String::from("helix_ok")));

    // Verify ArrayBuffer round-trip.
    let buf = realm
        .eval_script("getSecret()", "buf.js", ScriptKind::Classic)
        .expect("buf");
    assert_eq!(buf, JsValue::Bytes(vec![1, 2, 3, 4]));

    // Verify DOMException and TypeError names.
    let dom_err = realm
        .eval_script(
            "(() => { try { triggerDomErr(); } catch (e) { return e.name; } })()",
            "de.js",
            ScriptKind::Classic,
        )
        .expect("dom err");
    assert_eq!(
        dom_err,
        JsValue::String(String::from("HierarchyRequestError"))
    );

    let type_err = realm
        .eval_script(
            "(() => { try { triggerTypeErr(); } catch (e) { return e instanceof TypeError; } })()",
            "te.js",
            ScriptKind::Classic,
        )
        .expect("type err");
    assert_eq!(type_err, JsValue::Bool(true));

    // Must drop Persistent hooks before Context/Runtime without panic.
    realm.dispose();
    assert!(realm.is_disposed());
}

#[test]
fn host_handle_interning_preserves_identity_and_rejects_stale_keys() {
    let mut reg = HostObjectRegistry::new(16);
    let h1 = reg.intern(HostObjectTag::Element, 99, "div").expect("h1");
    let h2 = reg.intern(HostObjectTag::Element, 99, "div").expect("h2");
    assert_eq!(h1, h2);
    assert_eq!(h1.key(), h2.key());
    assert_eq!(reg.live_count(), 1);

    let entry = reg
        .resolve_key(h1.key(), Some(HostObjectTag::Element))
        .expect("resolve");
    assert_eq!(entry.target_id, 99);
    assert!(reg
        .resolve_key(h1.key(), Some(HostObjectTag::Document))
        .is_err());

    assert!(reg.release_key(h1.key()));
    assert_eq!(reg.live_count(), 0);
    assert!(reg.resolve_key(h1.key(), None).is_err());

    let h3 = reg.intern(HostObjectTag::Element, 99, "div").expect("h3");
    assert_ne!(h1.key(), h3.key());
    reg.dispose_all();
    assert!(reg.resolve_key(h3.key(), None).is_err());
}
