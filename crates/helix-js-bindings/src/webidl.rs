//! Lightweight Web IDL conversion semantics, prototype inheritance metadata, and `DOMException` mapping.

use helix_js::{JsError, JsValue};

/// Standard Web IDL / `DOMException` error names used across DOM and Web API bindings.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DomExceptionName {
    /// Web IDL `TypeError`.
    TypeError,
    /// Web IDL `SyntaxError` (e.g. invalid CSS selector or token).
    SyntaxError,
    /// `InvalidCharacterError` (e.g. whitespace in `classList` token).
    InvalidCharacterError,
    /// `HierarchyRequestError` (DOM §4.2.4 invalid parent/child insertion).
    HierarchyRequestError,
    /// `NotFoundError` (node not a child of parent).
    NotFoundError,
    /// `NotSupportedError` (unsupported operation on node type).
    NotSupportedError,
    /// `InvalidStateError` (e.g. re-entrant dispatch or disposed object).
    InvalidStateError,
    /// `AbortError` (operation aborted via `AbortSignal`).
    AbortError,
    /// `SecurityError` (SOP / CORS / blocked URL scheme).
    SecurityError,
}

impl DomExceptionName {
    /// Canonical Web IDL error name string.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TypeError => "TypeError",
            Self::SyntaxError => "SyntaxError",
            Self::InvalidCharacterError => "InvalidCharacterError",
            Self::HierarchyRequestError => "HierarchyRequestError",
            Self::NotFoundError => "NotFoundError",
            Self::NotSupportedError => "NotSupportedError",
            Self::InvalidStateError => "InvalidStateError",
            Self::AbortError => "AbortError",
            Self::SecurityError => "SecurityError",
        }
    }

    /// Constructs a [`JsError`] tagged with this Web IDL / `DOMException` name.
    pub fn into_js_error(self, message: impl Into<String>) -> JsError {
        JsError::dom_exception(self.as_str(), message)
    }
}

/// Ensures at least `min` arguments were passed to a host method, else throws `TypeError`.
///
/// # Errors
/// Returns a `TypeError` [`JsError`] if `args.len() < min`.
pub fn require_args(method: &str, args: &[JsValue], min: usize) -> Result<(), JsError> {
    if args.len() < min {
        return Err(DomExceptionName::TypeError.into_js_error(format!(
            "{method}: expected at least {min} argument(s), got {}",
            args.len()
        )));
    }
    Ok(())
}

/// Returns argument `idx` or `&JsValue::Undefined` if omitted.
pub fn arg_at(args: &[JsValue], idx: usize) -> &JsValue {
    args.get(idx).unwrap_or(&JsValue::Undefined)
}

/// Web IDL `DOMString` conversion distinguishing `Symbol` rejection and exact primitive formatting.
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn to_dom_string(value: &JsValue) -> Result<String, JsError> {
    match value {
        JsValue::String(s) => Ok(s.clone()),
        JsValue::Undefined => Ok(String::from("undefined")),
        JsValue::Null => Ok(String::from("null")),
        JsValue::Bool(b) => Ok(if *b {
            String::from("true")
        } else {
            String::from("false")
        }),
        JsValue::Int(i) => Ok(i.to_string()),
        JsValue::Float(f) => {
            if f.is_nan() {
                Ok(String::from("NaN"))
            } else if f.is_infinite() {
                Ok(if f.is_sign_positive() {
                    String::from("Infinity")
                } else {
                    String::from("-Infinity")
                })
            } else if *f == 0.0 {
                Ok(String::from("0"))
            } else {
                Ok(format!("{f}"))
            }
        }
        JsValue::BigInt(b) => Ok(b.clone()),
        JsValue::Symbol(_) => {
            Err(DomExceptionName::TypeError.into_js_error("Cannot convert Symbol to DOMString"))
        }
        JsValue::Array(items) => {
            let mut parts = Vec::with_capacity(items.len());
            for item in items {
                if item.is_nullish() {
                    parts.push(String::new());
                } else {
                    parts.push(to_dom_string(item)?);
                }
            }
            Ok(parts.join(","))
        }
        JsValue::Object(_) | JsValue::Function(_) | JsValue::Bytes(_) => {
            Ok(value.to_diagnostic_string())
        }
    }
}

/// Web IDL `USVString` conversion (Rust `String` is already valid UTF-8 without lone surrogates).
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn to_usv_string(value: &JsValue) -> Result<String, JsError> {
    to_dom_string(value)
}

/// Web IDL nullable `DOMString?` conversion (`null` and `undefined` map to `None`).
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn to_nullable_dom_string(value: &JsValue) -> Result<Option<String>, JsError> {
    if value.is_nullish() {
        Ok(None)
    } else {
        to_dom_string(value).map(Some)
    }
}

/// Reads an optional string argument, falling back to `default` when omitted or `undefined`.
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn optional_string(args: &[JsValue], idx: usize, default: &str) -> Result<String, JsError> {
    let val = arg_at(args, idx);
    if matches!(val, JsValue::Undefined) {
        Ok(default.to_owned())
    } else {
        to_dom_string(val)
    }
}

