//! Conformance harness running the 45 unmodified vendored TC39 Test262 files.

use std::fs;
use std::path::{Path, PathBuf};

use helix_js::{JsErrorKind, JsRealm, JsRuntimeLimits, JsValue, ScriptKind};

const MINIMAL_HARNESS: &str = r"
function Test262Error(message) {
    this.name = 'Test262Error';
    this.message = message || '';
}
Test262Error.prototype = Object.create(Error.prototype);
Test262Error.prototype.constructor = Test262Error;

function $ERROR(msg) { throw new Test262Error(msg); }

function assert(mustBeTrue, msg) {
    if (mustBeTrue !== true) {
        $ERROR(msg || 'Expected true, got ' + String(mustBeTrue));
    }
}
assert.sameValue = function(actual, expected, msg) {
    if (!Object.is(actual, expected)) {
        $ERROR((msg ? msg + ' ' : '') + 'Expected SameValue(' + String(actual) + ', ' + String(expected) + ')');
    }
};
assert.notSameValue = function(actual, unexpected, msg) {
    if (Object.is(actual, unexpected)) {
        $ERROR((msg ? msg + ' ' : '') + 'Expected not SameValue(' + String(actual) + ', ' + String(unexpected) + ')');
    }
};
assert.throws = function(expectedErrorConstructor, func, msg) {
    let threw = false;
    try {
        func();
    } catch (err) {
        threw = true;
        if (!(err instanceof expectedErrorConstructor)) {
            $ERROR((msg ? msg + ' ' : '') + 'Expected ' + expectedErrorConstructor.name + ', got ' + String(err));
        }
    }
    if (!threw) {
        $ERROR((msg ? msg + ' ' : '') + 'Expected exception ' + expectedErrorConstructor.name + ' but none thrown');
    }
};

function verifyProperty(obj, name, desc) {
    const actual = Object.getOwnPropertyDescriptor(obj, name);
    if (!actual) $ERROR('Missing property ' + String(name));
    if ('value' in desc) assert.sameValue(actual.value, desc.value, 'value mismatch');
    if ('writable' in desc) assert.sameValue(actual.writable, desc.writable, 'writable mismatch');
    if ('enumerable' in desc) assert.sameValue(actual.enumerable, desc.enumerable, 'enumerable mismatch');
    if ('configurable' in desc) assert.sameValue(actual.configurable, desc.configurable, 'configurable mismatch');
}
function verifyNotWritable(obj, name) {
    const d = Object.getOwnPropertyDescriptor(obj, name);
    if (d && d.writable) $ERROR(String(name) + ' should not be writable');
}
function verifyNotEnumerable(obj, name) {
    const d = Object.getOwnPropertyDescriptor(obj, name);
    if (d && d.enumerable) $ERROR(String(name) + ' should not be enumerable');
}
function verifyConfigurable(obj, name) {
    const d = Object.getOwnPropertyDescriptor(obj, name);
    if (!d || !d.configurable) $ERROR(String(name) + ' should be configurable');
}
function isConstructor(f) {
    try { Reflect.construct(function(){}, [], f); return true; } catch (e) { return false; }
}
function runTestCase(fn) {
    if (fn() !== true) $ERROR('runTestCase returned non-true');
}
globalThis.__helix_done__ = null;
function $DONE(err) {
    if (err) {
        globalThis.__helix_done__ = 'ERR:' + String(err);
    } else {
        globalThis.__helix_done__ = 'OK';
    }
}
const $DONOTEVALUATE = function() { $ERROR('$DONOTEVALUATE reached'); };
";

#[derive(Default, Debug)]
struct Meta {
    only_strict: bool,
    is_async: bool,
    is_module: bool,
    negative_phase: Option<String>,
    negative_type: Option<String>,
    includes: Vec<String>,
}

fn parse_frontmatter(src: &str) -> Meta {
    let mut meta = Meta::default();
    let Some(start) = src.find("/*---") else {
        return meta;
    };
    let rest = &src[start + 5..];
    let Some(end) = rest.find("---*/") else {
        return meta;
    };
    let yaml = &rest[..end];
    let mut in_neg = false;
    let mut in_includes = false;
    for line in yaml.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("flags:") {
            in_neg = false;
            in_includes = false;
            if trimmed.contains("onlyStrict") {
                meta.only_strict = true;
            }
            if trimmed.contains("async") {
                meta.is_async = true;
            }
            if trimmed.contains("module") {
                meta.is_module = true;
            }
            continue;
        }
        if trimmed.starts_with("negative:") {
            in_neg = true;
            in_includes = false;
            continue;
        }
        if trimmed.starts_with("includes:") {
            in_includes = true;
            in_neg = false;
            if let Some(bracket) = trimmed.strip_prefix("includes:").map(str::trim) {
                if bracket.starts_with('[') && bracket.ends_with(']') {
                    for part in bracket[1..bracket.len() - 1].split(',') {
                        let p = part.trim();
                        if !p.is_empty() {
                            meta.includes.push(p.to_owned());
                        }
                    }
                    in_includes = false;
                }
            }
            continue;
        }
        if !line.starts_with(' ') && !line.starts_with('\t') && !trimmed.is_empty() {
            in_neg = false;
            in_includes = false;
        }
        if in_neg {
            if let Some(v) = trimmed.strip_prefix("phase:") {
                meta.negative_phase = Some(v.trim().to_owned());
            } else if let Some(v) = trimmed.strip_prefix("type:") {
                meta.negative_type = Some(v.trim().to_owned());
            }
        } else if in_includes {
            if let Some(item) = trimmed.strip_prefix('-') {
                meta.includes.push(item.trim().to_owned());
            }
        }
    }
    meta
}

