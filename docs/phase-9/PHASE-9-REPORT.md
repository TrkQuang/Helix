# Helix Engine — Phase 9 Final Report
## JavaScript Engine & Runtime Integration

- **Branch**: `feature/phase-9-javascript` (branched from `main` at `5feabef`; prerequisite UI redesign commit `4a76d34`)
- **Date**: `2026-12-23`
- **Unsafe Code Policy**: `#![forbid(unsafe_code)]` across **all 16** workspace crates
- **Push / Merge Status**: Local branch only — **not** pushed or merged to GitHub

---

## 1. Engine được chọn
**QuickJS-NG** thông qua **`rquickjs = "0.15.0"`** (`default-features = false, features = ["std", "array-buffer"]`, **tắt `rust-alloc`**), cô lập hoàn toàn bên trong `crates/helix-js`.

## 2. Lý do lựa chọn
Chi tiết ma trận 20 tiêu chí tại [javascript-engine-comparison.md](../research/javascript-engine-comparison.md) & ADR-0029:
- **Hard limits thật**: `set_memory_limit` (libc allocator), `set_max_stack_size`, `memory_usage()` chính xác.
- **Preemptive interrupt thật**: `set_interrupt_handler` hỗ trợ đồng thời timeout wall-clock và hủy đa luồng qua `Arc<AtomicBool>`, **không thể bị nuốt bởi `try/catch`**.
- **Nhẹ & nhanh**: khởi tạo realm ~`239 µs`, heap nhàn rỗi ~`96.9 KiB`, chỉ thêm 4 gói phụ vào `Cargo.lock`, build `x86_64-pc-windows-gnu` với `gcc 16.2.0` trong `28.7 s` (không cần `clang`/`bindgen`).
- **Loại `boa_engine 0.22.0`**: thiếu hard JS heap ceiling trong `boa_gc` và thiếu callback ngắt wall-clock / `AtomicBool`, dependency ICU/Temporal nặng.
- **Loại `v8 158.1.0`**: không hỗ trợ build `x86_64-pc-windows-gnu` (MSVC-only), +30–50+ MB binary, hàng chục MB RAM mỗi Isolate.

## 3. Kiến trúc tích hợp (3 crate mới — ADR-0030)
Chi tiết tại [javascript-runtime-architecture.md](../architecture/javascript-runtime-architecture.md):
- `crates/helix-js`: wrapper độc lập engine (`JsRealm`, `JsValue`, `JsError`, `JsRuntimeLimits`, `JsMemoryUsage`, `JsCancelHandle`). **Không** rò rỉ kiểu `rquickjs` ra public API.
- `crates/helix-js-bindings`: chuyển đổi `ToHelixJs`/`FromHelixJs`, `HostObjectRegistry` dựa trên `helix_core::Arena` (chặn use-after-dispose), `HostFunctionRegistry`, `HostEnvironmentInstaller` (sẵn sàng cho DOM/Web API Phase 10+), và `console` chống vòng lặp tròn.
- `crates/helix-js-runtime`: `DocumentJsRuntime` (1-1 với `DocumentSession`), `discover_scripts`, `MicrotaskScheduler`, `JsDiagnostic` phân loại rõ lỗi, và `dispose()`.

## 4. ECMAScript Compatibility
QuickJS-NG hỗ trợ sẵn ngôn ngữ & built-ins ES2023+ (`let`/`const`/`var`, arrow fns, closures, classes, template literals, destructuring, spread/rest, iterators, generators, strict/sloppy mode, `try/catch/finally`, prototypes, property descriptors, `Symbol`, `Map`/`Set`/`WeakMap`/`WeakSet`, `BigInt`, `Object`/`Array`/`String`/`Number`/`Boolean`/`Math`/`Date`/`RegExp`/`JSON`/`Promise`/`Error`/`TypedArray`/`ArrayBuffer`). Đã kiểm chứng thực tế trên `ecmascript_core` (5/5) và bộ Test262 chính thức (42/42 khả chạy).

## 5. Script Execution
- Thực thi **duy nhất trên main runtime thread**, tuyệt đối không chạy JS trên `helix-network` worker thread.
- Sửa bug thực tế phát hiện bởi Test262: `rquickjs::EvalOptions::default()` bật `strict: true` — đã đặt lại `opts.strict = false;` đúng chuẩn classic `<script>` HTML.

