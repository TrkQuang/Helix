//! Platform-neutral Windows/Servo IME composition state machine.
//!
//! Tracks active IME focus, preedit text, cursor range, caret exclusion rectangle,
//! and duplicate-commit suppression for both Helix Chrome text inputs (address bar,
//! find bar, DevTools console) and Servo `0.9.0` web content (`<input>`, `<textarea>`,
//! `contenteditable`).
//!
//! # Servo `0.9.0` duplicate-insertion invariant
//!
//! In `servo-script-0.9.0/dom/html/form_controls/text_input.rs`:
//! - `EditingAction::InsertCompositionText(text)` replaces the current selection and
//!   selects the newly inserted range `[start, start + text.len())`.
//! - `EditingAction::EndComposition(..)` calls `clear_selection()` and does **not**
//!   insert `event.data`.
//! - `EditingAction::InsertText(text)` (from `ImeEvent::Commit`) inserts `text` at the
//!   current selection without removing any unselected text.
//!
//! Meanwhile, in `servo-script-0.9.0/dom/document/editing.rs`, `contenteditable`
//! editing hosts return `false` for `StartComposition` / `EndComposition`.
//!
//! To ensure committed text is inserted **exactly once** across both `<input>`/`<textarea>`
//! and `contenteditable`, committing while composing always emits:
//! 1. `ServoComposition { state: Update, data: "" }` (if non-empty preedit is still live)
//!    so `<input>`/`<textarea>` deletes the active selected preedit text.
//! 2. `ServoComposition { state: End, data: committed }` to fire `compositionend` and
//!    collapse the selection cleanly.
//! 3. `ServoCommit(committed)` to insert the final text via `EditingAction::InsertText`
//!    exactly once.
//!
//! In addition, `ImeEvent::Dismissed` in `servo-script-0.9.0` blurs the focused element
//! back to `FocusableArea::Viewport`. Therefore [`ImeAction::ServoDismiss`] is emitted
//! only on focus loss away from [`ImeFocusKind::WebContent`], never on routine
//! composition end or Escape cancellation.
//!
//! # Unicode normalization trade-off
//!
//! [`normalize_input_text`] intentionally does **not** perform NFC normalization because
//! this crate avoids adding a `unicode-normalization` dependency. Standard Windows
//! Vietnamese IMEs (Windows Telex/VNI, UniKey, EVKey) already emit precomposed NFC code
//! points (`U+1EA0..=U+1EF9`, Latin-1, Latin Extended-A/B), which are preserved verbatim;
//! decomposed NFD input remains valid UTF-8 and is not corrupted.

#![forbid(unsafe_code)]

/// Windows virtual-key code for `VK_PROCESSKEY` (key consumed by IME).
pub const VK_PROCESSKEY: u16 = 0x00E5;

/// Windows virtual-key code for `VK_PACKET` (`SendInput(KEYEVENTF_UNICODE)`).
pub const VK_PACKET: u16 = 0x00E7;

/// Active text-input target owning IME composition state.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ImeFocusKind {
    /// Browser address bar / omnibox.
    AddressBar,
    /// Find-in-page query field.
    FindBar,
    /// DevTools console command input.
    DevToolsConsole,
    /// Settings panel text input (profile name, vault search, credentials, etc.).
    SettingsInput,
    /// Active Servo `WebView` document.
    WebContent,
    /// No text input currently holds focus.
    #[default]
    None,
}

impl ImeFocusKind {
    /// Returns `true` when focus is in a Helix Chrome text input field.
    pub const fn is_chrome_text_input(self) -> bool {
        matches!(
            self,
            Self::AddressBar | Self::FindBar | Self::DevToolsConsole | Self::SettingsInput
        )
    }

