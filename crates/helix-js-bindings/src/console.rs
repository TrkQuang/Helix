//! Cycle-safe, byte-bounded browser `console` (`log`, `info`, `warn`, `error`, `debug`).

use std::cell::RefCell;
use std::rc::Rc;

use helix_js::{JsRealm, JsValue};

/// Severity level emitted by `console.*`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ConsoleLevel {
    /// `console.log`
    Log,
    /// `console.info`
    Info,
    /// `console.warn`
    Warn,
    /// `console.error`
    Error,
    /// `console.debug`
    Debug,
}

impl ConsoleLevel {
    /// Lowercased label matching browser `DevTools` conventions.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::Info => "info",
            Self::Warn => "warn",
            Self::Error => "error",
            Self::Debug => "debug",
        }
    }
}

/// Single formatted message captured from JavaScript `console.*`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleEntry {
    /// Console severity level.
    pub level: ConsoleLevel,
    /// Formatted UTF-8 output message (bounded, cycle-safe).
    pub message: String,
}

/// Bounded in-memory log buffer shared between JS `console.*` callbacks and Rust runtime.
#[derive(Clone, Debug)]
pub struct ConsoleBuffer {
    inner: Rc<RefCell<ConsoleState>>,
}

#[derive(Debug)]
struct ConsoleState {
    entries: Vec<ConsoleEntry>,
    used_bytes: usize,
    max_bytes: usize,
    dropped_count: usize,
}

impl ConsoleBuffer {
    /// Creates a new bounded console buffer capped at `max_bytes`.
    pub fn new(max_bytes: usize) -> Self {
        Self {
            inner: Rc::new(RefCell::new(ConsoleState {
                entries: Vec::new(),
                used_bytes: 0,
                max_bytes: max_bytes.max(128),
                dropped_count: 0,
            })),
        }
    }

    /// Appends a formatted entry, truncating oversize messages and respecting `max_bytes`.
    pub fn push(&self, level: ConsoleLevel, mut message: String) {
        let mut st = self.inner.borrow_mut();
        let per_msg_cap = (st.max_bytes / 4).max(128);
        if message.len() > per_msg_cap {
            let mut end = per_msg_cap;
            while end > 0 && !message.is_char_boundary(end) {
                end -= 1;
            }
            message.truncate(end);
            message.push_str("...[truncated]");
        }
        if st.used_bytes.saturating_add(message.len()) > st.max_bytes {
            st.dropped_count += 1;
            return;
        }
        st.used_bytes += message.len();
        st.entries.push(ConsoleEntry { level, message });
    }

    /// Returns a cloned snapshot of all retained entries.
    pub fn entries(&self) -> Vec<ConsoleEntry> {
        self.inner.borrow().entries.clone()
    }

    /// Total retained message bytes.
    pub fn used_bytes(&self) -> usize {
        self.inner.borrow().used_bytes
    }

    /// Number of entries dropped because `max_bytes` was reached.
    pub fn dropped_count(&self) -> usize {
        self.inner.borrow().dropped_count
    }

    /// Clears all buffered entries.
    pub fn clear(&self) {
        let mut st = self.inner.borrow_mut();
        st.entries.clear();
        st.used_bytes = 0;
        st.dropped_count = 0;
    }
}

/// Formats `console.*` arguments supporting basic `%s`, `%d`, `%i`, `%f` substitution.
pub fn format_console_args(args: &[JsValue]) -> String {
    if args.is_empty() {
        return String::new();
    }
    if let JsValue::String(ref fmt) = args[0] {
        if fmt.contains('%') && args.len() > 1 {
            let mut out = String::with_capacity(fmt.len() + 16);
            let mut arg_idx = 1_usize;
            let mut chars = fmt.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch == '%' && arg_idx < args.len() {
                    match chars.peek().copied() {
                        Some('s') => {
                            let _ = chars.next();
                            out.push_str(&args[arg_idx].to_diagnostic_string());
                            arg_idx += 1;
                            continue;
                        }
                        Some('d' | 'i') => {
                            let _ = chars.next();
                            let num = match &args[arg_idx] {
                                JsValue::Int(i) => i.to_string(),
                                JsValue::Float(f) => format!("{}", f.trunc() as i64),
                                _ => String::from("NaN"),
                            };
                            out.push_str(&num);
                            arg_idx += 1;
                            continue;
                        }
                        Some('f') => {
                            let _ = chars.next();
                            let num = match &args[arg_idx] {
                                JsValue::Float(f) => f.to_string(),
                                JsValue::Int(i) => i.to_string(),
                                _ => String::from("NaN"),
                            };
                            out.push_str(&num);
                            arg_idx += 1;
                            continue;
                        }
                        Some('%') => {
                            let _ = chars.next();
                            out.push('%');
                            continue;
                        }
                        _ => {}
                    }
                }
                out.push(ch);
            }
            for extra in &args[arg_idx..] {
                out.push(' ');
                out.push_str(&extra.to_diagnostic_string());
            }
            return out;
        }
    }
    args.iter()
        .map(JsValue::to_diagnostic_string)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Installs `console.{log,info,warn,error,debug}` backed by `buffer` into `realm`.
///
/// # Errors
/// Returns [`helix_js::JsError`] if realm is disposed or registration fails.
pub fn install_console(realm: &JsRealm, buffer: &ConsoleBuffer) -> Result<(), helix_js::JsError> {
    for (name, level) in [
        ("log", ConsoleLevel::Log),
        ("info", ConsoleLevel::Info),
        ("warn", ConsoleLevel::Warn),
        ("error", ConsoleLevel::Error),
        ("debug", ConsoleLevel::Debug),
    ] {
        let buf = buffer.clone();
        realm.register_namespaced_fn(
            "console",
            name,
            Box::new(move |args| {
                buf.push(level, format_console_args(args));
                Ok(JsValue::Undefined)
            }),
        )?;
    }
    Ok(())
}