/// Web IDL `boolean` conversion matching ECMAScript `ToBoolean`.
pub fn to_boolean(value: &JsValue) -> bool {
    match value {
        JsValue::Undefined | JsValue::Null => false,
        JsValue::Bool(b) => *b,
        JsValue::Int(i) => *i != 0,
        JsValue::Float(f) => *f != 0.0 && !f.is_nan(),
        JsValue::String(s) => !s.is_empty(),
        JsValue::BigInt(b) => b != "0" && b != "-0",
        JsValue::Array(_)
        | JsValue::Object(_)
        | JsValue::Function(_)
        | JsValue::Symbol(_)
        | JsValue::Bytes(_) => true,
    }
}

/// Web IDL `double` conversion (rejects `Symbol` and non-finite `unrestricted double` omitted cases).
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn to_double(value: &JsValue) -> Result<f64, JsError> {
    match value {
        JsValue::Null => Ok(0.0),
        JsValue::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        JsValue::Int(i) => Ok(f64::from(*i)),
        JsValue::Float(f) => Ok(*f),
        JsValue::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Ok(0.0)
            } else {
                Ok(trimmed.parse::<f64>().unwrap_or(f64::NAN))
            }
        }
        JsValue::Symbol(_) => {
            Err(DomExceptionName::TypeError.into_js_error("Cannot convert Symbol to double"))
        }
        _ => Ok(f64::NAN),
    }
}

/// Web IDL `long` (`i32`) conversion using `ToInt32` semantics.
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn to_long(value: &JsValue) -> Result<i32, JsError> {
    let d = to_double(value)?;
    if !d.is_finite() || d == 0.0 {
        return Ok(0);
    }
    let trunc = d.trunc();
    let wrapped = trunc.rem_euclid(4_294_967_296.0);
    if wrapped >= 2_147_483_648.0 {
        Ok((wrapped - 4_294_967_296.0) as i32)
    } else {
        Ok(wrapped as i32)
    }
}

/// Web IDL `unsigned long` (`u32`) conversion using `ToUint32` semantics.
///
/// # Errors
/// Returns `TypeError` if `value` is a `Symbol`.
pub fn to_unsigned_long(value: &JsValue) -> Result<u32, JsError> {
    let d = to_double(value)?;
    if !d.is_finite() || d == 0.0 {
        return Ok(0);
    }
    let wrapped = d.trunc().rem_euclid(4_294_967_296.0);
    #[allow(clippy::cast_sign_loss)]
    Ok(wrapped as u32)
}

/// Declarative descriptor for a Web IDL interface and its prototype parent.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct InterfaceDescriptor {
    /// Interface name (e.g. `"Element"`).
    pub name: &'static str,
    /// Parent interface name (e.g. `Some("Node")`), or `None` for root interfaces.
    pub parent: Option<&'static str>,
}

/// Registry describing the Web IDL interface inheritance graph exposed by Helix.
#[derive(Clone, Debug, Default)]
pub struct InterfaceRegistry {
    descriptors: Vec<InterfaceDescriptor>,
}

impl InterfaceRegistry {
    /// Creates an empty interface registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates the default Helix Phase 10 Web IDL interface hierarchy.
    pub fn phase10_defaults() -> Self {
        let mut r = Self::new();
        for (name, parent) in [
            ("EventTarget", None),
            ("Window", Some("EventTarget")),
            ("AbortSignal", Some("EventTarget")),
            ("Node", Some("EventTarget")),
            ("Document", Some("Node")),
            ("DocumentFragment", Some("Node")),
            ("DocumentType", Some("Node")),
            ("Element", Some("Node")),
            ("HTMLElement", Some("Element")),
            ("CharacterData", Some("Node")),
            ("Text", Some("CharacterData")),
            ("Comment", Some("CharacterData")),
            ("Event", None),
            ("CustomEvent", Some("Event")),
            ("UIEvent", Some("Event")),
            ("MouseEvent", Some("UIEvent")),
            ("KeyboardEvent", Some("UIEvent")),
            ("InputEvent", Some("UIEvent")),
            ("Location", None),
            ("Navigator", None),
            ("CSSStyleDeclaration", None),
            ("DOMTokenList", None),
            ("MutationObserver", None),
            ("AbortController", None),
            ("Headers", None),
            ("Request", None),
            ("Response", None),
        ] {
            r.register(name, parent);
        }
        r
    }

    /// Registers an interface and optional parent interface.
    pub fn register(&mut self, name: &'static str, parent: Option<&'static str>) {
        self.descriptors.push(InterfaceDescriptor { name, parent });
    }

    /// Returns all registered descriptors in declaration order.
    pub fn descriptors(&self) -> &[InterfaceDescriptor] {
        &self.descriptors
    }

    /// Returns `true` if `name` inherits from (or equals) `ancestor`.
    pub fn inherits_from(&self, name: &str, ancestor: &str) -> bool {
        let mut cur = Some(name);
        let mut guard = 0_usize;
        while let Some(c) = cur {
            if c == ancestor {
                return true;
            }
            guard += 1;
            if guard > self.descriptors.len() + 1 {
                return false;
            }
            cur = self
                .descriptors
                .iter()
                .find(|d| d.name == c)
                .and_then(|d| d.parent);
        }
        false
    }
}
