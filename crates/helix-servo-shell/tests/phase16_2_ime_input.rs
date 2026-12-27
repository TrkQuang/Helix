//! Phase 16.2 integration tests for Windows IME, Vietnamese Telex/VNI, `VK_PACKET`,
//! orphan `WM_CHAR`/surrogate pairs, emoji, and focus/tab composition safety.

use helix_servo_shell::ime::{
    apply_preedit_display, normalize_input_text, ImeAction, ImeCompositionState, ImeFocusKind,
    ImeInputEvent, KeyTextDecision, ServoCompState, VK_PACKET, VK_PROCESSKEY,
};

const REQUIRED_VIETNAMESE_PHRASES: [&str; 8] = [
    "xin chào",
    "tiếng Việt",
    "trường học",
    "công nghệ thông tin",
    "Nguyễn Văn A",
    "đường phố",
    "người dùng",
    "nước Việt Nam",
];

/// Simulates a minimal Servo `0.9.0` `<input>` text control matching
/// `servo-script-0.9.0/dom/html/form_controls/text_input.rs` lines 560-615:
/// - `Start`: no text mutation
/// - `Update(s)`: replaces selection with `s` and selects `[start, start + s.len())`
/// - `End(_)`: collapses selection to end without inserting `data`
/// - `Commit(s)`: inserts `s` at current selection
struct MockServoInput {
    value: String,
    sel: (usize, usize),
    composition_events: Vec<(ServoCompState, String)>,
    dismissed: usize,
}

impl MockServoInput {
    fn new(initial: &str, caret: usize) -> Self {
        Self {
            value: initial.to_owned(),
            sel: (caret, caret),
            composition_events: Vec::new(),
            dismissed: 0,
        }
    }

    fn apply(&mut self, actions: Vec<ImeAction>) {
        for act in actions {
            match act {
                ImeAction::ServoComposition { state, data } => {
                    self.composition_events.push((state, data.clone()));
                    match state {
                        ServoCompState::Start => {}
                        ServoCompState::Update => {
                            let (a, b) = (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1));
                            self.value.replace_range(a..b, &data);
                            self.sel = (a, a + data.len());
                        }
                        ServoCompState::End => {
                            // Servo `EndComposition` only clears selection (moves caret to end).
                            let end = self.sel.0.max(self.sel.1);
                            self.sel = (end, end);
                        }
                    }
                }
                ImeAction::ServoCommit(text) => {
                    let (a, b) = (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1));
                    self.value.replace_range(a..b, &text);
                    let end = a + text.len();
                    self.sel = (end, end);
                }
                ImeAction::ServoDismiss => {
                    self.dismissed += 1;
                }
                ImeAction::ChromePreeditUpdate { .. }
                | ImeAction::ChromePreeditClear { .. }
                | ImeAction::ChromeCommit { .. }
                | ImeAction::None => {}
            }
        }
    }
}

/// Simulates a minimal Helix Chrome text field (AddressBar, FindBar, DevToolsConsole).
struct MockChromeInput {
    canonical: String,
    sel: (usize, usize),
    preedit: Option<String>,
    preedit_cursor: Option<(usize, usize)>,
}

impl MockChromeInput {
    fn new(initial: &str, caret: usize) -> Self {
        Self {
            canonical: initial.to_owned(),
            sel: (caret, caret),
            preedit: None,
            preedit_cursor: None,
        }
    }

    fn apply(&mut self, expected: ImeFocusKind, actions: Vec<ImeAction>) {
        for act in actions {
            match act {
                ImeAction::ChromePreeditUpdate {
                    target,
                    text,
                    cursor,
                } => {
                    assert_eq!(target, expected);
                    self.preedit = Some(text);
                    self.preedit_cursor = cursor;
                }
                ImeAction::ChromePreeditClear { target } => {
                    assert_eq!(target, expected);
                    self.preedit = None;
                    self.preedit_cursor = None;
                }
                ImeAction::ChromeCommit { target, text } => {
                    assert_eq!(target, expected);
                    let (a, b) = (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1));
                    self.canonical.replace_range(a..b, &text);
                    let end = a + text.len();
                    self.sel = (end, end);
                }
                ImeAction::ServoComposition { .. }
                | ImeAction::ServoCommit(_)
                | ImeAction::ServoDismiss
                | ImeAction::None => panic!("unexpected non-chrome action: {act:?}"),
            }
        }
    }

    fn rendered(&self) -> (String, Option<(usize, usize)>, usize) {
        let pre = self.preedit.as_deref().unwrap_or("");
        let disp = apply_preedit_display(&self.canonical, self.sel, pre, self.preedit_cursor);
        (disp.text, disp.underline_range, disp.caret_utf8)
    }
}