    /// Returns `true` when OS IME input should be allowed for this focus target.
    pub const fn allows_ime(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// Mirror of `keyboard_types::CompositionState` so this module stays feature-independent.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ServoCompState {
    /// `compositionstart` / `EditingAction::StartComposition`.
    Start,
    /// `compositionupdate` / `EditingAction::InsertCompositionText`.
    Update,
    /// `compositionend` / `EditingAction::EndComposition`.
    End,
}

/// Mirror of `winit::event::Ime` so this module compiles without `servo-engine`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeInputEvent {
    /// OS IME composition session enabled.
    Enabled,
    /// Active preedit text and optional UTF-8 `(start, end)` highlight/caret range.
    Preedit {
        /// Preedit string (empty clears the current preedit).
        text: String,
        /// Optional UTF-8 byte range within `text`.
        cursor: Option<(usize, usize)>,
    },
    /// Committed final text (may arrive with or without a preceding composition).
    Commit(String),
    /// OS IME composition session ended or disabled.
    Disabled,
}

/// Ordered action emitted by [`ImeCompositionState`] for the shell event loop to apply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImeAction {
    /// Update the live preedit overlay inside a Helix Chrome text field.
    ChromePreeditUpdate {
        /// Target Chrome text input.
        target: ImeFocusKind,
        /// Preedit text to display inline.
        text: String,
        /// Optional UTF-8 byte range within `text`.
        cursor: Option<(usize, usize)>,
    },
    /// Clear the live preedit overlay inside a Helix Chrome text field.
    ChromePreeditClear {
        /// Target Chrome text input.
        target: ImeFocusKind,
    },
    /// Commit final text into a Helix Chrome text field.
    ChromeCommit {
        /// Target Chrome text input.
        target: ImeFocusKind,
        /// Normalized committed text.
        text: String,
    },
    /// Forward a composition lifecycle event to Servo `WebView`.
    ServoComposition {
        /// Composition transition state.
        state: ServoCompState,
        /// Composition string data.
        data: String,
    },
    /// Forward a single committed text insertion to Servo `WebView`.
    ServoCommit(String),
    /// Dismiss Servo's active input method (note: blurs focused element to viewport).
    ServoDismiss,
    /// No-op action.
    None,
}

/// Result of classifying a raw key-down event against IME fallback rules.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KeyTextDecision {
    /// Forward the normalized text directly (e.g. `VK_PACKET`, dead-key output, emoji).
    ForwardText(String),
    /// Proceed with normal keyboard event routing.
    ForwardKey,
    /// Suppress this keystroke because the IME owns it (`VK_PROCESSKEY` or live preedit).
    Suppress,
}

/// Combined display state for rendering inline IME preedit in Chrome text fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreeditDisplay {
    /// Display string with `preedit` spliced into `base_text` at `selection_range`.
    pub text: String,
    /// UTF-8 byte range of the underlined preedit span inside `text`, if non-empty.
    pub underline_range: Option<(usize, usize)>,
    /// UTF-8 byte offset of the caret inside `text`.
    pub caret_utf8: usize,
}

/// Pure state machine coordinating OS IME events, Chrome inputs, and Servo web content.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImeCompositionState {
    focus: ImeFocusKind,
    enabled: bool,
    composing: bool,
    preedit: String,
    cursor: Option<(usize, usize)>,
    web_ime_rect: Option<(i32, i32, i32, i32)>,
    /// One-shot duplicate-echo guard armed only when a composition cycle commits.
    /// Cleared on the next `Enabled`, non-empty `Preedit`, focus change, tab switch,
    /// or matching echo so legitimate repeated characters typed outside composition
    /// are never suppressed.
    last_commit_guard: Option<String>,
}

impl ImeCompositionState {
    /// Creates a new idle IME state machine with [`ImeFocusKind::None`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the active IME focus target.
    pub const fn focus(&self) -> ImeFocusKind {
        self.focus
    }

    /// Returns whether the OS IME session is currently enabled.
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns whether a composition cycle is currently active.
    pub const fn is_composing(&self) -> bool {
        self.composing
    }

    /// Returns the current preedit string.
    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    /// Returns the current preedit cursor UTF-8 byte range, if any.
    pub const fn cursor(&self) -> Option<(usize, usize)> {
        self.cursor
    }

