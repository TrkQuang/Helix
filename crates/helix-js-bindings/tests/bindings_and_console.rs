//! Tests for value conversions, host functions, generational handles, and cycle-safe console.

use helix_js::{JsError, JsErrorKind, JsRealm, JsRuntimeLimits, JsValue, ScriptKind};
use helix_js_bindings::{
    ConsoleBuffer, ConsoleLevel, FromHelixJs, HostEnvironmentInstaller, HostFunctionRegistry,
    HostObjectRegistry, HostObjectTag, MinimalHostEnv, ToHelixJs,
};

#[test]
fn converts_primitives_options_and_vectors_round_trip() {
    assert!(bool::from_helix_js(&true.to_helix_js()).unwrap());
    assert_eq!(i32::from_helix_js(&42_i32.to_helix_js()).unwrap(), 42);
    assert!((f64::from_helix_js(&3.5_f64.to_helix_js()).unwrap() - 3.5).abs() < 1e-9);
    assert_eq!(
        String::from_helix_js(&"helix".to_helix_js()).unwrap(),
        "helix"
    );
    assert_eq!(
        Option::<i32>::from_helix_js(&Option::<i32>::None.to_helix_js()).unwrap(),
        None
    );
    assert_eq!(
        Vec::<i32>::from_helix_js(&vec![1, 2, 3].to_helix_js()).unwrap(),
        vec![1, 2, 3]
    );
    assert!(i32::from_helix_js(&JsValue::String(String::from("bad"))).is_err());
}

#[test]
fn host_functions_invoke_rust_and_propagate_errors_as_js_exceptions() {
    let mut realm = JsRealm::new(JsRuntimeLimits::default()).unwrap();
    let mut reg = HostFunctionRegistry::new();
    reg.register_global(
        "addNums",
        Box::new(|args| {
            let a = i32::from_helix_js(args.first().unwrap_or(&JsValue::Undefined))?;
            let b = i32::from_helix_js(args.get(1).unwrap_or(&JsValue::Undefined))?;
            Ok((a + b).to_helix_js())
        }),
    );
    reg.register_global(
        "failHost",
        Box::new(|_| Err(JsError::new(JsErrorKind::RuntimeException, "host denied"))),
    );
    reg.install_into(&realm).unwrap();

    let sum = realm
        .eval_script("addNums(19, 23)", "host.js", ScriptKind::Classic)
        .unwrap();
    assert_eq!(sum, JsValue::Int(42));

    let caught = realm
        .eval_script(
            "try { failHost(); 'no'; } catch (e) { e.message; }",
            "err.js",
            ScriptKind::Classic,
        )
        .unwrap();
    assert_eq!(caught, JsValue::String(String::from("host denied")));
    assert_eq!(realm.stats().host_calls, 2);
}

#[test]
fn generational_host_handles_enforce_limit_and_reject_use_after_dispose() {
    let mut handles = HostObjectRegistry::new(2);
    let h1 = handles.insert(HostObjectTag::Node, 10, "div").unwrap();
    let h2 = handles.insert(HostObjectTag::Document, 20, "doc").unwrap();
    assert_eq!(
        handles
            .insert(HostObjectTag::Window, 30, "win")
            .unwrap_err()
            .kind,
        JsErrorKind::LimitExceeded
    );
    assert_eq!(handles.get(h1, HostObjectTag::Node).unwrap().target_id, 10);
    assert!(handles.get(h1, HostObjectTag::Window).is_err());

    handles.remove(h1);
    assert_eq!(
        handles.get(h1, HostObjectTag::Node).unwrap_err().kind,
        JsErrorKind::Disposed
    );
    handles.dispose_all();
    assert_eq!(
        handles.get(h2, HostObjectTag::Document).unwrap_err().kind,
        JsErrorKind::Disposed
    );
}

#[test]
fn console_formats_handles_circular_refs_and_bounds_output_bytes() {
    let mut realm = JsRealm::new(JsRuntimeLimits::default()).unwrap();
    let mut handles = HostObjectRegistry::new(16);
    let console = ConsoleBuffer::new(512);
    MinimalHostEnv
        .install(&realm, &mut handles, &console)
        .unwrap();

    realm
        .eval_script(
            r"
            console.log('hello %s %d %.0f', 'helix', 9, 3.7);
            console.info('info msg');
            console.warn('warn msg');
            console.error('err msg');
            console.debug('dbg msg');
            const a = { name: 'node' };
            a.self = a;
            console.log('cycle:', a);
            console.log('ver:', __helix_version__);
            ",
            "console.js",
            ScriptKind::Classic,
        )
        .unwrap();

    let entries = console.entries();
    assert_eq!(entries.len(), 7);
    assert_eq!(entries[0].level, ConsoleLevel::Log);
    assert_eq!(entries[0].message, "hello helix 9 %.0f 3.7");
    assert_eq!(entries[1].level, ConsoleLevel::Info);
    assert_eq!(entries[2].level, ConsoleLevel::Warn);
    assert_eq!(entries[3].level, ConsoleLevel::Error);
    assert_eq!(entries[4].level, ConsoleLevel::Debug);
    assert!(entries[5].message.contains("[Circular]"));
    assert_eq!(entries[6].message, "ver: 0.1.0");

    // Bound enforcement.
    console.push(ConsoleLevel::Log, "x".repeat(2000));
    assert!(console.used_bytes() <= 512);
}
