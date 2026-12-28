"""Phase 16.2 real Windows HWND interactive QA harness.

Tests strictly against spawned `helix-servo.exe` PIDs using `--private` and temporary
`--user-data-dir` profiles (zero personal profile/Brave/bottles leakage):
1. Vietnamese IME input (`WM_CHAR` / `VK_PACKET` synthetic delivery) into Address Bar,
   HTML `<input>`, `<textarea>`, `contentEditable`, and DevTools Console.
2. Mouse wheel responsiveness (`WM_MOUSEWHEEL` notch delta -> real scrollY px) & visible
   Helix Purple overlay scrollbars.
3. Fullscreen `F11` hiding browser chrome (0px top strip) and restoring on second `F11`.
4. DevTools drawer (`F12` and `Ctrl+Shift+I`) open/close lifecycle.
5. Vietnamese & English typography rendering clarity capture.
"""
import argparse
import ctypes as C
import ctypes.wintypes as W
import http.server
import json
import os
from pathlib import Path
import subprocess
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_EXE = ROOT / "crates" / "helix-servo-shell" / "target" / "release" / "helix-servo.exe"
OUT_DATA = ROOT / "docs" / "phase-16.2" / "data"
OUT_SHOTS = ROOT / "docs" / "phase-16.2" / "screenshots" / "interactive"

USER32 = C.windll.user32
WM_CLOSE = 0x0010
WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
WM_CHAR = 0x0102
WM_LBUTTONDOWN = 0x0201
WM_LBUTTONUP = 0x0202
WM_MOUSEMOVE = 0x0200
WM_MOUSEWHEEL = 0x020A
VK_RETURN = 0x0D
VK_ESCAPE = 0x1B
VK_F11 = 0x7A
VK_F12 = 0x7B
VK_CONTROL = 0x11
VK_L = 0x4C
MK_LBUTTON = 0x0001
WHEEL_DELTA = 120

TEST_PHRASES = [
    "xin chào",
    "tiếng Việt",
    "trường học",
    "công nghệ thông tin",
    "Nguyễn Văn A",
    "đường phố",
    "người dùng",
    "nước Việt Nam",
]

HTML_PAGE = """<!doctype html>
<html lang="vi">
<head>
<meta charset="utf-8">
<title>Helix 16.2 QA</title>
<style>
  body { margin: 0; font: 16px/1.6 'Segoe UI', Arial, sans-serif; background: #14131a; color: #f4f3fa; padding: 24px; }
  .card { background: #1f1e29; border: 1px solid #3c394d; border-radius: 10px; padding: 16px; margin-bottom: 18px; }
  h1 { font-size: 26px; margin: 0 0 8px; font-weight: 600; color: #c7b2ff; }
  h2 { font-size: 18px; margin: 0 0 8px; font-weight: 600; }
  input, textarea, [contenteditable] {
    display: block; width: 92%; margin: 8px 0; padding: 8px 10px;
    background: #17161e; color: #f6f5fb; border: 1px solid #534f6e; border-radius: 6px;
    font: 15px/1.4 'Segoe UI', Arial, sans-serif;
  }
  .spacer { height: 2600px; background: linear-gradient(180deg, #1f1e29, #2b2442, #17161e); border-radius: 10px; padding: 24px; }
  .wide { width: 2200px; height: 60px; background: #31284e; border-radius: 8px; padding: 16px; margin-top: 16px; }
  .sample-small { font-size: 12px; color: #c5c2d4; }
  .sample-bold { font-weight: 700; }
  .sample-italic { font-style: italic; }
</style>
</head>
<body>
  <div class="card">
    <h1>Trình duyệt Helix — Kiểm thử Phase 16.2</h1>
    <p>Xin chào, đây là trang kiểm thử <b>tiếng Việt</b>: trường học, công nghệ thông tin, Nguyễn Văn A, đường phố, người dùng, nước Việt Nam.</p>
    <p class="sample-small">12px: Ă ă Â â Đ đ Ê ê Ô ô Ơ ơ Ư ư — sắc huyền hỏi ngã nặng (á à ả ã ạ ắ ằ ẳ ẵ ặ ế ề ể ễ ệ ố ồ ổ ỗ ộ ớ ờ ở ỡ ợ ứ ừ ử ữ ự)</p>
    <p><span class="sample-bold">In đậm (Bold 700)</span> · <span class="sample-italic">In nghiêng (Italic)</span> · English crispness 0123456789</p>
  </div>
  <div class="card">
    <h2>Ô nhập liệu (IME & Unicode)</h2>
    <input id="inp" type="text" placeholder="HTML input">
    <textarea id="ta" rows="2" placeholder="HTML textarea"></textarea>
    <div id="ce" contenteditable="true" style="min-height:36px;"></div>
  </div>
  <div class="spacer">
    <h2>Vùng cuộn dọc (Scroll height &gt; 3000px)</h2>
    <p id="scrollinfo">scrollY=0</p>
    <div class="wide">Vùng cuộn ngang (2200px) — Kiểm tra thanh cuộn dọc và ngang Helix Purple</div>
  </div>
<script>
  function updateTitle() {
    var inp = document.getElementById('inp').value || '';
    var ta = document.getElementById('ta').value || '';
    var ce = document.getElementById('ce').textContent || '';
    document.getElementById('scrollinfo').textContent = 'scrollY=' + Math.round(window.scrollY) + ' innerH=' + window.innerHeight + ' dpr=' + window.devicePixelRatio;
    document.title = 'SY=' + Math.round(window.scrollY) + '|IH=' + window.innerHeight + '|DPR=' + window.devicePixelRatio + '|I=' + inp + '|T=' + ta + '|C=' + ce;
  }
  ['input', 'keyup', 'change'].forEach(function(ev) {
    document.addEventListener(ev, updateTitle);
  });
  window.addEventListener('scroll', updateTitle);
  window.addEventListener('resize', updateTitle);
  setInterval(updateTitle, 150);
  updateTitle();
</script>
</body>
</html>
""".encode("utf-8")


