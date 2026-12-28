# Báo cáo Hỗ trợ IME & Gõ Tiếng Việt (`VIETNAMESE_IME_REPORT`) — Phase 16.2

- **Nhánh:** `feature/phase-16-compatibility-release`
- **Mốc mã nguồn:** `9139e46` (từ nền tảng Phase 16.1 `e8b34d0`)
- **Ngày lập:** `2026-12-26`
- **Tài liệu nguồn bằng chứng:**
  - [ime.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/ime.rs) (`668` dòng, `#![forbid(unsafe_code)]`)
  - [winit-0.30.13.diff](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/patches/winit-0.30.13.diff) (`208` dòng)
  - [test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt)
  - [test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)
  - [interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt) & [interactive_qa.json](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.json)
  - [ime_web_input.png](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/screenshots/interactive/ime_web_input.png) (`426,570 B`)

---

## 1. Vấn đề gốc trước Phase 16.2 (`e8b34d0`)

Trước Phase 16.2, đường nhập liệu IME tiếng Việt trên Windows gặp ba khuyết tật cấu trúc:
1. `window.rs` chỉ xử lý `WindowEvent::Ime(Ime::Commit(text))`; chưa xử lý `Ime::Enabled`, `Ime::Preedit`, `Ime::Disabled`, và chưa gọi `set_ime_allowed` / `set_ime_cursor_area`.
2. `dom_composition_event_enabled` mặc định là `false` trong `servo-config-0.9.0/prefs.rs:463`, khiến trang web không nhận `CompositionEvent`.
3. `winit 0.30.13` gốc trên Windows có 3 khoảng trống đối với bộ gõ tiếng Việt (Telex/VNI/TSF): bỏ qua `VK_PACKET` khi ánh xạ văn bản/phím logic nếu có `Control`/điều kiện đặc biệt, không chuyển tiếp các thông điệp orphan `WM_CHAR` (không đi kèm `WM_KEYDOWN`), và chưa xử lý `WM_UNICHAR`.

---

## 2. Kiến trúc giải pháp Phase 16.2

### 2.1. Máy trạng thái `ImeCompositionState` ([ime.rs](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/src/ime.rs))
- **Phân tách mục tiêu focus (`ImeFocusKind`):** `AddressBar`, `FindBar`, `DevToolsConsole`, `WebContent`, `None`. Tất cả đều giữ `#![forbid(unsafe_code)]`.
- **Xử lý chống chèn lặp (duplicate-insertion invariant) với Servo `0.9.0`:**
  - Trong `servo-script-0.9.0/dom/html/form_controls/text_input.rs`, `EditingAction::InsertCompositionText` thay thế selection hiện tại bằng preedit; `EndComposition` gọi `clear_selection()` mà **không** chèn `event.data`; `EditingAction::InsertText` (từ `ImeEvent::Commit`) chèn text mà không xóa text ngoài selection.
  - Vì vậy, khi commit lúc đang composing, `ime.rs` phát đúng thứ tự:
    1. `ServoComposition { state: Update, data: "" }` (nếu còn preedit khác rỗng) để xóa preedit đang chọn trong `<input>`/`<textarea>`.
    2. `ServoComposition { state: End, data: committed }` để phát `compositionend` và thu gọn selection.
    3. `ServoCommit(committed)` để chèn văn bản cuối cùng **chính xác một lần**.
  - `ImeAction::ServoDismiss` chỉ được phát khi mất focus khỏi `ImeFocusKind::WebContent` (vì `ImeEvent::Dismissed` trong Servo `0.9.0` sẽ blur phần tử về `FocusableArea::Viewport`).
- **Chuẩn hóa Unicode:** Cố ý **không** thêm dependency `unicode-normalization`; các bộ gõ tiếng Việt chuẩn Windows (Windows Telex/VNI, UniKey, EVKey) xuất chuỗi NFC dựng sẵn (`U+1EA0..=U+1EF9`, Latin-1, Latin Extended-A/B), còn NFD vẫn được giữ nguyên UTF-8 hợp lệ không hỏng dữ liệu.
- **Bảo vệ vị trí biên UTF-8:** `floor_char_boundary` xử lý chuỗi tiếng Việt nhiều byte; one-shot commit guard chỉ chặn đúng một bản echo composition.

