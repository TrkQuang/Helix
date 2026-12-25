# Phase 14.0 — Stage 4: Media Security Threat Model

- **Date:** 2026-12-25
- **Branch:** `feature/phase-14.0-media-foundation`

## 1. Security Architecture & Trust Boundaries

```text
+-------------------------------------------------------------------+
|  AppContainer Content Process (UNTRUSTED WEB CONTENT)             |
|  Caps=0 | Low IL (0x1000) | StrictHandle | NoChildProc | JobObj   |
+-------------------------------------------------------------------+
                |
                | \\.\pipe\helix-media-ac-* (dual unidirectional -cmd/-evt)
                | SDDL: D:(A;;GA;;;OW)(A;;GA;;;SY)(A;;GRGW;;;<exact-AC-SID>)S:(ML;;NW;;;LW)
                | 32-byte CSPRNG BCryptGenRandom AuthHello (constant-time eq)
                v
+-------------------------------------------------------------------+
|  Browser Process (TRUSTED BROKER — MediaBroker)                   |
|  Lazy spawn | Validates framing/limits | Never forwards Shutdown  |
|  Kills & reaps dead utility process | Auto-respawn on next play   |
+-------------------------------------------------------------------+
                |
                | \\.\pipe\LOCAL\helix-media-* (dual unidirectional -cmd/-evt)
                | SDDL: D:(A;;GA;;;OW)(A;;GA;;;SY)  (owner + SYSTEM only)
                | 32-byte CSPRNG BCryptGenRandom AuthHello (constant-time eq)
                v
+-------------------------------------------------------------------+
|  Isolated Media Utility Process (--media-process)                 |
|  Job Object: KILL_ON_JOB_CLOSE | ACTIVE_PROCESS_LIMIT=1 | 512 MiB |
|  Mitigations: apply_renderer_self_hardening()                     |
|  WMF: MFSTARTUP_NOSOCKET (no Winsock)                             |
|  I/O: In-memory IMFByteStream only (no untrusted disk access)     |
|  Bounds: 8 players | 64 MiB/stream | 16 MiB/frame | 4-slot pool   |
+-------------------------------------------------------------------+
                |                                 |
                v                                 v
        D3D11 / DXVA Decode              WASAPI Audio Thread
     (MFVideoFormat_RGB32/BGRA8)      (IAudioClock A/V sync)
```

## 2. Threat-by-Threat Mitigations & Evidence

| Threat | Mitigation | Verification |
|---|---|---|
| **Renderer escape via media codec exploit** | Untrusted web content executes in zero-cap `AppContainer`; WMF C++ parsers run in a **separate** `--media-process`, never inside the renderer or browser process | `media_servo_web` verified end-to-end inside `-M` AppContainer |
| **Unauthorized local process hijacking media IPC** | Dual unidirectional named pipes with `PIPE_REJECT_REMOTE_CLIENTS`, explicit owner+SYSTEM / exact-AppContainer-SID DACL + Low Mandatory Label `S:(ML;;NW;;;LW)`, plus 32-byte CSPRNG `AuthHello` verified with constant-time compare | `security_negative_tests` wrong token → `AuthAck(ok=false)` + non-zero exit |
| **Renderer killing shared Media Utility Process** | `run_renderer_bridge_session` explicitly terminates bridge session on `MediaCommand::Shutdown` without forwarding to the utility process | Source-verified in `crates/helix-media/src/broker.rs` |
| **Malformed / fuzz MP4 crashing browser** | Isolated `--media-process` absorbs decoder errors cleanly (`MediaEvent::Error`); even hard `TerminateProcess` leaves Browser Process alive, increments `crash_count`, reaps PID, and respawns cleanly | `security_negative_tests`: garbage MP4 → `Error`; forced kill → `spawn_count >= 2`, `crash_count >= 1`, fresh PID |
| **Memory exhaustion / frame bomb** | Hard caps enforced before allocation: `MAX_CONTROL_MSG_BYTES = 64 KiB`, `MAX_CHUNK_BYTES = 1 MiB`, `MAX_FRAME_MSG_BYTES = 16 MiB`, `MAX_VIDEO_WIDTH/HEIGHT = 4096×2160`, `MAX_STREAM_BUFFER_BYTES = 64 MiB`, `MAX_CONCURRENT_PLAYERS = 8`, `MAX_FRAME_POOL_SLOTS = 4`, Job Object `512 MiB` | `security_negative_tests`: 16 MiB+ oversized header rejected before alloc; 9th player rejected with limit error |
| **Network exfiltration from Media Utility Process** | `MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET)` disables Winsock initialization inside WMF; bytes enter strictly via IPC `IMFByteStream` | Source-verified in `crates/helix-media/src/wmf/mod.rs` |
| **Untrusted disk access** | `IMFSourceReader` reads exclusively from custom in-memory `MemoryByteStream` (`IMFByteStream`); zero temp files created for network media | Source-verified in `crates/helix-media/src/wmf/memory_stream.rs` |
| **Child process spawning from utility** | `apply_renderer_self_hardening()` (`NoChildProc`) + Job Object `ACTIVE_PROCESS_LIMIT = 1` | Source-verified in `crates/helix-media/src/utility.rs` & `broker.rs` |
| **Orphan utility processes** | Job Object `KILL_ON_JOB_CLOSE` + explicit `MediaBroker::shutdown()` in `ServoShell::shutdown()` | `--probe-media` and tests verified `LEFTOVER=0` |
| **Synchronous pipe deadlock DoS** | Replaced duplex handle with dual unidirectional pipes (`-cmd` / `-evt`) | Eliminated `task-5602` hang cleanly |

## 3. Honest Remaining Security Gaps (Documented for Phase 14.1)
1. **Utility process token:** Currently runs under the owner's user token hardened by **Job Object + `apply_renderer_self_hardening()` (`StrictHandle`, `NoChildProc`, DEP/ASLR) + `MFSTARTUP_NOSOCKET` + in-memory `IMFByteStream`**. It is **NOT** yet running inside a separate Windows `AppContainer` or Low-IL Restricted Token (because direct WASAPI + DXVA/D3D11 device activation under zero-cap `AppContainer` requires brokered audio/device handles).
2. **No per-origin media utility process:** All tabs share one lazily spawned `--media-process` (memory-optimal for 8 GB RAM hosts, though a codec crash temporarily interrupts playback across tabs before automatic respawn).
3. **`unsafe` surface:** Isolated strictly inside `crates/helix-media/src/{wmf/, wasapi.rs, pipe.rs}` (`unsafe_code = "deny"` at crate root); `crates/helix-servo-shell` and all other 18 safe crates retain `#![forbid(unsafe_code)]`.