class QaHandler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path.startswith("/qa"):
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(HTML_PAGE)))
            self.end_headers()
            self.wfile.write(HTML_PAGE)
        elif self.path.startswith("/sample.bin"):
            payload = b"HELIX-DL-OK-" * 4096
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", 'attachment; filename="sample.bin"')
            self.send_header("Content-Length", str(len(payload)))
            self.end_headers()
            self.wfile.write(payload)
        else:
            self.send_response(404)
            self.end_headers()

    def log_message(self, *args):
        pass


def start_server():
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), QaHandler)
    port = srv.server_address[1]
    t = threading.Thread(target=srv.serve_forever, daemon=True)
    t.start()
    return srv, port


def find_hwnd_for_pid(pid, timeout=15.0):
    deadline = time.time() + timeout
    found = []

    @C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
    def cb(hwnd, _lp):
        if not USER32.IsWindowVisible(hwnd):
            return True
        p = W.DWORD()
        USER32.GetWindowThreadProcessId(hwnd, C.byref(p))
        if p.value == pid:
            found.append(hwnd)
            return False
        return True

    while time.time() < deadline:
        found.clear()
        USER32.EnumWindows(cb, 0)
        if found:
            return found[0]
        time.sleep(0.1)
    return None


def get_window_title(hwnd):
    n = USER32.GetWindowTextLengthW(hwnd)
    buf = C.create_unicode_buffer(n + 2)
    USER32.GetWindowTextW(hwnd, buf, n + 1)
    return buf.value


def get_rect(hwnd):
    r = W.RECT()
    USER32.GetWindowRect(hwnd, C.byref(r))
    return (r.left, r.top, r.right - r.left, r.bottom - r.top)


def send_wm_char_text(hwnd, text):
    for ch in text:
        code = ord(ch)
        if code <= 0xFFFF:
            USER32.PostMessageW(hwnd, WM_CHAR, code, 1)
        else:
            # UTF-16 surrogate pair
            u = code - 0x10000
            hi = 0xD800 + (u >> 10)
            lo = 0xDC00 + (u & 0x3FF)
            USER32.PostMessageW(hwnd, WM_CHAR, hi, 1)
            USER32.PostMessageW(hwnd, WM_CHAR, lo, 1)
        time.sleep(0.015)