fn drive_ime_word(
    st: &mut ImeCompositionState,
    steps: &[&str],
    commit: &str,
    clear_preedit_first: bool,
) -> Vec<ImeAction> {
    let mut out = st.handle_ime_event(ImeInputEvent::Enabled);
    for step in steps {
        let len = step.len();
        out.extend(st.handle_ime_event(ImeInputEvent::Preedit {
            text: (*step).to_owned(),
            cursor: Some((len, len)),
        }));
    }
    if clear_preedit_first {
        out.extend(st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::new(),
            cursor: None,
        }));
    }
    out.extend(st.handle_ime_event(ImeInputEvent::Commit(commit.to_owned())));
    out.extend(st.handle_ime_event(ImeInputEvent::Disabled));
    out
}

#[test]
fn all_eight_vietnamese_phrases_telex_and_vni_web_no_duplicates() {
    type TelexCase<'a> = (&'a str, &'a [&'a [&'a str]], &'a [&'a str]);
    let telex_sequences: [TelexCase<'_>; 8] = [
        (
            "xin chào",
            &[&["x", "xi", "xin"], &["c", "ch", "cha", "chà", "chào"]],
            &["xin", " chào"],
        ),
        (
            "tiếng Việt",
            &[
                &["t", "ti", "tie", "tiê", "tiế", "tiến", "tiếng"],
                &["V", "Vi", "Vie", "Viê", "Việ", "Việt"],
            ],
            &["tiếng", " Việt"],
        ),
        (
            "trường học",
            &[
                &["t", "tr", "tru", "trư", "trươ", "trườ", "trườn", "trường"],
                &["h", "ho", "họ", "học"],
            ],
            &["trường", " học"],
        ),
        (
            "công nghệ thông tin",
            &[
                &["c", "co", "cô", "côn", "công"],
                &["n", "ng", "ngh", "nghe", "nghê", "nghệ"],
                &["t", "th", "tho", "thô", "thôn", "thông"],
                &["t", "ti", "tin"],
            ],
            &["công", " nghệ", " thông", " tin"],
        ),
        (
            "Nguyễn Văn A",
            &[
                &[
                    "N", "Ng", "Ngu", "Nguy", "Nguye", "Nguyê", "Nguyễ", "Nguyễn",
                ],
                &["V", "Va", "Vă", "Văn"],
                &["A"],
            ],
            &["Nguyễn", " Văn", " A"],
        ),
        (
            "đường phố",
            &[
                &["d", "đ", "đu", "đư", "đươ", "đườ", "đườn", "đường"],
                &["p", "ph", "pho", "phô", "phố"],
            ],
            &["đường", " phố"],
        ),
        (
            "người dùng",
            &[
                &["n", "ng", "ngu", "ngư", "ngươ", "ngườ", "người"],
                &["d", "du", "dù", "dùn", "dùng"],
            ],
            &["người", " dùng"],
        ),
        (
            "nước Việt Nam",
            &[
                &["n", "nu", "nư", "nươ", "nướ", "nước"],
                &["V", "Vi", "Vie", "Viê", "Việ", "Việt"],
                &["N", "Na", "Nam"],
            ],
            &["nước", " Việt", " Nam"],
        ),
    ];

    for (expected, word_steps, commits) in telex_sequences {
        assert!(REQUIRED_VIETNAMESE_PHRASES.contains(&expected));
        // Variant 1: winit emits Preedit("", None) right before Commit
        let mut st = ImeCompositionState::new();
        st.on_focus_change(ImeFocusKind::WebContent);
        let mut input = MockServoInput::new("", 0);
        for (steps, commit) in word_steps.iter().zip(commits.iter()) {
            let acts = drive_ime_word(&mut st, steps, commit, true);
            input.apply(acts);
        }
        assert_eq!(input.value, expected, "with preedit clear for {expected}");
        assert_eq!(input.dismissed, 0, "IME end must not blur web input");

        // Variant 2: IME sends Commit directly while preedit is still non-empty
        let mut st2 = ImeCompositionState::new();
        st2.on_focus_change(ImeFocusKind::WebContent);
        let mut input2 = MockServoInput::new("", 0);
        for (steps, commit) in word_steps.iter().zip(commits.iter()) {
            let acts = drive_ime_word(&mut st2, steps, commit, false);
            input2.apply(acts);
        }
        assert_eq!(input2.value, expected, "direct commit for {expected}");
        assert_eq!(input2.dismissed, 0);
    }
}

#[test]
fn vni_phrases_in_chrome_inputs_address_find_and_devtools() {
    for target in [
        ImeFocusKind::AddressBar,
        ImeFocusKind::FindBar,
        ImeFocusKind::DevToolsConsole,
    ] {
        let mut st = ImeCompositionState::new();
        st.on_focus_change(target);
        let mut field = MockChromeInput::new("", 0);

        for phrase in REQUIRED_VIETNAMESE_PHRASES {
            field.canonical.clear();
            field.sel = (0, 0);
            let acts = drive_ime_word(&mut st, &["t", "ti", "tie6", "tiế", "tiếng"], phrase, true);
            field.apply(target, acts);
            assert_eq!(field.canonical, phrase, "target={target:?}");
            assert_eq!(field.preedit, None, "preedit must clear after commit");
        }
    }
}

#[test]
fn vk_packet_vietnamese_and_processkey_fallback() {
    let mut st = ImeCompositionState::new();
    st.on_focus_change(ImeFocusKind::WebContent);

    // UniKey / EVKey synthetic VK_PACKET delivery of Vietnamese character
    assert_eq!(
        st.resolve_key_text_fallback(false, Some(VK_PACKET), Some("ệ"), true, false, false, false),
        KeyTextDecision::ForwardText(String::from("ệ"))
    );
    // VK_PACKET still delivers text even if a stray modifier bit is reported
    assert_eq!(
        st.resolve_key_text_fallback(false, Some(VK_PACKET), Some("đ"), true, true, false, false),
        KeyTextDecision::ForwardText(String::from("đ"))
    );
    // Control char in VK_PACKET is never forwarded as text
    assert_eq!(
        st.resolve_key_text_fallback(
            false,
            Some(VK_PACKET),
            Some("\x08"),
            true,
            false,
            false,
            false
        ),
        KeyTextDecision::ForwardKey
    );
    // Key release always forwards cleanly
    assert_eq!(
        st.resolve_key_text_fallback(
            false,
            Some(VK_PACKET),
            Some("ệ"),
            false,
            false,
            false,
            false
        ),
        KeyTextDecision::ForwardKey
    );
    // VK_PROCESSKEY is suppressed so IME owns the keystroke
    assert_eq!(
        st.resolve_key_text_fallback(false, Some(VK_PROCESSKEY), None, true, false, false, false),
        KeyTextDecision::Suppress
    );
    // Active preedit suppresses stray non-VK_PACKET char keys
    st.handle_ime_event(ImeInputEvent::Enabled);
    st.handle_ime_event(ImeInputEvent::Preedit {
        text: String::from("tiê"),
        cursor: Some((4, 4)),
    });
    assert_eq!(
        st.resolve_key_text_fallback(true, None, Some("s"), true, false, false, false),
        KeyTextDecision::Suppress
    );
    // Shortcuts pass through even during composition
    assert_eq!(
        st.resolve_key_text_fallback(true, None, Some("l"), true, true, false, false),
        KeyTextDecision::ForwardKey
    );
    // Dead-key result when idle
    st.handle_ime_event(ImeInputEvent::Disabled);
    assert_eq!(
        st.resolve_key_text_fallback(false, None, Some("á"), true, false, false, false),
        KeyTextDecision::ForwardText(String::from("á"))
    );
}

#[test]
fn orphan_wm_char_emoji_and_vietnamese_direct_commits() {
    let mut st = ImeCompositionState::new();
    st.on_focus_change(ImeFocusKind::WebContent);
    let mut input = MockServoInput::new("", 0);

    for chunk in ["😀", "🇻🇳", "xin chào ", "Việt", "a", "a"] {
        let acts = st.handle_ime_event(ImeInputEvent::Commit(chunk.to_owned()));
        assert_eq!(acts, vec![ImeAction::ServoCommit(chunk.to_owned())]);
        input.apply(acts);
    }
    assert_eq!(input.value, "😀🇻🇳xin chào Việtaa");

    // Control characters and BIDI overrides are stripped safely
    assert_eq!(
        normalize_input_text("xin\0\r\n\x08\u{202E} chào\u{2066}!"),
        "xin chào!"
    );
}

#[test]
fn escape_cancel_restores_original_text_without_blur() {
    let mut st = ImeCompositionState::new();
    st.on_focus_change(ImeFocusKind::WebContent);
    let mut input = MockServoInput::new("hello ", 6);

    input.apply(st.handle_ime_event(ImeInputEvent::Enabled));
    input.apply(st.handle_ime_event(ImeInputEvent::Preedit {
        text: String::from("trươ"),
        cursor: Some((6, 6)),
    }));
    assert_eq!(input.value, "hello trươ");

    let cancel_acts = st.on_escape_key();
    input.apply(cancel_acts);
    assert_eq!(input.value, "hello ");
    assert_eq!(input.dismissed, 0);
    assert!(!st.is_composing());
}

#[test]
fn backspace_or_arrow_navigation_cancels_preedit_cleanly() {
    let mut st = ImeCompositionState::new();
    st.on_focus_change(ImeFocusKind::WebContent);
    let mut input = MockServoInput::new("ab", 2);

    input.apply(st.handle_ime_event(ImeInputEvent::Preedit {
        text: String::from("đư"),
        cursor: Some((4, 4)),
    }));
    assert_eq!(input.value, "abđư");

    input.apply(st.cancel_composition_for_navigation());
    assert_eq!(input.value, "ab");
    assert!(!st.is_composing());
}

#[test]
fn selection_replacement_and_paste_display_with_preedit() {
    let base = "https://example.com/search";
    // Replace "example.com" (bytes 8..19) with live preedit "tiếng Việt"
    let disp = apply_preedit_display(base, (8, 19), "tiếng Việt", Some((5, 7)));
    assert_eq!(disp.text, "https://tiếng Việt/search");
    assert_eq!(disp.underline_range, Some((8, 8 + "tiếng Việt".len())));
    // Byte 7 inside "tiếng Việt" is inside 'ế' (bytes 2..5)? Let's verify exact boundary!
    // "t"(0..1), "i"(1..2), "ế"(2..5), "n"(5..6), "g"(6..7), " "(7..8) -> 7 is valid boundary.
    assert_eq!(disp.caret_utf8, 8 + 7);

    // Reversed / out-of-bounds selection indices never panic
    let safe = apply_preedit_display("Việt", (99, 3), "đ", Some((1, 5)));
    assert_eq!(safe.text, "Viđ");
    assert_eq!(safe.underline_range, Some((2, 4)));
    assert_eq!(safe.caret_utf8, 4);

    // Paste clears commit guard so identical pasted text is never dropped
    let mut st = ImeCompositionState::new();
    st.on_focus_change(ImeFocusKind::AddressBar);
    st.handle_ime_event(ImeInputEvent::Preedit {
        text: String::from("x"),
        cursor: Some((1, 1)),
    });
    st.handle_ime_event(ImeInputEvent::Commit(String::from("xin chào")));
    st.clear_commit_guard();
    assert_eq!(
        st.handle_ime_event(ImeInputEvent::Commit(String::from("xin chào"))),
        vec![ImeAction::ChromeCommit {
            target: ImeFocusKind::AddressBar,
            text: String::from("xin chào"),
        }]
    );
}

#[test]
fn focus_and_tab_switches_cancel_composition_safely() {
    let mut st = ImeCompositionState::new();
    st.on_focus_change(ImeFocusKind::AddressBar);
    let mut addr = MockChromeInput::new("a", 1);

    addr.apply(
        ImeFocusKind::AddressBar,
        st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("trườ"),
            cursor: Some((6, 6)),
        }),
    );
    let (rendered, underline, _) = addr.rendered();
    assert_eq!(rendered, "atrườ");
    assert_eq!(underline, Some((1, 1 + "trườ".len())));

    // Switch AddressBar -> WebContent cancels AddressBar preedit without ServoDismiss
    let acts = st.on_focus_change(ImeFocusKind::WebContent);
    assert_eq!(
        acts,
        vec![ImeAction::ChromePreeditClear {
            target: ImeFocusKind::AddressBar,
        }]
    );

    // Compose in WebContent, then switch to FindBar -> clears WebContent & dismisses Servo IME
    let mut web = MockServoInput::new("", 0);
    web.apply(st.handle_ime_event(ImeInputEvent::Preedit {
        text: String::from("ngư"),
        cursor: Some((4, 4)),
    }));
    let switch_to_find = st.on_focus_change(ImeFocusKind::FindBar);
    web.apply(switch_to_find);
    assert_eq!(web.value, "");
    assert_eq!(web.dismissed, 1);

    // Compose in FindBar, then tab switch to WebContent
    let mut find = MockChromeInput::new("", 0);
    find.apply(
        ImeFocusKind::FindBar,
        st.handle_ime_event(ImeInputEvent::Preedit {
            text: String::from("phố"),
            cursor: Some((4, 4)),
        }),
    );
    let tab_acts = st.on_tab_switch(ImeFocusKind::WebContent);
    assert_eq!(
        tab_acts,
        vec![ImeAction::ChromePreeditClear {
            target: ImeFocusKind::FindBar,
        }]
    );
    assert!(!st.is_enabled());
    assert!(!st.is_composing());

    // Compose in WebContent, then tab switch to None
    web.apply(st.handle_ime_event(ImeInputEvent::Preedit {
        text: String::from("Việ"),
        cursor: Some((4, 4)),
    }));
    let tab_none = st.on_tab_switch(ImeFocusKind::None);
    web.apply(tab_none);
    assert_eq!(web.value, "");
    assert_eq!(web.dismissed, 2);
    assert!(!st.should_allow_os_ime());
}
