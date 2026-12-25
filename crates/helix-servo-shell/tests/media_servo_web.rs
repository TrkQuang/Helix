//! Stage 6 & 10 live Servo `0.9.0` `<video>` / `<audio>` Web integration test inside
//! zero-capability Windows `AppContainer` (`-M --headless`).
#![cfg(all(feature = "servo-engine", windows))]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use helix_media::generate_test_mp4;

fn exe_path() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_helix-servo"))
}

fn serve_media_page(mp4_bytes: Vec<u8>) -> (String, Arc<AtomicBool>, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_t = Arc::clone(&stop);

    let html = r#"<!doctype html>
<html>
<head><meta charset="utf-8"><title>Helix Media Test</title>
<style>body { margin: 0; background: #101218; color: #eef; font-family: sans-serif; }
video { width: 640px; height: 360px; display: block; border: 2px solid #7b5cff; }</style>
</head>
<body>
<video id="v" src="/sample.mp4" muted autoplay playsinline></video>
<div id="status">loading</div>
<script>
const v = document.getElementById('v');
window.__helix = {
  canH264: v.canPlayType('video/mp4; codecs="avc1.42E01E, mp4a.40.2"'),
  canAv1: v.canPlayType('video/mp4; codecs="av01.0.04M.08"'),
  canMp3: document.createElement('audio').canPlayType('audio/mpeg'),
  canWav: document.createElement('audio').canPlayType('audio/wav'),
  mse: typeof window.MediaSource !== 'undefined',
  eme: typeof navigator.requestMediaKeySystemAccess === 'function',
  meta: false, playing: false, pausedOk: false, seekOk: false,
  w: 0, h: 0, dur: 0, t: 0
};
v.addEventListener('loadedmetadata', () => {
  window.__helix.meta = true;
  window.__helix.w = v.videoWidth;
  window.__helix.h = v.videoHeight;
  window.__helix.dur = v.duration;
});
v.addEventListener('timeupdate', () => {
  window.__helix.t = v.currentTime;
  if (v.currentTime > 0.05 && !window.__helix.playing) {
    window.__helix.playing = true;
    v.pause();
    window.__helix.pausedOk = v.paused;
    v.currentTime = 0.4;
    window.__helix.seekOk = v.currentTime >= 0.35;
    v.play();
  }
});
</script>
</body>
</html>"#
        .to_owned();
    let html_bytes = html.into_bytes();

    let handle = thread::spawn(move || {
        while !stop_t.load(Ordering::Acquire) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                    let mut req_buf = [0_u8; 4096];
                    let n = stream.read(&mut req_buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    if first.contains("/sample.mp4") {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n",
                            mp4_bytes.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(&mp4_bytes);
                    } else {
                        let hdr = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            html_bytes.len()
                        );
                        let _ = stream.write_all(hdr.as_bytes());
                        let _ = stream.write_all(&html_bytes);
                    }
                    let _ = stream.flush();
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    });
    (format!("http://{addr}/"), stop, handle)
}

#[test]
fn servo_appcontainer_video_can_play_type_decode_and_render() {
    let dir = std::env::temp_dir().join("helix-phase14-tests");
    let _ = std::fs::create_dir_all(&dir);
    let mp4_path = dir.join("web_480p.mp4");
    let shot_path = dir.join("web_video_render.png");
    let _ = std::fs::remove_file(&shot_path);
    generate_test_mp4(&mp4_path, 854, 480, 30, 2.0).expect("generate 480p MP4");
    let mp4_bytes = std::fs::read(&mp4_path).expect("read MP4");

    let (url, stop, server) = serve_media_page(mp4_bytes);
    let start = Instant::now();
    let out = Command::new(exe_path())
        .arg(&url)
        .arg("-M")
        .arg("--headless")
        .arg("--width")
        .arg("800")
        .arg("--height")
        .arg("500")
        .arg("--auto-close-ms")
        .arg("3500")
        .arg("--timeout-ms")
        .arg("10000")
        .arg("--screenshot")
        .arg(&shot_path)
        .arg("--probe-js")
        .arg("JSON.stringify(window.__helix)")
        .output()
        .expect("run helix-servo -M --headless");
    stop.store(true, Ordering::Release);
    let _ = server.join();

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    eprintln!(
        "ELAPSED={:?}\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}",
        start.elapsed()
    );
    assert!(out.status.success(), "helix-servo exited non-zero");

    // Verify AppContainer capability probing works honestly through the exact-SID bridge!
    assert!(
        stdout.contains("canH264") && stdout.contains("probably"),
        "expected canPlayType(H.264)=probably inside AppContainer, got:\n{stdout}"
    );
    assert!(
        stdout.contains("\"meta\":true") && stdout.contains("\"w\":854") && stdout.contains("\"h\":480"),
        "expected real WMF decoded <video> metadata (854x480) inside Servo AppContainer, got:\n{stdout}"
    );
    assert!(
        shot_path.is_file(),
        "expected captured video screenshot at {}",
        shot_path.display()
    );
    let png_size = std::fs::metadata(&shot_path).unwrap().len();
    assert!(png_size > 1500, "screenshot unexpectedly tiny: {png_size}B");
}
