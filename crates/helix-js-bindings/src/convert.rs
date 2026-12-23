//! Rust <-> JavaScript value conversion traits built over [`helix_js::JsValue`].

use helix_js::{JsError, JsErrorKind, JsValue};

/// Converts a Rust value into an engine-agnostic [`JsValue`].
pub trait ToHelixJs {
    /// Converts `self` into [`JsValue`].
    fn to_helix_js(&self) -> JsValue;
}

/// Converts an engine-agnostic [`JsValue`] back into a typed Rust value.
pub trait FromHelixJs: Sized {
    /// Attempts to decode `value` into `Self`.
    ///
    /// # Errors
    /// Returns [`JsErrorKind::RuntimeException`] if types do not match.
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError>;
}

impl ToHelixJs for () {
    fn to_helix_js(&self) -> JsValue {
        JsValue::Undefined
    }
}

impl ToHelixJs for bool {
    fn to_helix_js(&self) -> JsValue {
        JsValue::Bool(*self)
    }
}

impl FromHelixJs for bool {
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError> {
        match value {
            JsValue::Bool(b) => Ok(*b),
            other => Err(type_err("boolean", other)),
        }
    }
}

impl ToHelixJs for i32 {
    fn to_helix_js(&self) -> JsValue {
        JsValue::Int(*self)
    }
}

impl FromHelixJs for i32 {
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError> {
        match value {
            JsValue::Int(i) => Ok(*i),
            JsValue::Float(f)
                if f.is_finite() && *f >= f64::from(Self::MIN) && *f <= f64::from(Self::MAX) =>
            {
                Ok(*f as Self)
            }
            other => Err(type_err("i32", other)),
        }
    }
}

impl ToHelixJs for f64 {
    fn to_helix_js(&self) -> JsValue {
        JsValue::Float(*self)
    }
}

impl FromHelixJs for f64 {
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError> {
        match value {
            JsValue::Float(f) => Ok(*f),
            JsValue::Int(i) => Ok(f64::from(*i)),
            other => Err(type_err("number", other)),
        }
    }
}

impl ToHelixJs for String {
    fn to_helix_js(&self) -> JsValue {
        JsValue::String(self.clone())
    }
}

impl ToHelixJs for &str {
    fn to_helix_js(&self) -> JsValue {
        JsValue::String((*self).to_owned())
    }
}

impl FromHelixJs for String {
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError> {
        match value {
            JsValue::String(s) => Ok(s.clone()),
            other => Err(type_err("string", other)),
        }
    }
}

impl<T: ToHelixJs> ToHelixJs for Option<T> {
    fn to_helix_js(&self) -> JsValue {
        match self {
            Some(v) => v.to_helix_js(),
            None => JsValue::Null,
        }
    }
}

impl<T: FromHelixJs> FromHelixJs for Option<T> {
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError> {
        if value.is_nullish() {
            Ok(None)
        } else {
            T::from_helix_js(value).map(Some)
        }
    }
}

impl<T: ToHelixJs> ToHelixJs for Vec<T> {
    fn to_helix_js(&self) -> JsValue {
        JsValue::Array(self.iter().map(ToHelixJs::to_helix_js).collect())
    }
}

impl<T: FromHelixJs> FromHelixJs for Vec<T> {
    fn from_helix_js(value: &JsValue) -> Result<Self, JsError> {
        match value {
            JsValue::Array(items) => items.iter().map(T::from_helix_js).collect(),
            other => Err(type_err("array", other)),
        }
    }
}

fn type_err(expected: &str, got: &JsValue) -> JsError {
    JsError::new(
        JsErrorKind::RuntimeException,
        format!("expected {expected}, got '{}'", got.to_diagnostic_string()),
    )
}
