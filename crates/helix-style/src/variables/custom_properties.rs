//! CSS Custom Properties Level 1: token-level storage, inheritance, cycle detection, and `var()`.

use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

use helix_css::{ComponentValue, CssWideKeyword, Token, TokenKind};

use crate::cascade::{CascadedDeclarations, CustomCascadeValue};

/// Maximum recursion depth allowed when resolving nested `var()` references.
pub const MAX_VAR_DEPTH: usize = 32;
/// Maximum number of component values produced while expanding a single property (anti billion-laughs).
pub const MAX_EXPANDED_TOKENS: usize = 4_096;

/// Resolved value of a CSS custom property (`--*`).
#[derive(Clone, Debug, PartialEq)]
pub enum CustomPropertyValue {
    /// Valid token list ready for substitution via `var()`.
    Valid(Vec<ComponentValue>),
    /// Guaranteed-invalid value (initial value, cycle member, or failed substitution).
    GuaranteedInvalid,
}

/// Shareable inherited custom property map (`Rc`-wrapped so unchanged scopes allocate nothing).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CustomPropertyMap(pub Rc<BTreeMap<String, CustomPropertyValue>>);

impl CustomPropertyMap {
    /// Returns an empty custom property map.
    pub fn empty() -> Self {
        Self(Rc::new(BTreeMap::new()))
    }

    /// Looks up a custom property by exact case-sensitive name (e.g. `"--primary"`).
    pub fn get(&self, name: &str) -> Option<&CustomPropertyValue> {
        self.0.get(name)
    }

