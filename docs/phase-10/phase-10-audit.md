# Helix Engine — Phase 10 Repository & Git Audit

- **Audit Date**: `2026-12-24`
- **Branch Created**: `feature/phase-10-dom-webapis` (from `main` at `fe14cb8`)
- **Working Tree Before Branching**: Clean (`## main...origin/main`)
- **Unsafe Code Policy**: `#![forbid(unsafe_code)]` across **all 16 workspace crates**

## 1. Git Ancestry & Branch Verification

| Ref | Commit | Summary |
|---|---|---|
| `main` / `origin/main` | `fe14cb8` | `Merge branch 'feature/phase-9-javascript' into main` |
| `feature/phase-9-javascript` | `e84e7ef` | `bench,docs(phase-9): add JS release benchmarks, memory report, and PHASE-9-REPORT (Milestone 7)` |
| `origin/feature/phase-8-runtime` | `d3dc8d6` | `bench,docs: add Phase 8 benchmarks, browser window screenshot, conformance report, and PHASE-8-REPORT` |
| PR #2 merge commit | `5feabef` | `Merge pull request #2 from TrkQuang/feature/phase-8-runtime` |
| `origin/feature/phase-7-gpu` | `171cd5d` | Phase 7 GPU acceleration (merged into `main` via PR #1 `98730c4`) |
| `feature/phase-6-paint` | `d0a1387` | Phase 6 software rendering pipeline |

Verified via `git merge-base`:
- `merge-base(main, origin/main) = fe14cb8d42b608d4dcb053cb19a41b8311328f0a`
- `merge-base(main, feature/phase-9-javascript) = e84e7ef7ee2bc287d51f6730e893acc8580fb752`
- `merge-base(main, origin/feature/phase-8-runtime) = d3dc8d6cc864f644434519bdfd96b96b957ad6f8`

Both Phase 8 and Phase 9 are fully merged ancestors of `main` (`fe14cb8`).

## 2. Workspace Inventory (16 Crates)

`helix-core`, `helix-html`, `helix-events`, `helix-dom`, `helix-css`, `helix-style`, `helix-layout`, `helix-paint`, `helix-gpu`, `helix-network`, `helix-js`, `helix-js-bindings`, `helix-js-runtime`, `helix-runtime`, `helix-window`, `helix-browser`.

- Workspace edition: `2021`, `resolver = "2"`, `unsafe_code = "forbid"`, `missing_docs = "warn"`, `clippy::all = warn`, `clippy::pedantic = warn`.
- JavaScript engine: **QuickJS-NG** via `rquickjs = "0.15"` (`default-features = false, features = ["std", "array-buffer"]`, **no `rust-alloc`**) strictly encapsulated in `crates/helix-js`.
- DOM & Events source of truth: `helix-dom` (intrusive doubly-linked arena nodes inside `helix-core::Arena`, lazy `listeners: HashMap<NodeId, EventTargetState>`) and `helix-events` (WHATWG §2.9 capture → target → bubble `dispatch_event`).

## 3. Existing Interface Compatibility Audit

| Subsystem | Current State | Phase 10 Gap / Extension Needed |
|---|---|---|
| `helix-js` (`JsRealm`) | `eval_script`, `register_host_fn`, `register_namespaced_fn`, `drain_microtasks`, `cancel_handle`, `memory_usage`, `dispose` | Add `JsValue::Bytes` (`ArrayBuffer`), `dom_name` on `JsError`, `install_host_bootstrap` + `invoke_hook` with `Persistent<Object<'static>>` (dropped before `Context`/`Runtime`), Phase 10 `JsRuntimeLimits` fields |
| `helix-js-bindings` | `ToHelixJs`/`FromHelixJs`, `HostObjectRegistry`, `ConsoleBuffer`, `HostEnvironmentInstaller` | Add `webidl.rs` conversions & interface registry, `HostObjectRegistry::intern`/`resolve_key`/`release_key`, expanded `HostObjectTag` |
| `helix-js-runtime` | `DocumentJsRuntime` (1-to-1 with `DocumentSession`), `discover_scripts`, `MicrotaskScheduler`, `JsDiagnostic` | Share `Rc<RefCell<Document>>` via `DomHostState`, add Web IDL JS bootstrap (`WeakRef`/`FinalizationRegistry`), DOM/Event/Window/Location/Navigator/CSSOM/Timers/MutationObserver/Fetch bindings |
| `helix-dom` | Core CRUD, attributes, namespaces, cloning, adoption, normalize, `TreeSink`, `dispatch_event` | Add `text_content`, `set_text_content`, `node_value`, `contains`, `get_element_by_id`, `head_element`, `body_element`, `title`/`set_title`, `serialize_inner_html`, `SharedDocSink` |
| `helix-events` | `Event`, `EventTargetState`, `dispatch_event` (capture → target → bubble, `once`, `passive`, `stopPropagation`, `stopImmediatePropagation`) | Ready as-is; JS dispatch steps through `EventTargetState` without holding `RefCell` across callbacks |
| `helix-html` | Pull-based `Tokenizer<'a>` + `TreeBuilder<S>` (`html5lib-tests` verified) | Add `Cow<'a, str>` input, `insert_at_cursor`, `completed_script`, and `IncrementalHtmlParser<S>` for parser-blocking scripts & `document.write()` |
| `helix-network` | `GET`/`HEAD`, HTTP/1.1 + `rustls` TLS, `ResourceKind::Script`, `SchemePolicy`, bounded worker pool | Add `HttpMethod::Post`, `ResourceKind::Fetch`, custom request headers/body (rejecting forbidden headers), response headers/`status_text`, SOP + explicit CORS validation helpers |
| `helix-runtime` | `ActiveDocumentData` owns `Document` directly, runs scripts after full HTML parse, no timers | Switch `ActiveDocumentData::doc` to `Rc<RefCell<Document>>`, preserve `document(&self) -> Option<Ref<'_, Document>>`, add `FrameUpdateKind::StyleAndPaint`, cache parsed `Stylesheet`s, wire native input to JS listeners, drain nav/fetch side effects, add `next_timer_deadline`/`poll_timers`, drive `IncrementalHtmlParser` |
| `helix-window` | `winit 0.30` with `ControlFlow::Wait` | Upgrade `about_to_wait` to `ControlFlow::WaitUntil(deadline)` when timers exist; poll due timers in `new_events` |

## 4. Risks & Safeguards
- **Re-entrancy / `RefCell` panic**: Never hold `RefCell` borrows across JS execution; never re-enter `ctx.with()` from host callbacks.
- **`Persistent` drop order**: Drop `JsRealm::hooks` strictly before `context` and `runtime`.
- **Single source of truth**: Zero parallel JS DOM trees; zero second CSS parser; zero second event loop.
- **No push/merge**: All Phase 10 work stays on `feature/phase-10-dom-webapis` until explicitly requested.