    /// Returns the last reported Servo web IME caret rectangle `(x, y, w, h)`.
    pub const fn web_ime_rect(&self) -> Option<(i32, i32, i32, i32)> {
        self.web_ime_rect
    }

    /// Stores or clears the active Servo web IME caret rectangle `(x, y, w, h)`.
    pub fn set_web_ime_rect(&mut self, rect: Option<(i32, i32, i32, i32)>) {
        self.web_ime_rect = rect;
    }

    /// Returns `true` when the window should allow OS IME messages.
    pub const fn should_allow_os_ime(&self) -> bool {
        self.focus.allows_ime()
    }

    /// Clears the one-shot post-composition duplicate-commit guard (e.g. on paste/keydown).
    pub fn clear_commit_guard(&mut self) {
        self.last_commit_guard = None;
    }

    /// Processes an [`ImeInputEvent`] and returns the ordered [`ImeAction`]s to dispatch.
    pub fn handle_ime_event(&mut self, event: ImeInputEvent) -> Vec<ImeAction> {
        match event {
            ImeInputEvent::Enabled => {
                self.enabled = true;
                self.last_commit_guard = None;
                Vec::new()
            }
            ImeInputEvent::Preedit { text, cursor } => self.handle_preedit(&text, cursor),
            ImeInputEvent::Commit(raw) => self.handle_commit(&raw),
            ImeInputEvent::Disabled => self.handle_disabled(),
        }
    }

    fn handle_preedit(
        &mut self,
        raw_text: &str,
        raw_cursor: Option<(usize, usize)>,
    ) -> Vec<ImeAction> {
        if !self.focus.allows_ime() {
            return Vec::new();
        }
        let text = normalize_input_text(raw_text);
        let cursor = raw_cursor.map(|(a, b)| clamp_char_range(&text, a, b));
        let mut actions = Vec::new();

        if text.is_empty() {
            if self.composing {
                if self.focus.is_chrome_text_input() {
                    actions.push(ImeAction::ChromePreeditClear { target: self.focus });
                } else if self.focus == ImeFocusKind::WebContent && !self.preedit.is_empty() {
                    actions.push(ImeAction::ServoComposition {
                        state: ServoCompState::Update,
                        data: String::new(),
                    });
                }
                // Keep `self.composing = true` until `Commit` or `Disabled` closes the cycle.
            }
            self.preedit.clear();
            self.cursor = None;
            return actions;
        }

        // Starting a fresh preedit cancels any stale duplicate-commit echo guard.
        self.last_commit_guard = None;

        let starting = !self.composing;
        self.composing = true;
        self.preedit.clone_from(&text);
        self.cursor = cursor;

        if self.focus.is_chrome_text_input() {
            actions.push(ImeAction::ChromePreeditUpdate {
                target: self.focus,
                text,
                cursor,
            });
        } else if self.focus == ImeFocusKind::WebContent {
            if starting {
                actions.push(ImeAction::ServoComposition {
                    state: ServoCompState::Start,
                    data: String::new(),
                });
            }
            actions.push(ImeAction::ServoComposition {
                state: ServoCompState::Update,
                data: text,
            });
        }

        actions
    }

