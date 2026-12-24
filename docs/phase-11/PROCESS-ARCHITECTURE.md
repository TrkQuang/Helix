# Helix Engine Process Isolation Architecture (Phase 11)

- **Date:** `2026-12-24`

## 1. Multi-Process Topology

```text
┌────────────────────────────────────────────────────────────────────┐
│                     Browser Process (Broker)                       │
│  • Window / Chrome UI / Session History / NavigationController     │
│  • RendererProcessHost + BrokerCapabilityGate                      │
│  • Network Service (helix-network: HTTP/1.1, rustls TLS, PNA, CORS)│
└───────────────────┬────────────────────────────────▲───────────────┘
                    │  helix-ipc (stdin pipe)        │  helix-ipc (stdout pipe)
                    │  HLXI v1 framed messages       │  validated & bounded
┌───────────────────▼────────────────────────────────┴───────────────┐
│           Sandboxed Renderer Worker (helix renderer-worker)        │
│  • Windows Job Object (ActiveProcessLimit=1, ProcessMemoryLimit,   │
│    KILL_ON_JOB_CLOSE, BasicUIRestrictions)                         │
│  • ProcessMitigationPolicy (StrictHandleCheck, ChildProcess block) │
│  • Zero network sockets, zero filesystem access, zero ResourceLoader│
│  • Isolated helix-html + helix-dom + helix-js-runtime (QuickJS-NG) │
└────────────────────────────────────────────────────────────────────┘
```

## 2. Responsibilities & Separation
- **Browser Process (Privileged):** Owns OS window, user input, navigation policy, `SchemePolicy`, `FileAccessPolicy`, `CspPolicySet`, `RendererCapabilities`, and the worker lifecycle.
- **Renderer Worker (`helix renderer-worker`):** Runs as a separate OS process spawned from the same `helix` executable. Never constructs `ResourceLoader`, never opens TCP/TLS sockets, never reads arbitrary files. All fetch requests must be sent over `helix-ipc` and approved by `BrokerCapabilityGate`.
- **Network Service (Logical Subsystem):** Lives inside the Broker process in Phase 11 (`helix-network::ResourceLoader`) enforcing TLS, PNA, redirects, CORS, and byte budgets. Splitting Network Service into its own low-privilege process is planned after IPC shared-memory buffers exist.
- **GPU Process:** Deferred — `wgpu` rendering remains in the Browser Process to avoid cross-process GPU texture sharing overhead on 8 GB hosts.

## 3. Windows Sandbox Enforcement Layers (`crates/helix-sandbox`)
1. **Windows Job Object (`CreateJobObjectW` + `SetInformationJobObject`):**
   - `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`: prevents orphaned renderers if the broker crashes.
   - `JOB_OBJECT_LIMIT_ACTIVE_PROCESS` (`ActiveProcessLimit = 1`): blocks spawning child processes.
   - `JOB_OBJECT_LIMIT_PROCESS_MEMORY`: hard OS commit cap per renderer worker.
   - `JOBOBJECT_BASIC_UI_RESTRICTIONS`: isolates clipboard, handles, desktop, exit-windows, display settings, global atoms, and system parameters.
2. **Renderer Self-Hardening (`SetProcessMitigationPolicy`):** Applied immediately at startup of `helix renderer-worker` (`ProcessStrictHandleCheckPolicy`, `ProcessChildProcessPolicy` / `NoChildProcessCreation`).
3. **Restricted Token / AppContainer (Honest Status):** `CreateRestrictedToken` inspection is attempted/reported where supported; **AppContainer** profile isolation is **NOT** enabled in Phase 11 (`appcontainer_active: false`) because full Win32 AppContainer spawning with inherited stdio pipes and CRT DLL ACLs requires dedicated provisioning code.

## 4. Lifecycle & Crash Recovery
- `RendererProcessHost` tracks `pid`, `nav_id`, `alive` state, and `SandboxEnforcementReport`.
- If the worker crashes (killed, panic, OOM, pipe EOF), `send_and_recv` returns `IpcError::PeerDisconnected` without panicking or crashing the Broker.
- `RendererProcessHost::recover()` terminates any lingering handle, drops the old Job Object, spawns a fresh sandboxed `helix renderer-worker`, verifies the `Ready` handshake, and resets `CorrelationTracker`.
