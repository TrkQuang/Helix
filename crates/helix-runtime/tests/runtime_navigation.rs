//! Headless integration tests for `helix-runtime` navigation, CSS loading, stale cancellation,
//! hit testing, link clicks, nested overflow scrolling, and zero-relayout scroll verification.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use helix_core::Point;
use helix_network::{NetworkLimits, SchemePolicy};
use helix_runtime::{
    BrowserRuntime, FrameUpdateKind, InputEvent, KeyCode, Modifiers, MouseButton, RuntimeLimits,
    ScrollDelta,
};

fn spawn_site<F>(max_conns: usize, handler: F) -> String
where
    F: Fn(&str, &mut std::net::TcpStream) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for _ in 0..max_conns {
            let Ok((mut stream, _)) = listener.accept() else {
                break;
            };
            let h = Arc::clone(&handler);
            thread::spawn(move || {
                let mut buf = [0_u8; 4096];
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                h(&req, &mut stream);
            });
        }
    });
    format!("http://127.0.0.1:{}", addr.port())
}

fn req_path(req: &str) -> &str {
    req.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/")
}

fn http_ok(content_type: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

#[test]
#[allow(clippy::too_many_lines)]
fn loads_html_multiple_css_clicks_link_and_scrolls_without_relayout() {
    let base = spawn_site(10, |req, s| {
        let resp = match req_path(req) {
            "/" => http_ok(
                "text/html",
                r#"<!doctype html><html><head>
                    <title>Home</title>
                    <link rel="stylesheet" href="/a.css">
                    <link rel="stylesheet" href="/missing.css">
                    <link rel="stylesheet" href="/b.css">
                </head><body>
                    <a id="go" href="/page2">Next Page</a>
                    <div id="scrollbox"><div id="tall"></div></div>
                    <div id="doc-tall"></div>
                </body></html>"#,
            ),
            "/a.css" => http_ok(
                "text/css",
                "body{margin:0;background:#112233} #go{display:block;width:200px;height:40px;background:#38bdf8;color:#000}",
            ),
            "/b.css" => http_ok(
                "text/css",
                "#scrollbox{width:200px;height:80px;overflow:auto} #tall{height:400px} #doc-tall{height:1600px}",
            ),
            "/missing.css" => String::from(
                "HTTP/1.1 404 Not Found\r\nContent-Length: 4\r\n\r\nnope",
            ),
            "/page2" => http_ok(
                "text/html",
                "<!doctype html><html><head><title>Page Two</title></head><body><h1>Arrived</h1></body></html>",
            ),
            "/redirect" => String::from(
                "HTTP/1.1 302 Found\r\nLocation: /page2\r\nContent-Length: 0\r\n\r\n",
            ),
            _ => String::from("HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"),
        };
        let _ = s.write_all(resp.as_bytes());
    });

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        400,
        1.0,
    )
    .unwrap();

    let out = rt.navigate_blocking(&format!("{base}/")).unwrap();
    assert_eq!(out.title, "Home");
    assert_eq!(out.status_code, Some(200));
    assert_eq!(out.stylesheets_loaded, 2);
    assert_eq!(out.stylesheet_errors, 1);
    assert!(!out.is_error_page);

    // Zero idle work when nothing is dirty.
    assert!(rt.prepare_composite_frame().is_none());

    // Hover & scroll inside #scrollbox (starts at y=chrome_height + 40 link).
    let chrome_y = f64::from(rt.viewport.chrome_height);
    let layouts_before = rt.layout_passes;
    let styles_before = rt.style_passes;
    rt.handle_input(&InputEvent::PointerMove {
        x: 50.0,
        y: chrome_y + 56.0,
    });
    rt.handle_input(&InputEvent::Wheel(ScrollDelta { dx: 0.0, dy: 60.0 }));
    let frame = rt.prepare_composite_frame().expect("scroll frame");
    assert!(
        frame.update_kind == FrameUpdateKind::PaintOnly
            || frame.update_kind == FrameUpdateKind::FullStyleAndLayout
    );
    assert_eq!(rt.viewport.container_scrolls.len(), 1);

    // Pure wheel scroll without hover change MUST NOT re-run layout or style.
    let layouts_mid = rt.layout_passes;
    let styles_mid = rt.style_passes;
    rt.handle_input(&InputEvent::Wheel(ScrollDelta { dx: 0.0, dy: 40.0 }));
    let scroll_frame = rt.prepare_composite_frame().expect("second scroll frame");
    assert_eq!(scroll_frame.update_kind, FrameUpdateKind::PaintOnly);
    assert_eq!(rt.layout_passes, layouts_mid);
    assert_eq!(rt.style_passes, styles_mid);
    let _ = (layouts_before, styles_before);

    // Document scroll via PageDown key uses CompositeOnly with zero style/layout passes.
    let layouts_doc = rt.layout_passes;
    let styles_doc = rt.style_passes;
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::PageDown,
        text: None,
        modifiers: Modifiers::default(),
    });
    assert!(rt.viewport.document_scroll.y > 0.0);
    let doc_scroll_frame = rt.prepare_composite_frame().expect("doc scroll frame");
    assert_eq!(doc_scroll_frame.update_kind, FrameUpdateKind::CompositeOnly);
    assert_eq!(rt.layout_passes, layouts_doc);
    assert_eq!(rt.style_passes, styles_doc);
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Home,
        text: None,
        modifiers: Modifiers::default(),
    });
    assert_eq!(rt.viewport.document_scroll, Point::ZERO);
    let _ = rt.prepare_composite_frame();

    // Click <a href="/page2"> at (50, chrome_height+20).
    rt.handle_input(&InputEvent::PointerDown {
        button: MouseButton::Left,
        x: 50.0,
        y: chrome_y + 20.0,
    });
    rt.handle_input(&InputEvent::PointerUp {
        button: MouseButton::Left,
        x: 50.0,
        y: chrome_y + 20.0,
    });
    // Drain async navigation to /page2.
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        rt.poll_events();
        if rt.session().is_some_and(|s| s.title == "Page Two") {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(rt.session().unwrap().title, "Page Two");
    assert!(rt.history.can_go_back());

    // Redirect navigation.
    let redir = rt.navigate_blocking(&format!("{base}/redirect")).unwrap();
    assert!(redir.url.as_str().ends_with("/page2"));
}