    fn handle_commit(&mut self, raw: &str) -> Vec<ImeAction> {
        if !self.focus.allows_ime() {
            self.reset_composition_flags();
            return Vec::new();
        }

        let committed = normalize_input_text(raw);
        let was_composing = self.composing;
        let had_live_preedit = !self.preedit.is_empty();

        if !was_composing
            && !committed.is_empty()
            && self.last_commit_guard.as_deref() == Some(committed.as_str())
        {
            // Suppress a single duplicate echo immediately following composition commit.
            self.last_commit_guard = None;
            return Vec::new();
        }

        self.composing = false;
        self.preedit.clear();
        self.cursor = None;

        if committed.is_empty() {
            return if was_composing {
                self.emit_cancel_for_target(had_live_preedit)
            } else {
                Vec::new()
            };
        }

        // Arm the one-shot duplicate guard only when closing an active composition cycle.
        self.last_commit_guard = if was_composing {
            Some(committed.clone())
        } else {
            None
        };

        let mut actions = Vec::new();
        if self.focus.is_chrome_text_input() {
            if was_composing && had_live_preedit {
                actions.push(ImeAction::ChromePreeditClear { target: self.focus });
            }
            actions.push(ImeAction::ChromeCommit {
                target: self.focus,
                text: committed,
            });
        } else if self.focus == ImeFocusKind::WebContent {
            if was_composing {
                if had_live_preedit {
                    actions.push(ImeAction::ServoComposition {
                        state: ServoCompState::Update,
                        data: String::new(),
                    });
                }
                actions.push(ImeAction::ServoComposition {
                    state: ServoCompState::End,
                    data: committed.clone(),
                });
            }
            actions.push(ImeAction::ServoCommit(committed));
        }

        actions
    }

    fn handle_disabled(&mut self) -> Vec<ImeAction> {
        let was_composing = self.composing;
        let had_live_preedit = !self.preedit.is_empty();
        self.enabled = false;
        self.composing = false;
        self.preedit.clear();
        self.cursor = None;
        self.last_commit_guard = None;

        if was_composing {
            self.emit_cancel_for_target(had_live_preedit)
        } else {
            Vec::new()
        }
    }

    /// Cancels an active composition safely when the user presses Escape.
    ///
    /// Does **not** emit [`ImeAction::ServoDismiss`] so the focused web `<input>` remains
    /// focused for subsequent typing.
    pub fn on_escape_key(&mut self) -> Vec<ImeAction> {
        if !self.composing {
            return Vec::new();
        }
        let had_live_preedit = !self.preedit.is_empty();
        self.composing = false;
        self.preedit.clear();
        self.cursor = None;
        self.last_commit_guard = None;
        self.emit_cancel_for_target(had_live_preedit)
    }

    /// Cancels any live composition when navigation/selection edits escape mid-preedit.
    pub fn cancel_composition_for_navigation(&mut self) -> Vec<ImeAction> {
        self.on_escape_key()
    }

    /// Switches IME focus to `new_focus`, safely cancelling any in-flight composition
    /// on the previous target before updating state.
    pub fn on_focus_change(&mut self, new_focus: ImeFocusKind) -> Vec<ImeAction> {
        let old_focus = self.focus;
        if old_focus == new_focus {
            return Vec::new();
        }

        let mut actions = Vec::new();
        if self.composing {
            let had_live_preedit = !self.preedit.is_empty();
            actions.extend(self.emit_cancel_for_target(had_live_preedit));
        }

        if old_focus == ImeFocusKind::WebContent && new_focus != ImeFocusKind::WebContent {
            self.web_ime_rect = None;
            actions.push(ImeAction::ServoDismiss);
        }

        self.focus = new_focus;
        self.reset_composition_flags();
        if !new_focus.allows_ime() {
            self.enabled = false;
        }
        actions
    }

    /// Cancels any active composition across a tab switch and moves focus to `new_focus`.
    pub fn on_tab_switch(&mut self, new_focus: ImeFocusKind) -> Vec<ImeAction> {
        let old_focus = self.focus;
        let mut actions = Vec::new();
        if self.composing {
            let had_live_preedit = !self.preedit.is_empty();
            actions.extend(self.emit_cancel_for_target(had_live_preedit));
        }
        if old_focus == ImeFocusKind::WebContent {
            self.web_ime_rect = None;
            actions.push(ImeAction::ServoDismiss);
        }
        self.focus = new_focus;
        self.enabled = false;
        self.reset_composition_flags();
        actions
    }

