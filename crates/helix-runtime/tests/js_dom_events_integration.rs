//! Milestone 4 integration test: real `BrowserRuntime` pointer click -> hit testing ->
//! JS event listener -> DOM mutation -> re-render invalidation + `preventDefault` blocking `<a href>`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use helix_network::SchemePolicy;
use helix_runtime::{BrowserRuntime, InputEvent, MouseButton, RuntimeLimits};

fn serve_once_html(html: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().unwrap();
    let url = format!("http://127.0.0.1:{}/", addr.port());
    thread::spawn(move || {
        for stream in listener.incoming().take(3) {
            let Ok(mut s) = stream else { break };
            let mut buf = [0_u8; 2048];
            let _ = s.read(&mut buf);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                html.len(),
                html
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });
    url
}

#[test]
fn native_click_triggers_js_listener_mutates_dom_and_prevents_link_navigation() {
    let url = serve_once_html(
        r#"<!doctype html><html><head><title>Evt</title></head>
        <body style="margin:0">
          <a id="lnk" href="/blocked" style="display:block;width:240px;height:60px;background:#334455;color:#fff">Click me</a>
          <script>
            let n = 0;
            const lnk = document.getElementById("lnk");
            lnk.addEventListener("click", (e) => {
              e.preventDefault();
              n++;
              lnk.textContent = "Clicked " + n;
              document.title = "Title " + n;
            });
          </script>
        </body></html>"#,
    );

    let mut rt = BrowserRuntime::new(
        RuntimeLimits::default(),
        SchemePolicy::browser_default(),
        None,
        800,
        600,
        1.0,
    )
    .expect("runtime");
    let outcome = rt.navigate_blocking(&url).expect("navigate");
    assert_eq!(outcome.scripts_executed, 1);
    assert_eq!(outcome.js_errors, 0);

    let _ = rt.prepare_composite_frame();
    let chrome_h = rt.viewport.chrome_height;
    let y = f64::from(chrome_h) + 25.0;
    rt.handle_input(&InputEvent::PointerDown {
        button: MouseButton::Left,
        x: 60.0,
        y,
    });
    rt.handle_input(&InputEvent::PointerUp {
        button: MouseButton::Left,
        x: 60.0,
        y,
    });

    // Must remain on original URL (preventDefault blocked navigation to /blocked).
    assert_eq!(rt.session().unwrap().url.as_str(), url);
    assert_eq!(rt.session().unwrap().title, "Title 1");
    let lnk_text = {
        let doc = rt.document().unwrap();
        let lnk = doc.get_element_by_id(doc.root(), "lnk").unwrap();
        doc.text_content(lnk)
    };
    assert_eq!(lnk_text, "Clicked 1");
    assert!(rt.prepare_composite_frame().is_some());
}
