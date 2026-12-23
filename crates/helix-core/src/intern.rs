//! String interning and compact [`Atom`] handles for tag, attribute, and property names.

use std::collections::HashMap;
use std::rc::Rc;

/// An opaque interned string handle referencing storage inside a [`StringInterner`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Atom(u32);

impl Atom {
    /// Returns the raw numeric identifier of this atom.
    pub fn raw(self) -> u32 {
        self.0
    }
}

/// A single-threaded string interner storing each unique string once via `Rc<str>`.
#[derive(Debug, Default)]
pub struct StringInterner {
    strings: Vec<Rc<str>>,
    map: HashMap<Rc<str>, Atom>,
}

impl StringInterner {
    /// Creates an empty interner.
    pub fn new() -> Self {
        Self::default()
    }

    /// Interns `s`, returning an existing [`Atom`] if already present.
    ///
    /// # Panics
    ///
    /// Panics if more than `u32::MAX` distinct strings are interned.
    pub fn intern(&mut self, s: &str) -> Atom {
        if let Some(&atom) = self.map.get(s) {
            return atom;
        }
        let id = u32::try_from(self.strings.len()).expect("StringInterner atom capacity exceeded");
        let shared: Rc<str> = Rc::from(s);
        let atom = Atom(id);
        self.strings.push(Rc::clone(&shared));
        self.map.insert(shared, atom);
        atom
    }

    /// Interns `s` after folding ASCII uppercase bytes (`A`–`Z`) to lowercase.
    ///
    /// Non-ASCII characters are preserved verbatim per WHATWG ASCII case-insensitive rules.
    /// Does not allocate when `s` contains no ASCII uppercase bytes.
    pub fn intern_ascii_lowercase(&mut self, s: &str) -> Atom {
        if s.bytes().any(|b| b.is_ascii_uppercase()) {
            let lowered = s.to_ascii_lowercase();
            self.intern(&lowered)
        } else {
            self.intern(s)
        }
    }

    /// Looks up the [`Atom`] for `s` without inserting it.
    pub fn get(&self, s: &str) -> Option<Atom> {
        self.map.get(s).copied()
    }

    /// Resolves `atom` back to its interned string slice, if valid for this interner.
    pub fn resolve(&self, atom: Atom) -> Option<&str> {
        self.strings.get(atom.0 as usize).map(Rc::as_ref)
    }

    /// Returns the number of unique interned strings.
    pub fn len(&self) -> usize {
        self.strings.len()
    }

    /// Returns `true` if no strings have been interned.
    pub fn is_empty(&self) -> bool {
        self.strings.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intern_returns_identical_atoms_for_equal_strings() {
        let mut interner = StringInterner::new();
        assert!(interner.is_empty());

        let empty = interner.intern("");
        assert_eq!(interner.resolve(empty), Some(""));

        let a1 = interner.intern("div");
        let a2 = interner.intern("div");
        let b = interner.intern("span");

        assert_eq!(a1, a2);
        assert_ne!(a1, b);
        assert_eq!(interner.len(), 3);
        assert_eq!(interner.get("div"), Some(a1));
        assert_eq!(interner.get("missing"), None);
        assert_eq!(interner.resolve(Atom(999)), None);
    }

    #[test]
    fn intern_ascii_lowercase_folds_ascii_only() {
        let mut interner = StringInterner::new();
        let canonical = interner.intern("div");
        assert_eq!(interner.intern_ascii_lowercase("DiV"), canonical);
        assert_eq!(interner.intern_ascii_lowercase("div"), canonical);

        let non_ascii = interner.intern_ascii_lowercase("ÉΩ-A");
        assert_eq!(interner.resolve(non_ascii), Some("ÉΩ-a"));
    }
}