    /// Classifies a key-down event for `VK_PACKET`, dead-key, emoji, and `VK_PROCESSKEY`
    /// fallback handling.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve_key_text_fallback(
        &self,
        is_logical_char: bool,
        logical_unidentified_vkey: Option<u16>,
        text: Option<&str>,
        is_pressed: bool,
        ctrl: bool,
        alt: bool,
        logo: bool,
    ) -> KeyTextDecision {
        if !is_pressed {
            return KeyTextDecision::ForwardKey;
        }

        if logical_unidentified_vkey == Some(VK_PROCESSKEY) {
            return KeyTextDecision::Suppress;
        }

        let is_vk_packet = logical_unidentified_vkey == Some(VK_PACKET);
        let normalized = text.map(normalize_input_text).filter(|s| !s.is_empty());

        if is_vk_packet {
            return match normalized {
                Some(s) => KeyTextDecision::ForwardText(s),
                None => KeyTextDecision::ForwardKey,
            };
        }

        if ctrl || alt || logo {
            return KeyTextDecision::ForwardKey;
        }

        if self.composing {
            return if normalized.is_some() || is_logical_char {
                KeyTextDecision::Suppress
            } else {
                KeyTextDecision::ForwardKey
            };
        }

        if !is_logical_char {
            if let Some(s) = normalized {
                return KeyTextDecision::ForwardText(s);
            }
        }

        KeyTextDecision::ForwardKey
    }

    fn emit_cancel_for_target(&self, had_live_preedit: bool) -> Vec<ImeAction> {
        let mut actions = Vec::new();
        if self.focus.is_chrome_text_input() {
            actions.push(ImeAction::ChromePreeditClear { target: self.focus });
        } else if self.focus == ImeFocusKind::WebContent {
            if had_live_preedit {
                actions.push(ImeAction::ServoComposition {
                    state: ServoCompState::Update,
                    data: String::new(),
                });
            }
            actions.push(ImeAction::ServoComposition {
                state: ServoCompState::End,
                data: String::new(),
            });
        }
        actions
    }

    fn reset_composition_flags(&mut self) {
        self.composing = false;
        self.preedit.clear();
        self.cursor = None;
        self.last_commit_guard = None;
    }
}

/// Computes the combined display string, underline span, and caret offset for rendering
/// an active IME preedit inside a Chrome text field without mutating canonical text.
pub fn apply_preedit_display(
    base_text: &str,
    selection_range: (usize, usize),
    preedit: &str,
    cursor: Option<(usize, usize)>,
) -> PreeditDisplay {
    let (sel_start, sel_end) = clamp_char_range(base_text, selection_range.0, selection_range.1);
    let mut text =
        String::with_capacity(base_text.len().saturating_sub(sel_end - sel_start) + preedit.len());
    text.push_str(&base_text[..sel_start]);
    text.push_str(preedit);
    text.push_str(&base_text[sel_end..]);

    let underline_range = (!preedit.is_empty()).then_some((sel_start, sel_start + preedit.len()));
    let caret_rel = match cursor {
        Some((a, b)) => clamp_char_range(preedit, a, b).1,
        None => preedit.len(),
    };
    let caret_utf8 = sel_start + caret_rel;

    PreeditDisplay {
        text,
        underline_range,
        caret_utf8,
    }
}

/// Sanitizes single-line IME/Unicode input text by removing NUL, control characters
/// (`char::is_control`), and Unicode bidirectional override/isolate controls.
///
/// Does **not** perform NFC normalization (no external dependency); precomposed NFC
/// Vietnamese emitted by Windows IMEs, UniKey, and EVKey is preserved verbatim.
pub fn normalize_input_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_control() || is_bidi_control(ch) {
            continue;
        }
        out.push(ch);
    }
    out
}

const fn is_bidi_control(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}'
    )
}

fn clamp_char_range(s: &str, a: usize, b: usize) -> (usize, usize) {
    let lo = floor_char_boundary(s, a.min(b).min(s.len()));
    let hi = floor_char_boundary(s, a.max(b).min(s.len()));
    (lo, hi)
}

