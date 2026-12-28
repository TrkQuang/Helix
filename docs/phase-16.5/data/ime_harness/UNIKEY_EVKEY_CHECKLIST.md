# Phase 16.5 UniKey / EVKey / Windows Vietnamese IME Test Checklist

Test matrix: run with BOTH **Telex** and **VNI** across:
- Windows built-in Vietnamese Telex / VNI
- UniKey (4.x, SendInput/Unicode, NFC precomposed)
- EVKey (5.x, Unicode, NFC precomposed)

## Contexts (5/5)
1. **AddressBar** (`Ctrl+L`): type `Tieengs Vieetj` -> `Tiếng Việt`, Backspace during preedit, Escape cancel.
2. **FindBar** (`Ctrl+F`): type `Việt Nam`, verify find match count updates without duplicate characters.
3. **DevToolsConsole** (`F12`): type `"Chào Việt Nam"`, verify no duplicate commit or garbled diacritics.
4. **SettingsInput** (Settings -> Profile name / Vault search): type `Hồ sơ cá nhân`, cancel with Escape mid-preedit.
5. **WebContent** (open generated `vietnamese_ime_test.html`):
   - `<input type="text">`
   - `<textarea>` (multi-line + Enter + Backspace)
   - `contenteditable="true"`

## Required Phrases
- `Tiếng Việt` (Telex: `Tieengs Vieetj`, VNI: `Tie6ng1 Vie6t5`)
- `Cộng hòa xã hội chủ nghĩa Việt Nam`
- `Độc lập - Tự do - Hạnh phúc`
- `đ Đ ư ơ â ă ê ô`

## Pass Criteria (per IME x Context)
- [ ] Zero duplicate committed characters (e.g. never `Tiếngg` or `àà`).
- [ ] Zero dropped tone marks / diacritics.
- [ ] Backspace edits preedit or deletes exactly 1 grapheme cluster cleanly.
- [ ] Escape cancels active preedit WITHOUT blurring `<input>`.
- [ ] Switching tab (`Ctrl+Tab`) or focus (`F6`) cancels active preedit cleanly.
- [ ] IME candidate window tracks caret cleanly at 100%, 125%, 150%, 175%, and 200% DPI.
- [ ] Record any real UniKey/EVKey quirks honestly (NOT marked PASS if untested interactively).