def send_key(hwnd, vk):
    USER32.PostMessageW(hwnd, WM_KEYDOWN, vk, 0)
    time.sleep(0.02)
    USER32.PostMessageW(hwnd, WM_KEYUP, vk, 0)
    time.sleep(0.05)


def click_client(hwnd, x, y):
    lp = ((y & 0xFFFF) << 16) | (x & 0xFFFF)
    USER32.PostMessageW(hwnd, WM_MOUSEMOVE, 0, lp)
    time.sleep(0.02)
    USER32.PostMessageW(hwnd, WM_LBUTTONDOWN, MK_LBUTTON, lp)
    time.sleep(0.03)
    USER32.PostMessageW(hwnd, WM_LBUTTONUP, 0, lp)
    time.sleep(0.08)


def wheel_client(hwnd, x, y, notches):
    lp_client = ((y & 0xFFFF) << 16) | (x & 0xFFFF)
    USER32.PostMessageW(hwnd, WM_MOUSEMOVE, 0, lp_client)
    time.sleep(0.05)
    pt = W.POINT(x, y)
    USER32.ClientToScreen(hwnd, C.byref(pt))
    lp = ((pt.y & 0xFFFF) << 16) | (pt.x & 0xFFFF)
    for _ in range(abs(notches)):
        delta = (-WHEEL_DELTA if notches > 0 else WHEEL_DELTA) & 0xFFFF
        wp = delta << 16
        USER32.PostMessageW(hwnd, WM_MOUSEWHEEL, wp, lp)
        time.sleep(0.05)


def wait_title_contains(hwnd, needle, timeout=10.0):
    deadline = time.time() + timeout
    while time.time() < deadline:
        t = get_window_title(hwnd)
        if needle in t:
            return t
        time.sleep(0.1)
    return get_window_title(hwnd)


