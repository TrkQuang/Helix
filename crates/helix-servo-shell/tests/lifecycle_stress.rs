//! Milestone 13.1.8 — Stability & lifecycle stress tests for `helix-servo-shell`.

use helix_servo_shell::{
    route_key_down, route_pointer, BrowserShortcut, FocusTarget, HelixNavigationGate, KeyCode,
    KeyRoute, Modifiers, NavigationDecision, PointerRoute, ServoTabEvent, TabRegistry,
};

#[test]
fn stress_rapid_create_destroy_and_stale_events() {
    let mut reg = TabRegistry::new();
    let mut closed_ids = Vec::new();
    for cycle in 0..30_u32 {
        let id = reg.create_tab(&format!("https://example.com/c{cycle}"), cycle % 2 == 0);
        assert!(reg.apply_event(&ServoTabEvent::TitleChanged {
            tab_id: id,
            title: Some(format!("Tab {cycle}")),
        }));
        if cycle % 2 == 1 {
            let (ok, _) = reg.close_tab(id);
            assert!(ok);
            closed_ids.push(id);
        }
    }
    // Every closed tab must reject stale callbacks.
    for dead in &closed_ids {
        assert!(reg.is_destroyed(*dead));
        assert!(!reg.apply_event(&ServoTabEvent::UrlChanged {
            tab_id: *dead,
            url: String::from("https://stale.invalid/"),
        }));
    }
    // Close all remaining tabs cleanly.
    while let Some(id) = reg.active_tab_id() {
        let (ok, _) = reg.close_tab(id);
        assert!(ok);
    }
    assert!(reg.is_empty());
    assert_eq!(reg.total_created(), 30);
    assert_eq!(reg.total_closed(), 30);
}

#[test]
fn stress_rapid_10_tab_switching_and_security_gate() {
    let mut reg = TabRegistry::new();
    let gate = HelixNavigationGate::default();
    for i in 0..10 {
        reg.create_tab(&format!("https://example.com/{i}"), i == 0);
    }
    for step in 0..100 {
        assert!(reg.cycle_tab(step % 3 != 0).is_some());
    }
    assert_eq!(reg.len(), 10);
    for bad in [
        "javascript:alert(1)",
        "vbscript:msgbox(1)",
        "data:text/html,<h1>x</h1>",
        "file:///C:/Windows/win.ini",
        "not a url",
        "",
    ] {
        assert!(matches!(gate.evaluate(bad), NavigationDecision::Deny(_)));
    }
    // Verify shortcut isolation under rapid cycling.
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    assert_eq!(
        route_key_down(
            &KeyCode::Tab,
            ctrl,
            FocusTarget::WebContent,
            false,
            false,
            false
        ),
        KeyRoute::Shortcut(BrowserShortcut::NextTab)
    );
    assert_eq!(
        route_pointer(
            50.0,
            10.0,
            1280,
            82,
            0,
            helix_servo_shell::chrome::ActiveOverlay::None,
            false
        ),
        PointerRoute::Chrome
    );
}

#[cfg(feature = "servo-engine")]
mod live_servo {
    use helix_servo_shell::{NavigationDecision, ServoShell, ServoShellConfig, TabLoadStatus};

    #[test]
    fn live_servo_stress_tabs_resize_invalid_urls_and_shutdown() {
        let cfg = ServoShellConfig::default();
        let mut shell =
            ServoShell::new(&cfg, 1280, 678, None).expect("ServoShell::new must succeed");

        // 1. Rapid 10-tab open, cycle, and partial close on ONE shared RenderingContext.
        let mut ids = Vec::new();
        for i in 0..10 {
            let id = shell
                .open_tab(&format!("about:blank#t{i}"), i == 9)
                .expect("open_tab");
            ids.push(id);
        }
        assert_eq!(shell.snapshot_metrics().rendering_context_count, 1);
        assert_eq!(shell.snapshot_metrics().webview_count, 10);

        for i in 0..20 {
            shell.cycle_tab(i % 2 == 0, false);
        }

        // 2. Viewport resize including clamped 0x0 minimized edge case.
        for (w, h) in [(640, 480), (1920, 1080), (0, 0), (1280, 678)] {
            shell.resize_content(w, h);
        }

        // 3. Invalid & forbidden URLs denied cleanly without crashing engine.
        let active = ids[0];
        for bad in [
            "javascript:alert(1)",
            "file:///C:/Windows/win.ini",
            "not a url",
        ] {
            let dec = shell.navigate(active, bad).expect("navigate");
            assert!(matches!(dec, NavigationDecision::Deny(_)));
        }

        // 4. Failed unreachable HTTPS domain does not panic or poison other tabs.
        let _ = shell.navigate(ids[1], "https://nonexistent.invalid/");
        for _ in 0..15 {
            let _ = shell.poll();
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        // 5. Close background, active, and finally all tabs cleanly.
        shell.close_tab(ids[3]);
        shell.close_tab(ids[9]);
        for id in ids {
            shell.close_tab(id);
        }
        assert!(shell.tabs.is_empty());
        assert_eq!(shell.snapshot_metrics().webview_count, 0);

        // 6. Confirm clean lifecycle metrics before deterministic shutdown.
        let snap = shell.snapshot_metrics();
        assert_eq!(snap.tabs_created, 10);
        assert_eq!(snap.tabs_closed, 10);
        assert_eq!(snap.rendering_context_count, 1);

        // 7. Open one fresh tab and verify repeated navigation + shutdown.
        let fresh = shell.open_tab("about:blank", true).expect("fresh tab");
        let _ = shell.poll();
        assert!(!matches!(
            shell.tabs.get(fresh).unwrap().nav.load_status,
            TabLoadStatus::Failed(_)
        ));
        shell.shutdown();
        assert_eq!(shell.snapshot_metrics().webview_count, 0);
        assert_eq!(shell.snapshot_metrics().rendering_context_count, 0);
    }
}