### 2.2. Local patch `winit-0.30.13.diff` (`208` dòng)
Áp dụng qua `[patch.crates-io]` trong [Cargo.toml](file:///c:/Users/shuut/Documents/HelixEngine/crates/helix-servo-shell/Cargo.toml#L68):
- **`event_loop.rs`:**
  - Thêm trường `pending_high_surrogate: Option<u16>` trong `WindowState` (`window_state.rs`) để ghép đúng cặp UTF-16 surrogate (emoji/non-BMP) cho orphan `WM_CHAR`, và reset trên `WM_IME_STARTCOMPOSITION`, `WM_IME_ENDCOMPOSITION`, `WM_KILLFOCUS`.
  - Xử lý orphan `WM_CHAR` (khi `KeyEventBuilder` không ghép với `WM_KEYDOWN` trước đó) **chỉ khi** `w.ime_allowed && w.ime_state == ImeState::Disabled` để tránh bắn đôi cùng `GCS_RESULTSTR`.
  - Xử lý `WM_UNICHAR` (trả `TRUE` cho `UNICODE_NOCHAR`, phát `Ime::Commit` cho ký tự hợp lệ).
- **`keyboard.rs`:**
  - Thêm `VK_PACKET` vào nhánh xử lý `event_info.text` (`!ctrl_on || event_info.vkey == VK_PACKET`) và `PartialLogicalKey::TextOr(...)` để giữ đúng ký tự Unicode do `SendInput(KEYEVENTF_UNICODE)` gửi.
- **Ràng buộc DLL:** `dumpbin` ([release_build_dumpbin.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/release_build_dumpbin.txt)) xác nhận chỉ liên kết `imm32.dll` và các DLL hệ thống Windows, `FORBIDDEN_DLL_HITS=0`.

---

## 3. Bằng chứng kiểm thử & trực quan

### 3.1. Kiểm thử tự động (`PASS`)
- **`helix-servo-shell --lib`** ([test_results_full.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_full.txt)):
  - `ime::tests::floor_char_boundary_handles_multibyte_vietnamese` — `ok`
  - `ime::tests::one_shot_commit_guard_only_drops_single_composition_echo` — `ok`
  - `ime::tests::web_ime_rect_roundtrip_and_clear_on_blur` — `ok`
- **Integration `phase16_2_ime_input`** ([test_results_remaining.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/test_results_remaining.txt)): **`8/8 PASS` (`0.00s`)**:
  - `all_eight_vietnamese_phrases_telex_and_vni_web_no_duplicates`
  - `vni_phrases_in_chrome_inputs_address_find_and_devtools`
  - `vk_packet_vietnamese_and_processkey_fallback`
  - `orphan_wm_char_emoji_and_vietnamese_direct_commits`
  - `selection_replacement_and_paste_display_with_preedit`
  - `backspace_or_arrow_navigation_cancels_preedit_cleanly`
  - `escape_cancel_restores_original_text_without_blur`
  - `focus_and_tab_switches_cancel_composition_safely`

### 3.2. Kiểm thử tương tác HWND & ảnh chụp màn hình
- **`ime_web_input.png`** (`426,570 B`, `exit=0`, `frames=107`, `init_ms=502.05`, `elapsed_ms=3012.82`, `private_B=330,301,440`):
  - `interactive_qa.txt`: `FINAL='SY=0|IH=677|DPR=1.25|I=xin chào tiếng Việt Nguyễn Văn A |T=|C= — Helix'`
  - **Xác minh trực quan độ phân giải cao:** Văn bản tiếng Việt trong nội dung trang (`Trình duyệt Helix — Kiểm thử Phase 16.2`, `12px: Ă ă Â â Đ đ Ê ê Ô ô Ơ ơ Ư ư — sắc huyền hỏi ngã nặng ...`, `Bold 700 / Italic`) VÀ bên trong HTML `<input>` (`"xin chào tiếng Việt Nguyễn Văn A"`) hiển thị sắc nét, đầy đủ dấu thanh/dấu mũ, **không** mất ký tự và **không** lặp ký tự.
- **Lưu ý dữ liệu `ime_address.png`:** Trong [interactive_qa.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/interactive_qa.txt), kịch bản ghi `SHOT=0B` (`screenshot_exists: false`) và `FINAL='SY=432|IH=677|DPR=1.25|I=|T=|C= — Helix'` — cần bổ sung ảnh xác minh trực quan cho ô địa chỉ trong lượt QA thủ công kế tiếp.

---

## 4. Giới hạn còn mở & Trạng thái trung thực

| Hạng mục | Trạng thái | Ghi chú |
|---|---|---|
| Máy trạng thái IME, `CompositionEvent`, Chrome inputs (address/find/DevTools), web `<input>` | **`PASS`** | `8/8` integration + `3/3` unit + ảnh `ime_web_input.png` xác minh trực quan |
| Giao thức Win32 `VK_PACKET`, orphan `WM_CHAR`, `WM_UNICHAR`, UTF-16 surrogate pair | **`PASS`** | Vá `winit-0.30.13.diff` + kiểm thử tự động |
| Ứng dụng bộ gõ desktop bên thứ ba thực tế (**UniKey / EVKey vật lý**) | **`NOT_TESTED`** | Không thể chạy tương tác GUI UniKey/EVKey vật lý trong môi trường tự động; chỉ đã xác minh đúng giao thức Win32 mà các bộ gõ này sử dụng |
| Benchmark song song Brave (`M:vietnamese_ime` trong [bench_a_to_m.txt](file:///c:/Users/shuut/Documents/HelixEngine/docs/phase-16.2/data/bench_a_to_m.txt)) | **`NOT_TESTED`** | Yêu cầu tương tác soạn thảo tiếng Việt thủ công đồng thời trên hai trình duyệt |
