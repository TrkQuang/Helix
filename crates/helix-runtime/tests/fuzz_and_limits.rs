//! Fuzz, security-isolation, and resource-limit tests for `helix-runtime`.

use helix_network::SchemePolicy;
use helix_runtime::{
    BrowserRuntime, InputEvent, KeyCode, Modifiers, MouseButton, RuntimeLimits, ScrollDelta,
};

#[test]
fn hostile_urls_and_blocked_schemes_render_safe_error_pages() {
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .unwrap();

    for bad in [
        "javascript:alert(1)",
        "data:text/html,<script>alert(1)</script>",
        "file:///C:/Windows/System32/drivers/etc/hosts",
        "   ",
        "http://[::1:broken",
    ] {
        let out = rt.navigate_blocking(bad).unwrap();
        assert!(out.is_error_page, "expected error page for '{bad}'");
    }
}

#[test]
fn rapid_input_resize_and_scroll_fuzz_never_panics() {
    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        640,
        480,
        1.25,
    )
    .unwrap();
    let _ = rt.prepare_composite_frame();

    for i in 0..100_u32 {
        let x = f64::from((i * 37) % 700);
        let y = f64::from((i * 29) % 520);
        rt.handle_input(&InputEvent::PointerMove { x, y });
        if i % 5 == 0 {
            rt.handle_input(&InputEvent::PointerDown {
                button: MouseButton::Left,
                x,
                y,
            });
            rt.handle_input(&InputEvent::PointerUp {
                button: MouseButton::Left,
                x,
                y,
            });
        }
        rt.handle_input(&InputEvent::Wheel(ScrollDelta {
            dx: (i as f32 - 50.0) * 5.0,
            dy: (50.0 - i as f32) * 8.0,
        }));
        rt.handle_input(&InputEvent::KeyDown {
            key: KeyCode::ArrowDown,
            text: None,
            modifiers: Modifiers::default(),
        });
        if i % 10 == 0 {
            // Include 0x0 minimize resize safely.
            rt.resize(0, 0);
            rt.resize(320 + (i * 7) % 800, 240 + (i * 11) % 600);
            rt.set_scale_factor(if i % 20 == 0 { 2.0 } else { 1.0 });
        }
        let _ = rt.prepare_composite_frame();
    }
}

#[test]
fn runtime_limits_enforce_ceilings() {
    let lim = RuntimeLimits {
        max_navigation_history: 2,
        max_stylesheets_per_document: 1,
        max_pending_ui_events: 3,
        ..RuntimeLimits::default()
    };
    assert!(lim.check_history_len(2).is_ok());
    assert!(lim.check_history_len(3).is_err());
    assert!(lim.check_stylesheets(1).is_ok());
    assert!(lim.check_stylesheets(2).is_err());
    assert!(lim.check_pending_ui_events(3).is_ok());
    assert!(lim.check_pending_ui_events(4).is_err());
}
