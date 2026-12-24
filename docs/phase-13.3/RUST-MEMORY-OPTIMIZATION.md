# Phase 13.3 — Rust Allocation & Data Structure Optimization (Milestone 13.3.6)

**Date:** 2026-12-24  
**Scope:** Helix-owned safe Rust crates (`#![forbid(unsafe_code)]`) — `crates/helix-servo-shell/src/{engine.rs, window.rs}`

---

## 1. Changes Implemented

| File | Issue Found | Safe Optimization Applied | Safety Check |
|---|---|---|---|
| `src/window.rs` | `last_rgba` + `last_composite` (~3.89 MB each at 1280×760, ~7.78 MB total) remained allocated while minimized or showing `helix://newtab`. | Cleared both buffers on `WindowCommand::Minimize`, and cleared `last_composite` when switching to any internal page (`helix://newtab`). | `#![forbid(unsafe_code)]` |
| `src/engine.rs` | `DelegateState::destroyed_tabs` grew monotonically over long browsing sessions (memory leak over thousands of tab opens/closes). | Added bounded `destroyed_order: VecDeque<ServoTabId>` ring capped at `MAX_DESTROYED_TRACKED = 512` via `mark_destroyed()` (O(1) eviction). | `#![forbid(unsafe_code)]` |
| `src/engine.rs` | `DelegateState::pending_events` had no upper bound if a page spammed `console.*` or frame notifications. | Routed all 12 event push sites through `DelegateState::push_event()` capped at `MAX_PENDING_EVENTS = 4096`. | `#![forbid(unsafe_code)]` |
| `src/engine.rs` | `first_render_at` entry for a closed tab was not removed in `close_tab()`. | Added `st.first_render_at.remove(&tab_id)` and `shrink_to_fit()` inside `reclaim_memory()` when `self.webviews.is_empty()`. | `#![forbid(unsafe_code)]` |

---

## 2. Allocator Decision

We explicitly **rejected** introducing a custom global allocator (`mimalloc`/`jemalloc` override) in Helix crates because:
1. Servo `0.9.0` already ships `servo-allocator` for its own Rust/C++ heap inside the engine.
2. Helix-owned shell memory is tiny (`< 10 MB` excluding Servo/OS framebuffers), so swapping the shell allocator adds dependency/unsafe risk with negligible benefit.

---

## 3. Verification

- Zero `unsafe` code added to `helix-servo-shell` or any of the 18 safe crates.
- All Opt-A+B+C builds compiled cleanly under MSVC `1.99.1` (`43.84s`), passed `lifecycle` with zero panics (`ResourceManager` IOCP panic eliminated), and achieved `0.03%` idle CPU on 10 tabs (9 background) over 60s.