fn floor_char_boundary(s: &str, idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    let mut i = idx;
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_char_boundary_handles_multibyte_vietnamese() {
        let s = "Việt";
        // 'V'(0..1), 'i'(1..2), 'ệ'(2..5), 't'(5..6)
        assert_eq!(floor_char_boundary(s, 3), 2);
        assert_eq!(floor_char_boundary(s, 4), 2);
        assert_eq!(floor_char_boundary(s, 5), 5);
        assert_eq!(floor_char_boundary(s, 99), 6);
    }

    #[test]
    fn web_ime_rect_roundtrip_and_clear_on_blur() {
        let mut st = ImeCompositionState::new();
        st.on_focus_change(ImeFocusKind::WebContent);
        st.set_web_ime_rect(Some((12, 34, 80, 24)));
        assert_eq!(st.web_ime_rect(), Some((12, 34, 80, 24)));
        let actions = st.on_focus_change(ImeFocusKind::AddressBar);
        assert_eq!(actions, vec![ImeAction::ServoDismiss]);
        assert_eq!(st.web_ime_rect(), None);
    }

    #[test]
    fn one_shot_commit_guard_only_drops_single_composition_echo() {
        let mut st = ImeCompositionState::new();
        st.on_focus_change(ImeFocusKind::WebContent);
        st.handle_ime_event(ImeInputEvent::Enabled);
        st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("a"),
            cursor: Some((1, 1)),
        });
        let committed = st.handle_ime_event(ImeInputEvent::Commit(String::from("à")));
        assert_eq!(
            committed,
            vec![
                ImeAction::ServoComposition {
                    state: ServoCompState::Update,
                    data: String::new(),
                },
                ImeAction::ServoComposition {
                    state: ServoCompState::End,
                    data: String::from("à"),
                },
                ImeAction::ServoCommit(String::from("à")),
            ]
        );
        // Immediate duplicate echo suppressed once:
        assert!(st
            .handle_ime_event(ImeInputEvent::Commit(String::from("à")))
            .is_empty());
        // Legitimate repeated direct commit succeeds:
        assert_eq!(
            st.handle_ime_event(ImeInputEvent::Commit(String::from("à"))),
            vec![ImeAction::ServoCommit(String::from("à"))]
        );
    }

    #[test]
    fn settings_input_telex_and_vni_preedit_commit_cancel_and_backspace() {
        let mut st = ImeCompositionState::new();
        assert!(ImeFocusKind::SettingsInput.is_chrome_text_input());
        assert!(ImeFocusKind::SettingsInput.allows_ime());
        assert!(st.on_focus_change(ImeFocusKind::SettingsInput).is_empty());

        // Telex sequence: "tiee" -> "tiê" -> "tiế" -> commit "tiếng"
        st.handle_ime_event(ImeInputEvent::Enabled);
        let p1 = st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("tiê"),
            cursor: Some((4, 4)),
        });
        assert_eq!(
            p1,
            vec![ImeAction::ChromePreeditUpdate {
                target: ImeFocusKind::SettingsInput,
                text: String::from("tiê"),
                cursor: Some((4, 4)),
            }]
        );
        // Backspace shrinks preedit before final commit
        let p2 = st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("ti"),
            cursor: Some((2, 2)),
        });
        assert_eq!(
            p2,
            vec![ImeAction::ChromePreeditUpdate {
                target: ImeFocusKind::SettingsInput,
                text: String::from("ti"),
                cursor: Some((2, 2)),
            }]
        );
        let c1 = st.handle_ime_event(ImeInputEvent::Commit(String::from("tiếng")));
        assert_eq!(
            c1,
            vec![
                ImeAction::ChromePreeditClear {
                    target: ImeFocusKind::SettingsInput,
                },
                ImeAction::ChromeCommit {
                    target: ImeFocusKind::SettingsInput,
                    text: String::from("tiếng"),
                },
            ]
        );
        assert!(!st.is_composing());

        // VNI sequence cancelled via Escape
        st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("Việt"),
            cursor: Some((6, 6)),
        });
        let cancel = st.on_escape_key();
        assert_eq!(
            cancel,
            vec![ImeAction::ChromePreeditClear {
                target: ImeFocusKind::SettingsInput,
            }]
        );
        assert!(!st.is_composing());
    }
}
