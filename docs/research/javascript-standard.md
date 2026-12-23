# ECMAScript (ECMA-262) Specification Notes

- **Access Date**: 2026-12-23
- **Sources**:
  - `https://tc39.es/ecma262/`
  - `https://github.com/tc39/test262`
- **Inspection Scope**: Official specification abstract machine documentation and Test262 repository overview.

## Abstract Machine Architecture

ECMA-262 specifies a formal runtime model that an independent Rust JS VM (`helix-js`, Phases 8–9) must respect:

### 1. Execution Contexts & Call Stack
Each active invocation pushes an Execution Context onto the Execution Context Stack, carrying:
- `LexicalEnvironment` (`let`, `const`, block/function lexical bindings).
- `VariableEnvironment` (`var` bindings).
- `PrivateEnvironment` (class `#private` fields).
- `ThisBinding` (receiver semantics for strict/sloppy/arrow/method calls).
- Associated `Realm`.

### 2. Realms (Isolation Boundaries)
- Contains the Global Object, intrinsic objects (`Object`, `Array`, `Function`, `Promise`, etc.), and global environment record.
- Functions capture their creation `[[Realm]]`, ensuring cross-realm prototype checks behave according to spec (e.g., separate `Array.prototype` per iframe/realm).

### 3. Jobs, Job Queues & Promises
- Asynchronous continuation uses **Jobs** scheduled onto Job Queues (e.g., `HostEnqueuePromiseJob` for microtasks) executed only when the execution context stack drains.
- **Promises** maintain `pending` / `fulfilled` / `rejected` state and `PromiseReaction` records; `.then()`/`.catch()`/`.finally()` never invoke user callbacks synchronously.
- Host integration (Phase 9) coordinates ECMAScript microtask queues with HTML event-loop macrotasks (timers, DOM events, network completions).

### 4. Garbage Collection & DOM Cycles
- JS objects, closures, and prototypes form cyclic graphs requiring tracing GC (mark-and-sweep or generational collector).
- In Phase 9, cycles crossing the JS-heap <-> `helix-dom` arena boundary must be reclaimed deterministically (cycle tracing / wrapper liveness tracking).

## Planned Implementation Stages for `helix-js`

1. Lexer & recursive-descent / Pratt parser -> AST.
2. Bytecode compiler & stack/register VM interpreter (easier to debug, optimize, and support generators/`async`/`await` than a tree-walking interpreter).
3. Core values (`Undefined`, `Null`, `Boolean`, `Number`, `String`, `BigInt`, `Symbol`, `Object`), shapes/hidden classes (later optimization), prototypes, closures.
4. Built-ins, `Promise`, microtask job queue, and host bindings.
5. Continuous **Test262** conformance tracking—no compliance claims without measured Test262 pass rates.