## 6. Execution Context
Mỗi `DocumentSession` sở hữu một `DocumentJsRuntime` (`JsRealm` + `HostObjectRegistry` + `ConsoleBuffer` + `MicrotaskScheduler`) gắn với `(nav_id, document_id, origin, cancel_token)`.

## 7. Document Lifecycle
- Điều hướng mới, `stop()`, hoặc đóng tab sẽ lập tức hủy `CancellationToken`, kích hoạt `AtomicBool` interrupt, và gọi `dispose()` để hủy toàn bộ `HostHandle` cùng QuickJS `Context`/`Runtime`.
- `ActiveDocumentData::drop` đảm bảo `dispose()` luôn chạy kể cả khi bỏ tham chiếu trực tiếp.
- Đã kiểm thử **10× điều hướng liên tiếp** + script chậm `250 ms`: không rò rỉ global, không thực thi script cũ.

## 8. Script Loading
- Mở rộng `helix-network`: `ResourceKind::Script`, `NetworkLimits::max_script_bytes` (`4 MiB`), `MimeType::is_javascript()` (WHATWG MIME Sniffing §4.3), ánh xạ `.js`/`.mjs`/`.cjs`.
- `discover_scripts` phân loại theo HTML §4.12.1.1: `ClassicInline`, `ClassicExternal`, `ClassicDefer`, `ClassicAsync`, `Module` (bỏ qua `application/json` data block).
- Tái sử dụng `validate_subresource_url` chặn trang `http(s)` tải script `file://`.
- Thứ tự thực thi: classic inline/external theo thứ tự tài liệu → `defer` theo thứ tự tài liệu → `async` khi tải xong. `<script type="module">` **không** chạy như classic (báo `UnsupportedFeature`).

## 9. Promise
Hỗ trợ đầy đủ `Promise`, chaining, nested microtasks, `Promise.reject`, exception trong `.then()`, và `set_host_promise_rejection_tracker` đưa vào buffer `UnhandledRejection` có giới hạn.

## 10. Microtask Scheduling
`MicrotaskScheduler` tích hợp trực tiếp với main thread (không tạo event loop cạnh tranh với `helix-window`). Chạy `perform_microtask_checkpoint()` sau mỗi script, giới hạn bởi `max_microtask_queue_size` (`10,000`), `max_execution_ms` (`500 ms`), và `CancellationToken`.

## 11. Rust Bindings
`ToHelixJs`/`FromHelixJs` (`bool`, `i32`, `f64`, `String`, `&str`, `Option<T>`, `Vec<T>`), `HostFunctionRegistry` (lỗi Rust → exception JS), `HostObjectRegistry` generational (`Arena`, kiểm tra `HostObjectTag`, chặn use-after-dispose), và `HostEnvironmentInstaller` làm cổng mở rộng cho Phase 10.

## 12. Console
`console.{log,info,warn,error,debug}` hỗ trợ nhiều tham số, format `%s`/`%d`/`%i`/`%f`/`%%`, snapshot đối tượng chống vòng lặp tròn (`[Circular]`, không treo), cắt chuỗi vượt `max_output_bytes`. Tích hợp CLI `--js-debug` cho `open`/`navigate` và lệnh `helix eval-js "<source>"`.

## 13. Resource Limits (`JsRuntimeLimits` — 10/10 verified)
- **Hard**: `max_heap_bytes` (`16 MiB`), `max_stack_bytes` (`512 KiB`), `max_script_bytes` (`4 MiB`), `max_pending_jobs` (`4,096`), `max_host_handles` (`8,192`), `max_scripts_per_document` (`64`), `max_execution_nesting` (`16`), `max_output_bytes` (`256 KiB`).
- **Soft**: `max_execution_ms` (`500 ms`), `max_microtask_queue_size` (`10,000`).
- **Telemetry**: `memory_usage()`.

## 14. Security Considerations
- `#![forbid(unsafe_code)]` trên toàn bộ 16 crate Helix; QuickJS-NG viết bằng C là rủi ro bộ nhớ nội tại được giảm thiểu bằng cô lập crate, hard heap/stack/interrupt caps, và **không** expose filesystem/process/network cho JS.
- Phase 9 **chưa** phải sandbox đa tiến trình đầy đủ (dành cho Phase 11+).

