# Web IDL Binding Analysis

- **Access Date**: `2026-12-24`
- **Primary Specification**: Web IDL Living Standard — https://webidl.spec.whatwg.org/

## 1. Goals for Phase 10
Phase 10 does not build a full Web IDL compiler. Instead, `crates/helix-js-bindings/src/webidl.rs` provides a clean, reusable binding foundation that encodes Web IDL semantics consistently across all DOM and Web API interfaces:

1. **Exact Primitive & Nullable Preservation** (no indiscriminate `ToString` coercion):
   - Distinguishes `undefined`, `null`, `boolean`, `number`, `string`, `object`, `function`, and binary `ArrayBuffer`/`TypedArray` (`JsValue::Bytes`).
2. **Conversion Functions** (`crates/helix-js-bindings/src/webidl.rs`):
   - `to_dom_string` / `to_usv_string` / `to_nullable_dom_string`
   - `to_boolean` (ECMAScript ToBoolean rules)
   - `to_long` (`i32`, JS `ToInt32` wrap semantics) / `to_unsigned_long` (`u32`) / `to_double` (`f64`)
   - `require_args`, `arg_at`, `optional_string` (missing args vs explicit `undefined` vs `null` vs default values)
3. **Prototype Inheritance Registry**:
   - `InterfaceDescriptor` & `InterfaceRegistry` capture interface names and parent chains (`EventTarget` → `Node` → `Element` → `HTMLElement`, `Node` → `Document`, `Node` → `DocumentFragment`, `Node` → `CharacterData` → `Text`/`Comment`, `EventTarget` → `Window`, `EventTarget` → `AbortSignal`, `Event` → `CustomEvent`/`UIEvent`/`MouseEvent`/`KeyboardEvent`/`InputEvent`).
4. **Exception Mapping**:
   - `JsError::dom_name` carries standard Web IDL / DOMException names (`TypeError`, `RangeError`, `SyntaxError`, `InvalidCharacterError`, `HierarchyRequestError`, `NotFoundError`, `NotSupportedError`, `InvalidStateError`, `AbortError`).
   - Inside `helix-js`, `make_host_function` throws real QuickJS `TypeError`/`RangeError`/`SyntaxError` instances or `DOMException`-named `Error` objects matching JS `err.name` checks.

## 2. Trade-Offs
- **Chosen**: Hand-authored lightweight Rust conversion helpers + small private JS prototype bootstrap (`web_bootstrap.js`).
- **Deferred**: Procedural Web IDL code generator (only justified once interface count grows substantially in later phases).