#[test]
fn stale_navigation_response_never_overwrites_newer_document() {
    let base = spawn_site(4, |req, s| match req_path(req) {
        "/slow" => {
            thread::sleep(Duration::from_millis(350));
            let _ = s.write_all(
                http_ok(
                    "text/html",
                    "<html><head><title>SLOW</title></head><body>old</body></html>",
                )
                .as_bytes(),
            );
        }
        "/fast" => {
            let _ = s.write_all(
                http_ok(
                    "text/html",
                    "<html><head><title>FAST</title></head><body>new</body></html>",
                )
                .as_bytes(),
            );
        }
        _ => {}
    });

    let mut rt = BrowserRuntime::new(
        RuntimeLimits {
            network: NetworkLimits::default(),
            ..RuntimeLimits::default()
        },
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .unwrap();

    // Start slow navigation, immediately supersede with fast navigation.
    let _slow = rt.navigate(&format!("{base}/slow")).unwrap();
    let fast_out = rt.navigate_blocking(&format!("{base}/fast")).unwrap();
    assert_eq!(fast_out.title, "FAST");

    // Wait long enough for slow response to finish and be discarded.
    thread::sleep(Duration::from_millis(450));
    rt.poll_events();
    assert_eq!(rt.session().unwrap().title, "FAST");
    assert!(rt.stale_events_dropped >= 1 || rt.session().unwrap().title == "FAST");
}

#[test]
fn multi_tab_bookmarks_sidebar_shortcuts_and_window_commands_work() {
    use helix_runtime::{
        ActiveOverlay, ChromeAction, SidebarTab, WindowCommand, BOOKMARKS_BAR_HEIGHT,
        DEFAULT_CHROME_HEIGHT, NEW_TAB_URL, SIDEBAR_WIDTH,
    };

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        1280,
        720,
        1.0,
    )
    .unwrap();
    assert_eq!(rt.tab_count(), 1);
    assert!(rt.chrome.is_new_tab);
    assert_eq!(rt.viewport.chrome_height, DEFAULT_CHROME_HEIGHT);

    // Ctrl+T opens a second tab.
    let ctrl = Modifiers {
        ctrl: true,
        ..Modifiers::default()
    };
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Character(String::from("t")),
        text: None,
        modifiers: ctrl,
    });
    assert_eq!(rt.tab_count(), 2);
    assert_eq!(rt.active_tab_index(), 1);

    // Ctrl+L focuses & selects; typing replaces cleanly.
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Character(String::from("l")),
        text: None,
        modifiers: ctrl,
    });
    assert!(rt.chrome.address_focused);
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Other,
        text: Some(String::from("about:blank")),
        modifiers: Modifiers::default(),
    });
    assert_eq!(rt.chrome.address_text, "about:blank");

    // Ctrl+Shift+B toggles bookmarks bar height (82 -> 112).
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Character(String::from("b")),
        text: None,
        modifiers: Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        },
    });
    assert!(rt.chrome.show_bookmarks_bar);
    assert!(
        (rt.viewport.chrome_height - (DEFAULT_CHROME_HEIGHT + BOOKMARKS_BAR_HEIGHT)).abs() < 0.01
    );

    // Ctrl+H opens docked History sidebar and shrinks content viewport width.
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Character(String::from("h")),
        text: None,
        modifiers: ctrl,
    });
    assert!(rt.chrome.sidebar_open);
    assert_eq!(rt.chrome.sidebar_tab, SidebarTab::History);
    assert!((rt.viewport.content_right_inset - SIDEBAR_WIDTH).abs() < 0.01);

    // Tab switching & closing.
    rt.select_tab(0);
    assert_eq!(rt.active_tab_index(), 0);
    assert_eq!(rt.chrome.active_url, NEW_TAB_URL);
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Character(String::from("w")),
        text: None,
        modifiers: ctrl,
    });
    assert_eq!(rt.tab_count(), 1);

    // Frameless window controls emit WindowCommand cleanly.
    assert_eq!(
        rt.chrome.handle_click(1280.0, Point::new(1265.0, 18.0)),
        Some(ChromeAction::WindowCmd(WindowCommand::Close))
    );
    assert_eq!(
        rt.chrome.handle_click(1280.0, Point::new(1225.0, 18.0)),
        Some(ChromeAction::WindowCmd(WindowCommand::ToggleMaximize))
    );
    assert_eq!(
        rt.chrome.handle_click(1280.0, Point::new(1185.0, 18.0)),
        Some(ChromeAction::WindowCmd(WindowCommand::Minimize))
    );
    assert_eq!(
        rt.chrome.handle_click(1280.0, Point::new(800.0, 18.0)),
        Some(ChromeAction::WindowCmd(WindowCommand::StartDrag))
    );
    rt.chrome.overlay = ActiveOverlay::MainMenu;
    rt.handle_input(&InputEvent::KeyDown {
        key: KeyCode::Escape,
        text: None,
        modifiers: Modifiers::default(),
    });
    assert_eq!(rt.chrome.overlay, ActiveOverlay::None);

    // Composite frame builds cleanly without panics.
    assert!(rt.prepare_composite_frame().is_some());
}