## 15. Test262 Results (45 file gốc không sửa)
Nguồn: `https://github.com/tc39/test262` commit `3bdf15a6e251c469fea90cc613486b84272785a7` (BSD-3-Clause, `2026-12-23`):
- **Pass**: `42` | **Fail**: `0` | **Skip**: `3` (do thiếu harness `testTypedArray.js`)
- Chi tiết: [javascript-conformance.md](../testing/javascript-conformance.md).

## 16. Fuzz Results
`crates/helix-js-runtime/tests/fuzz_and_security.rs`:
- **220/220** mẫu JS lỗi/độc hại (ngoặc chưa đóng, escape lỗi, `console.log` vòng lặp tròn, `JSON.parse` lỗi, `Proxy` thu hồi, `new Array(1e12)`): **0 panic**.
- Ngắt sạch `while(true){}`, `for(;;){}`, `try{while(true){}}catch{}`, Promise chain vô hạn, OOM, stack overflow, hủy đa luồng `AtomicBool`.
- **50×** chu kỳ create/dispose `DocumentJsRuntime`: không rò rỉ, stale handle trả `Disposed`.

## 17. Memory Benchmarks
Chi tiết tại [javascript-memory-report.md](../performance/javascript-memory-report.md):
- Heap JS nhàn rỗi (`MinimalHostEnv` + `console`): **`99,212 B` (~96.9 KiB)** (`malloc=110,440 B`, `objs=193`).
- Sau 5,000 object: `940,308 B`; sau `run_gc()` (`14.30 µs`): `111,199 B`.
- Độ lệch heap qua 20× điều hướng: **`0 bytes`**.

## 18. Performance Benchmarks (Release)
Chi tiết tại [javascript-benchmarks.md](../performance/javascript-benchmarks.md):
- `engine_init`: **`239.44 µs`** | `first_script`: **`137.30 µs`** | `repeated_short_script`: **`5.66 µs`**
- `host_fn_10k_calls`: **`2.59 ms`** (`0.26 µs/call`) | `alloc_5k_objects`: **`2.15 ms`** | `gc_reclaim`: **`14.30 µs`**
- `promise_enqueue_2k`: **`2.26 ms`** | `microtask_drain_2k`: **`0.46 ms`**
- `doc_context_create`: **`136.59 µs`** | `doc_context_dispose`: **`37.74 µs`**

## 19. Known Limitations
- Chưa có DOM API / Web APIs (`window`, `document`, `Element`, `EventTarget`, `fetch`, timers → Phase 10+).
- Chưa hỗ trợ parser re-entrancy cho `document.write()` trong `helix-html` (classic scripts chạy sau HTML parse).
- Chưa có module loader hoàn chỉnh cho `<script type="module">` (báo `UnsupportedFeature`, không chạy như classic).
- Không có optimizing JIT (interpreter bytecode QuickJS-NG).
- Chưa có multi-process renderer sandbox (Phase 11+).

## 20. Git Commits (`feature/phase-9-javascript`)
- `4a76d34` — `feat(helix-runtime,helix-window,helix-browser): modernize dark browser Chrome UI and New Tab Page` (prerequisite preserving uncommitted UI redesign)
- `eb3080d` — `docs(phase-9): add JS engine audit, comparison, architecture, and ADR-0029..0032 (Milestone 0)`
- `561a96a` — `feat(helix-js): integrate rquickjs behind engine-agnostic JsRealm with limits and interrupts (Milestone 1)`
- `b4b77af` — `feat(helix-js-bindings): add Rust-JS conversion, generational host handles, and cycle-safe console (Milestone 2)`
- `c2a0c6e` — `feat(helix-network,helix-js-runtime): add script loading, microtask scheduler, and DocumentJsRuntime (Milestone 3)`
- `a7f053e` — `feat(helix-runtime,helix-browser): integrate DocumentJsRuntime, script pipeline, --js-debug, eval-js, and 20/20 self-check (Milestone 4-5)`
- `47c5b1e` — `test(helix-js,helix-js-runtime): add Test262 subset harness, classic sloppy fix, security limits, and JS fuzz suite (Milestone 6)`
- *(Milestone 7 commit được tạo ngay sau khi chạy xong final workspace quality gates)*
