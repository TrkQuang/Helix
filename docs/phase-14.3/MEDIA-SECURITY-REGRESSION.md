# Báo cáo hồi quy bảo mật Media (`Media Security Regression`) — Helix Phase 14.3

**Nhánh:** `feature/phase-14.3-native-gpu-presentation`  
**Cổng chất lượng:** `GATE F / G7` — **PASS**  
**Ngày kiểm chứng:** 2026-12-25  

## 1. Lệnh kiểm thử thực tế

```text
cargo test --features servo-engine --test media_sandbox_logonsid_p14_3 --test media_hardening_security --test media_d3d11_shared_texture -- --nocapture
```

Kết quả tổng hợp: **15/15 PASS** (0 fail, 0 ignored).

## 2. Chi tiết từng bộ kiểm thử

### 2.1. `media_d3d11_shared_texture` — **9/9 PASS** (`2.84s`)
- `nv12_bt601_vs_bt709_and_limited_vs_full_color_matrix` — **PASS** (`bt601_limited=(245,97,1)`, `bt709_limited=(255,106,0)`, `bt709_full=(241,106,9)`).
- `invalid_handle_rejection` — **PASS** (`INVALID_HANDLE_REJECTION_OK`).
- `device_removed_check_and_keyed_mutex_timeout` — **PASS** (`WAIT_TIMEOUT after 30ms for key=1`).
- `shared_texture_create_and_import_bgra8_and_nv12` — **PASS** (`320×180`).
- `adapter_mismatch_and_multi_adapter_rtx3050_intel_uhd` — **PASS** (`0xfee3 != 0x11119`).
- `producer_consumer_stress_and_texture_lifecycle_1000` — **PASS** (`vram_delta=-25.70MB`).
- `resource_release_after_utility_crash` — **PASS** (`dead_pid=2140`).
- `wmf_nv12_real_decode_to_shared_texture_and_gpu_color_conversion` — **PASS** (`480p`, `720p`, `1080p`: đều `5/5 via_dxgi_vram`, `cs=Bt709 range=Limited`).
- `cross_process_low_il_utility_to_browser_shared_nt_handle_transfer` — **PASS** (`util_pid=5408 il=0x1000 luid=0xfee3 gen=7 pixel_rgb=(191,191,191)`).

### 2.2. `media_hardening_security` — **4/4 PASS** (`0.48s`)
- `av_sync_clock_drift_stats_and_buffer_pool_limits` — **PASS**.
- `deterministic_ipc_protocol_fuzz_2500_inputs_zero_panics` — **PASS** (`cmd_accepted=267 evt_accepted=200`).
- `ipc_replay_duplicate_player_and_invalid_field_rejection` — **PASS** (`duplicate AuthHello rejected; closing session`, `duplicate player_id 1 already exists`).
- `live_low_il_sandbox_token_and_self_security_probe` — **PASS** (`il=0x1000 restricted=true in_job=true strict=true no_child=true win_temp_blocked=true user_profile_blocked=true parent_open_blocked=true child_spawn_blocked=true`).

### 2.3. `media_sandbox_logonsid_p14_3` — **2/2 PASS** (`5.24s`)
- `logon_sid_format_and_pipe_roundtrip` — **PASS** (`STAGE_F_LOGON_SID=S-1-5-5-0-806029`).
- `restricted_low_il_probe_and_dxva_480p_720p_1080p_wasapi` — **PASS** (`user_r=true`, `user_w=true`, `480p/720p/1080p` `gpu_frames=3 cpu_frames=0 err=None`).

## 3. Xác nhận không suy giảm an ninh

- Không nới lỏng `AppContainer` (`Caps=0`, `Low IL 0x1000`).
- Không nâng trần cứng `Job Object` (`512 MiB`).
- Không thêm bất kỳ `std::mem::transmute` hay fallback `Medium IL` nào.
- Kiểm chứng đầy đủ toàn bộ test suite workspace (bao gồm `sandbox_crash_recovery`, `origin_isolation_sop`, `media_av_sync_regression`) sẽ được thực hiện ở **Stage G** và **Stage I**.
