//! Engine-agnostic JavaScript value, script-kind, memory, and execution statistics types.

use std::fmt;

/// Distinguishes classic global scripts from ECMAScript module scripts.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ScriptKind {
    /// Classic script evaluated in global scope.
    #[default]
    Classic,
    /// ECMAScript module script (requires module resolver/loader; never run as classic).
    Module,
}

/// Engine-agnostic JavaScript value snapshot returned across the `helix-js` boundary.
#[derive(Clone, Debug, PartialEq)]
pub enum JsValue {
    /// `undefined`.
    Undefined,
    /// `null`.
    Null,
    /// Boolean primitive.
    Bool(bool),
    /// Exact 32-bit signed integer primitive.
    Int(i32),
    /// IEEE-754 double-precision floating-point number.
    Float(f64),
    /// UTF-8 string primitive.
    String(String),
    /// Decimal string representation of an ECMAScript `BigInt`.
    BigInt(String),
    /// Snapshot of an Array's elements (bounded).
    Array(Vec<JsValue>),
    /// Snapshot of an Object's enumerable own key-value pairs (bounded).
    Object(Vec<(String, JsValue)>),
    /// Opaque function summary (display name if known).
    Function(String),
    /// Opaque symbol summary (description if known).
    Symbol(String),
    /// Raw binary bytes serialized as an ECMAScript `ArrayBuffer`.
    Bytes(Vec<u8>),
}

impl JsValue {
    /// Formats this value compactly for developer diagnostics and `console` output.
    pub fn to_diagnostic_string(&self) -> String {
        match self {
            Self::Undefined => String::from("undefined"),
            Self::Null => String::from("null"),
            Self::Bool(b) => b.to_string(),
            Self::Int(i) => i.to_string(),
            Self::Float(f) => format_number(*f),
            Self::String(s) => s.clone(),
            Self::BigInt(b) => format!("{b}n"),
            Self::Array(items) => {
                let parts: Vec<String> = items.iter().map(Self::to_diagnostic_string).collect();
                format!("[{}]", parts.join(", "))
            }
            Self::Object(entries) => {
                let parts: Vec<String> = entries
                    .iter()
                    .map(|(k, v)| format!("{k}: {}", v.to_diagnostic_string()))
                    .collect();
                format!("{{ {} }}", parts.join(", "))
            }
            Self::Function(name) => {
                if name.is_empty() {
                    String::from("[Function (anonymous)]")
                } else {
                    format!("[Function: {name}]")
                }
            }
            Self::Symbol(desc) => format!("Symbol({desc})"),
            Self::Bytes(bytes) => format!("[ArrayBuffer {} bytes]", bytes.len()),
        }
    }

    /// Returns `true` for `undefined` or `null`.
    pub const fn is_nullish(&self) -> bool {
        matches!(self, Self::Undefined | Self::Null)
    }
}

impl fmt::Display for JsValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_diagnostic_string())
    }
}

fn format_number(n: f64) -> String {
    if n.is_nan() {
        String::from("NaN")
    } else if n.is_infinite() {
        if n.is_sign_positive() {
            String::from("Infinity")
        } else {
            String::from("-Infinity")
        }
    } else if n == 0.0 {
        String::from("0")
    } else {
        format!("{n}")
    }
}

/// Exact JavaScript allocator telemetry reported by QuickJS-NG (`memory_usage()`).
///
/// Tracks **only** the JavaScript VM heap — distinct from native Rust heap or GPU memory.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct JsMemoryUsage {
    /// Bytes currently allocated by the JS VM allocator.
    pub malloc_size: i64,
    /// Hard configured malloc limit in bytes (`0` = unlimited).
    pub malloc_limit: i64,
    /// Bytes actively used by live JS structures.
    pub memory_used_size: i64,
    /// Active allocation count in the JS VM allocator.
    pub malloc_count: i64,
    /// Live JS object count.
    pub obj_count: i64,
    /// Live JS string count.
    pub str_count: i64,
    /// Live JS atom count.
    pub atom_count: i64,
    /// Live JS function count.
    pub js_func_count: i64,
    /// Live JS array count.
    pub array_count: i64,
}

/// Telemetry counters accumulated by a [`crate::JsRealm`].
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct JsExecutionStats {
    /// Total scripts evaluated (classic).
    pub scripts_executed: u64,
    /// Total scripts that failed with syntax, runtime, or limit errors.
    pub script_errors: u64,
    /// Total microtask checkpoints executed.
    pub microtask_checkpoints: u64,
    /// Total unhandled Promise rejections observed.
    pub unhandled_rejections: u64,
    /// Total host function invocations from JavaScript.
    pub host_calls: u64,
    /// Total execution time spent inside JS eval + jobs (nanoseconds).
    pub total_eval_ns: u64,
}

/// Result of calling a Rust host function registered on a [`crate::JsRealm`].
pub type JsHostCallback = Box<dyn FnMut(&[JsValue]) -> Result<JsValue, crate::JsError> + 'static>;