    /// Returns the number of custom properties stored in this scope.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Returns `true` if no custom properties are defined in this scope.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Resolves all custom properties on an element against `parent` using DFS cycle detection.
///
/// Returns `(map, changed)` so callers can share `Rc<InheritedStyle>` when unchanged.
pub fn resolve_custom_properties(
    parent: &CustomPropertyMap,
    cascaded: &CascadedDeclarations,
) -> (CustomPropertyMap, bool) {
    if cascaded.custom_properties.is_empty() {
        return (CustomPropertyMap(Rc::clone(&parent.0)), false);
    }

    // Collect local winning raw entries (before `var()` expansion).
    let mut local_raw: BTreeMap<String, CustomPropertyValue> = BTreeMap::new();
    let mut changed = false;

    for name in cascaded.custom_properties.keys() {
        let Some(winner) = cascaded.resolve_custom_property(name) else {
            continue;
        };
        let resolved_raw = match winner {
            CustomCascadeValue::Wide(CssWideKeyword::Initial) => {
                changed = true;
                CustomPropertyValue::GuaranteedInvalid
            }
            CustomCascadeValue::Wide(
                CssWideKeyword::Inherit
                | CssWideKeyword::Unset
                | CssWideKeyword::Revert
                | CssWideKeyword::RevertLayer,
            ) => continue,
            CustomCascadeValue::Tokens(tokens) => {
                changed = true;
                CustomPropertyValue::Valid(tokens.clone())
            }
        };
        local_raw.insert(name.clone(), resolved_raw);
    }

    if !changed {
        return (CustomPropertyMap(Rc::clone(&parent.0)), false);
    }

    let mut next_map = (*parent.0).clone();
    // Insert placeholders so cycle checks know which properties are defined on this element.
    for (name, val) in &local_raw {
        next_map.insert(name.clone(), val.clone());
    }

    // Resolve each locally declared custom property with DFS cycle detection.
    let mut resolved_cache: BTreeMap<String, CustomPropertyValue> = BTreeMap::new();
    let mut cycle_members: HashSet<String> = HashSet::new();
    for name in local_raw.keys() {
        let mut stack = Vec::new();
        let val = resolve_var_entry(
            name,
            &local_raw,
            parent,
            &mut stack,
            &mut resolved_cache,
            &mut cycle_members,
        );
        resolved_cache.insert(name.clone(), val);
    }

    for (name, val) in resolved_cache {
        if cycle_members.contains(&name) {
            next_map.insert(name, CustomPropertyValue::GuaranteedInvalid);
        } else {
            next_map.insert(name, val);
        }
    }

    (CustomPropertyMap(Rc::new(next_map)), true)
}

fn resolve_var_entry(
    name: &str,
    local_raw: &BTreeMap<String, CustomPropertyValue>,
    parent: &CustomPropertyMap,
    stack: &mut Vec<String>,
    cache: &mut BTreeMap<String, CustomPropertyValue>,
    cycles: &mut HashSet<String>,
) -> CustomPropertyValue {
    if let Some(cached) = cache.get(name) {
        return cached.clone();
    }
    if let Some(pos) = stack.iter().position(|n| n == name) {
        for member in &stack[pos..] {
            cycles.insert(member.clone());
        }
        return CustomPropertyValue::GuaranteedInvalid;
    }
    let Some(raw) = local_raw.get(name) else {
        return parent
            .get(name)
            .cloned()
            .unwrap_or(CustomPropertyValue::GuaranteedInvalid);
    };
    let CustomPropertyValue::Valid(tokens) = raw else {
        return CustomPropertyValue::GuaranteedInvalid;
    };

    if stack.len() >= MAX_VAR_DEPTH {
        return CustomPropertyValue::GuaranteedInvalid;
    }
    stack.push(name.to_owned());
    let mut budget = MAX_EXPANDED_TOKENS;
    let out = substitute_tokens(
        tokens,
        &mut |target| resolve_var_entry(target, local_raw, parent, stack, cache, cycles),
        0,
        &mut budget,
    );
    stack.pop();

    let result = match out {
        Some(expanded) if !cycles.contains(name) => CustomPropertyValue::Valid(expanded),
        _ => CustomPropertyValue::GuaranteedInvalid,
    };
    cache.insert(name.to_owned(), result.clone());
    result
}

/// Substitutes all `var()` references in `tokens` against an already-resolved [`CustomPropertyMap`].
///
/// Returns `None` if any `var()` resolves to guaranteed-invalid without a valid fallback,
/// or if recursion depth / expanded token caps are exceeded.
pub fn substitute_var_references(
    tokens: &[ComponentValue],
    vars: &CustomPropertyMap,
) -> Option<Vec<ComponentValue>> {
    let mut budget = MAX_EXPANDED_TOKENS;
    substitute_tokens(
        tokens,
        &mut |name| {
            vars.get(name)
                .cloned()
                .unwrap_or(CustomPropertyValue::GuaranteedInvalid)
        },
        0,
        &mut budget,
    )
}

fn substitute_tokens(
    tokens: &[ComponentValue],
    lookup: &mut dyn FnMut(&str) -> CustomPropertyValue,
    depth: usize,
    budget: &mut usize,
) -> Option<Vec<ComponentValue>> {
    if depth > MAX_VAR_DEPTH {
        return None;
    }
    let mut out = Vec::new();
    for cv in tokens {
        if *budget == 0 {
            return None;
        }
        match cv {
            ComponentValue::Function {
                name, arguments, ..
            } if name.eq_ignore_ascii_case("var") => {
                let (var_name, fallback) = parse_var_function(arguments)?;
                match lookup(&var_name) {
                    CustomPropertyValue::Valid(ref vals) => {
                        if vals.len() > *budget {
                            return None;
                        }
                        *budget -= vals.len();
                        out.extend(vals.iter().cloned());
                    }
                    CustomPropertyValue::GuaranteedInvalid => {
                        let fb = fallback?;
                        let expanded = substitute_tokens(fb, lookup, depth + 1, budget)?;
                        out.extend(expanded);
                    }
                }
            }
            ComponentValue::Function {
                name,
                arguments,
                span,
            } => {
                let expanded_args = substitute_tokens(arguments, lookup, depth + 1, budget)?;
                *budget = budget.checked_sub(1)?;
                out.push(ComponentValue::Function {
                    name: name.clone(),
                    arguments: expanded_args,
                    span: *span,
                });
            }
            ComponentValue::SimpleBlock {
                kind,
                values: inner,
                span,
            } => {
                let expanded_inner = substitute_tokens(inner, lookup, depth + 1, budget)?;
                *budget = budget.checked_sub(1)?;
                out.push(ComponentValue::SimpleBlock {
                    kind: *kind,
                    values: expanded_inner,
                    span: *span,
                });
            }
            ComponentValue::Token(_) => {
                *budget = budget.checked_sub(1)?;
                out.push(cv.clone());
            }
        }
    }
    Some(out)
}

fn parse_var_function(args: &[ComponentValue]) -> Option<(String, Option<&[ComponentValue]>)> {
    let mut idx = 0_usize;
    while args.get(idx).is_some_and(ComponentValue::is_whitespace) {
        idx += 1;
    }
    let ComponentValue::Token(Token {
        kind: TokenKind::Ident(name),
        ..
    }) = args.get(idx)?
    else {
        return None;
    };
    if !name.starts_with("--") {
        return None;
    }
    idx += 1;
    while args.get(idx).is_some_and(ComponentValue::is_whitespace) {
        idx += 1;
    }
    if idx >= args.len() {
        return Some((name.clone(), None));
    }
    if !matches!(
        args.get(idx),
        Some(ComponentValue::Token(Token {
            kind: TokenKind::Comma,
            ..
        }))
    ) {
        return None;
    }
    // Preserve exact tokens after ',' (including empty fallback `var(--x,)`).
    Some((name.clone(), Some(&args[idx + 1..])))
}