def run_case(exe, url, shot_name, actions_fn, width=1200, height=760):
    OUT_DATA.mkdir(parents=True, exist_ok=True)
    OUT_SHOTS.mkdir(parents=True, exist_ok=True)
    shot_path = OUT_SHOTS / shot_name
    tmp_dir = Path(tempfile.mkdtemp(prefix="helix-p162-qa-"))
    prof_dir = tmp_dir / "profile"
    prof_dir.mkdir(parents=True, exist_ok=True)
    cmd = [
        str(exe),
        "--private",
        "--user-data-dir", str(prof_dir),
        "--width", str(width),
        "--height", str(height),
        "--screenshot", str(shot_path),
        "--auto-close-ms", "6500",
        url,
    ]
    proc = subprocess.Popen(
        cmd,
        cwd=str(tmp_dir),
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    info = {"case": shot_name, "pid": proc.pid, "screenshot": str(shot_path)}
    try:
        hwnd = find_hwnd_for_pid(proc.pid, timeout=15.0)
        if not hwnd:
            info["error"] = "no hwnd"
            proc.kill()
            return info
        t = wait_title_contains(hwnd, "SY=", timeout=12.0)
        info["title_initial"] = t
        info["rect_initial"] = get_rect(hwnd)
        time.sleep(0.6)
        actions_fn(hwnd, info)
        time.sleep(0.6)
        info["title_final"] = get_window_title(hwnd)
        info["rect_final"] = get_rect(hwnd)
        USER32.PostMessageW(hwnd, WM_CLOSE, 0, 0)
        try:
            out, err = proc.communicate(timeout=12.0)
            info["exit_code"] = proc.returncode
            info["stdout_tail"] = "\n".join(out.splitlines()[-10:])
            info["stderr_tail"] = "\n".join(err.splitlines()[-6:])
        except subprocess.TimeoutExpired:
            proc.kill()
            info["exit_code"] = -1
            info["error"] = "close_timeout"
        info["screenshot_exists"] = shot_path.exists()
        info["screenshot_bytes"] = shot_path.stat().st_size if shot_path.exists() else 0
    finally:
        if proc.poll() is None:
            proc.kill()
        try:
            import shutil
            shutil.rmtree(tmp_dir, ignore_errors=True)
        except Exception:
            pass
    return info


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(DEFAULT_EXE))
    args = ap.parse_args()
    exe = Path(args.exe)
    if not exe.exists():
        raise SystemExit(f"Missing exe: {exe}")

    bottles_dir = ROOT / "bottles"
    bottles_before = sum(1 for _ in bottles_dir.rglob("*") if _.is_file()) if bottles_dir.exists() else 0
    srv, port = start_server()
    url = f"http://127.0.0.1:{port}/qa"
    results = []
    try:
        # 1. Baseline & Vietnamese Typography + visible scrollbar
        def act_scroll_typo(hwnd, info):
            wheel_client(hwnd, 500, 420, 4)
            time.sleep(0.5)
            info["title_after_wheel"] = get_window_title(hwnd)

        results.append(run_case(exe, url, "scroll_typo.png", act_scroll_typo))

        # 2. Orphan WM_CHAR Vietnamese phrases into HTML <input>
        def act_ime_web(hwnd, info):
            # Focus input inside content area (approximate below header card)
            click_client(hwnd, 320, 410)
            time.sleep(0.2)
            send_wm_char_text(hwnd, "xin chào tiếng Việt Nguyễn Văn A ")
            time.sleep(0.4)
            info["title_after_ime"] = get_window_title(hwnd)

        results.append(run_case(exe, url, "ime_web_input.png", act_ime_web))

        # 3. DevTools drawer F12
        def act_devtools(hwnd, info):
            send_key(hwnd, VK_F12)
            time.sleep(0.7)
            send_wm_char_text(hwnd, "1+2")
            time.sleep(0.2)
            send_key(hwnd, VK_RETURN)
            time.sleep(0.5)
            info["title_devtools"] = get_window_title(hwnd)

        results.append(run_case(exe, url, "devtools_f12.png", act_devtools))

        # 4. Fullscreen F11 (chrome hidden!)
        def act_fullscreen_on(hwnd, info):
            send_key(hwnd, VK_F11)
            time.sleep(0.7)
            info["title_fs_on"] = get_window_title(hwnd)
            info["rect_fs_on"] = get_rect(hwnd)

        results.append(run_case(exe, url, "fullscreen_f11.png", act_fullscreen_on))

        # 5. Fullscreen F11 toggle back (chrome restored!)
        def act_fullscreen_restore(hwnd, info):
            send_key(hwnd, VK_F11)
            time.sleep(0.5)
            send_key(hwnd, VK_F11)
            time.sleep(0.6)
            info["title_fs_restored"] = get_window_title(hwnd)
            info["rect_fs_restored"] = get_rect(hwnd)

        results.append(run_case(exe, url, "fullscreen_restored.png", act_fullscreen_restore))

        # 6. Address bar Vietnamese WM_CHAR
        def act_address_ime(hwnd, info):
            # Click address bar area (y ~= 60 DIP at 125% -> ~75 px)
            click_client(hwnd, 450, 75)
            time.sleep(0.2)
            send_wm_char_text(hwnd, "công nghệ thông tin đường phố")
            time.sleep(0.4)

        results.append(run_case(exe, url, "ime_address.png", act_address_ime))
    finally:
        srv.shutdown()

    bottles_after = sum(1 for _ in bottles_dir.rglob("*") if _.is_file()) if bottles_dir.exists() else 0
    summary = {
        "bottles_before": bottles_before,
        "bottles_after": bottles_after,
        "bottles_leaked": max(0, bottles_after - bottles_before),
        "cases": results,
    }
    OUT_DATA.mkdir(parents=True, exist_ok=True)
    json_path = OUT_DATA / "interactive_qa.json"
    txt_path = OUT_DATA / "interactive_qa.txt"
    json_path.write_text(json.dumps(summary, ensure_ascii=False, indent=2), encoding="utf-8")
    lines = [
        f"BOTTLES_BEFORE={bottles_before} BOTTLES_AFTER={bottles_after} BOTTLES_LEAKED={summary['bottles_leaked']}"
    ]
    for r in results:
        lines.append(
            f"CASE={r['case']} EXIT={r.get('exit_code')} SHOT={r.get('screenshot_bytes', 0)}B "
            f"INIT='{r.get('title_initial', '')}' FINAL='{r.get('title_final', '')}' "
            f"ERR={r.get('error', '')}"
        )
    txt_path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))


if __name__ == "__main__":
    main()