fn collect_js_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        if p.is_dir() {
            collect_js_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "js") {
            out.push(p);
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Outcome {
    Pass,
    Fail,
    Skip,
}

fn run_single(path: &Path) -> (Outcome, String) {
    let src = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) => return (Outcome::Fail, format!("read error: {e}")),
    };
    let meta = parse_frontmatter(&src);
    if meta.is_module {
        return (Outcome::Skip, String::from("module flag unsupported"));
    }
    for inc in &meta.includes {
        let supported = matches!(
            inc.as_str(),
            "assert.js" | "sta.js" | "propertyHelper.js" | "isConstructor.js" | "fnGlobalObject.js"
        );
        if !supported {
            return (
                Outcome::Skip,
                format!("harness include '{inc}' unavailable"),
            );
        }
    }

    let mut realm = match JsRealm::new(JsRuntimeLimits::default()) {
        Ok(r) => r,
        Err(e) => return (Outcome::Fail, format!("realm init: {e}")),
    };
    if let Err(e) = realm.eval_script(MINIMAL_HARNESS, "harness.js", ScriptKind::Classic) {
        return (Outcome::Fail, format!("harness error: {e}"));
    }

    let script = if meta.only_strict {
        format!("\"use strict\";\n{src}")
    } else {
        src
    };
    let label = path.to_string_lossy().into_owned();
    let res = realm.eval_script(&script, &label, ScriptKind::Classic);
    let _ = realm.drain_microtasks(1_000);

    if let Some(ref neg_phase) = meta.negative_phase {
        return match res {
            Err(err) => {
                if neg_phase == "parse" && err.kind != JsErrorKind::SyntaxError {
                    return (
                        Outcome::Fail,
                        format!(
                            "expected parse SyntaxError ({:?}), got {err}",
                            meta.negative_type
                        ),
                    );
                }
                (Outcome::Pass, format!("expected negative {neg_phase}"))
            }
            Ok(_) => (
                Outcome::Fail,
                format!(
                    "expected negative {neg_phase}/{:?}, but succeeded",
                    meta.negative_type
                ),
            ),
        };
    }

    if let Err(err) = res {
        return (Outcome::Fail, err.to_string());
    }

    if meta.is_async {
        let done = realm.eval_script("globalThis.__helix_done__", "done.js", ScriptKind::Classic);
        return match done {
            Ok(JsValue::String(s)) if s == "OK" => (Outcome::Pass, String::from("async OK")),
            other => (Outcome::Fail, format!("async $DONE mismatch: {other:?}")),
        };
    }

    (Outcome::Pass, String::from("OK"))
}

#[test]
fn runs_vendored_tc39_test262_subset_and_reports_honestly() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/test262");
    assert!(
        root.exists(),
        "missing vendored Test262 directory: {}",
        root.display()
    );
    let mut files = Vec::new();
    collect_js_files(&root, &mut files);
    assert_eq!(files.len(), 45, "expected 45 unmodified Test262 fixtures");

    let mut pass = 0_usize;
    let mut fail = 0_usize;
    let mut skip = 0_usize;
    let mut failures = Vec::new();

    for f in &files {
        let (outcome, detail) = run_single(f);
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace('\\', "/");
        match outcome {
            Outcome::Pass => pass += 1,
            Outcome::Skip => {
                skip += 1;
                println!("SKIP: {rel} ({detail})");
            }
            Outcome::Fail => {
                fail += 1;
                failures.push(format!("FAIL: {rel} ({detail})"));
            }
        }
    }

    for line in &failures {
        println!("{line}");
    }
    println!(
        "TEST262_SUMMARY total={} pass={} fail={} skip={}",
        files.len(),
        pass,
        fail,
        skip
    );
    assert!(
        pass >= 30,
        "expected strong core Test262 pass count, got {pass}"
    );
    assert_eq!(
        fail,
        0,
        "unexpected Test262 failures:\n{}",
        failures.join("\n")
    );
}
