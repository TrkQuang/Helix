"""Windows native Helix QA using a temporary profile, local HTTP and owned HWNDs.

Run via python tools/phase16_ui_qa.py [--baseline] [--only website menu ...].
Opt in to the public example.org smoke test with --only https.
Each image comes from --screenshot at application exit, never from the desktop.
Logs are measurements, not a substitute for checking the captured state visually.
"""
import argparse
import ctypes as C
import ctypes.wintypes as W
import hashlib
import http.server
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import threading
import time
import urllib.parse
import zlib

ROOT = Path(__file__).resolve().parents[1]
SHELL = ROOT / "crates" / "helix-servo-shell"
OUT = ROOT / "docs" / "phase-16"
PNG = OUT / "screenshots" / "ui"
LOG = OUT / "data" / "ui"
WIDTH, HEIGHT = 1120, 680
TITLES = [
    "Field notes", "Architecture", "Tools for teams", "Lab journal", "A quieter workspace",
    "The weekly review", "Reading list", "Getting started", "System design", "Shortcuts",
    "Notes on the anatomy of a very long and deliberately truncated tab title",
]

# Same served article in both runs, independent of chrome state and theme.
ARTICLE = """<!doctype html>
<meta charset=utf-8><title>{title}</title>
<style>
body {{margin:0;background:#f8f8f6;color:#1b2633;font:16px/1.55 'Segoe UI',sans-serif}}
main,nav {{margin:auto;max-width:800px;padding:0 32px}}
header {{border-bottom:1px solid #dedfdb;background:white}}
nav {{display:flex;align-items:center;height:70px}}
b {{font-size:20px;letter-spacing:-.6px;margin-right:auto}}
a {{color:#375b65;text-decoration:none;margin-left:24px;font-size:14px}}
section {{padding-top:54px}}
small {{font:600 13px 'Segoe UI';color:#27695e;letter-spacing:1px}}
h1 {{font:600 48px/1.15 'Segoe UI';margin:14px 0;letter-spacing:-1.8px}}
p {{max-width:635px;color:#52626a;font-size:18px}}
hr {{border:none;border-top:1px solid #d8dedb;margin:36px 0}}
h2 {{font-size:24px;letter-spacing:-.4px;margin:18px 0 0}}
</style>
<header><nav><b>Fieldwork</b><a href="/0">Notes</a><a href="/1">Architecture</a>
<a href="/2">Tools</a></nav></header>
<main><section><small>ENGINEERING NOTES &nbsp; / &nbsp; 06</small>
<h1>{title}</h1>
<p>How do you make a busy interface easier to read? Start by following a single task,
from the moment someone opens a tab to the moment they close it.</p>
<hr><h2>Keep the page in view</h2>
<p>Give the article room to breathe. The width of each line should make it easy
to find the start of the next one, even as the window changes size.</p>
<h2>Use the keyboard</h2>
<p>Try following a link, returning to the previous page, and switching tabs.
Small delays are easier to spot when the pointer stays still.</p>
</section></main>"""


# An independent viewport probe owned by the fixture. Never injected into other documents.
PROBE = """<!doctype html><meta charset=utf-8><title>Viewport</title>
<h1>Viewport dimensions</h1><p id=dimensions></p><script>
function record() {
    document.title = [innerWidth, innerHeight, devicePixelRatio].join(" / ");
    document.getElementById('dimensions').textContent = document.title;
}
record();
window.addEventListener("resize", record);
</script>"""


class Site(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        path = urllib.parse.urlsplit(self.path).path.strip("/")
        if path == "viewport":
            data = PROBE.encode()
        elif path.isdigit():
            data = ARTICLE.format(title=TITLES[int(path) % len(TITLES)]).encode()
        else:
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def log_message(self, *args):
        pass


user = C.WinDLL("user32", use_last_error=True)
kernel = C.WinDLL("kernel32", use_last_error=True)
psapi = C.WinDLL("psapi", use_last_error=True)
user.SetProcessDpiAwarenessContext(C.c_void_p(-4))  # This Python process only.
window_callback = C.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
user.EnumWindows.argtypes = (window_callback, W.LPARAM)
user.GetWindowThreadProcessId.argtypes = (W.HWND, C.POINTER(W.DWORD))
user.IsWindowVisible.argtypes = (W.HWND,)
user.PostMessageW.argtypes = (W.HWND, W.UINT, W.WPARAM, W.LPARAM)
user.GetDpiForWindow.argtypes = (W.HWND,)
user.GetWindowTextW.argtypes = (W.HWND, W.LPWSTR, C.c_int)
user.GetClientRect.argtypes = (W.HWND, C.POINTER(W.RECT))
user.SetWindowPos.argtypes = (W.HWND, W.HWND, C.c_int, C.c_int, C.c_int, C.c_int, W.UINT)
kernel.GetProcessTimes.argtypes = (W.HANDLE,) + (C.POINTER(C.c_uint64),) * 4


class Memory(C.Structure):
    _fields_ = [("size", W.DWORD), ("faults", W.DWORD)] + [
        (name, C.c_size_t) for name in (
            "peak_ws", "ws", "peak_paged", "paged", "peak_nonpaged",
            "nonpaged", "commit", "peak_commit", "private"
        )
    ]


psapi.GetProcessMemoryInfo.argtypes = (W.HANDLE, C.POINTER(Memory), W.DWORD)


def sample(proc):
    mem = Memory()
    mem.size = C.sizeof(mem)
    ticks = [C.c_uint64() for _ in range(4)]
    handle = int(proc._handle)
    if not (psapi.GetProcessMemoryInfo(handle, C.byref(mem), mem.size)
            and kernel.GetProcessTimes(handle, *(C.byref(t) for t in ticks))):
        raise C.WinError(C.get_last_error())
    return {"time": time.perf_counter(), "cpu": (ticks[2].value + ticks[3].value) / 1e7,
            "private": mem.private, "ws": mem.ws}


def owner(hwnd):
    pid = W.DWORD()
    user.GetWindowThreadProcessId(hwnd, C.byref(pid))
    return pid.value


def title(hwnd):
    buf = C.create_unicode_buffer(1024)
    user.GetWindowTextW(hwnd, buf, 1024)
    return buf.value


class Browser:
    def __init__(self, proc):
        self.proc = proc
        self.hwnd = None
        self.messages = 0

        @window_callback
        def find(hwnd, _):
            if owner(hwnd) == proc.pid and user.IsWindowVisible(hwnd):
                if "Helix" in title(hwnd):
                    self.hwnd = hwnd
                    return False
            return True

        until = time.perf_counter() + 12
        while not self.hwnd and proc.poll() is None and time.perf_counter() < until:
            user.EnumWindows(find, 0)
            time.sleep(.02)
        if not self.hwnd:
            raise RuntimeError("No Helix window for the launched PID")
        self.dpi = user.GetDpiForWindow(self.hwnd)
        self.scale = self.dpi / 96
        # Keep the QA window beyond the primary work area. No cursor movement,
        # desktop capture or input is ever directed to another application.
        self.check()
        if not user.SetWindowPos(self.hwnd, None, user.GetSystemMetrics(0) - 2,
                                 user.GetSystemMetrics(1) - 2, 0, 0, 0x15):
            raise C.WinError(C.get_last_error())

    def check(self):
        if self.proc.poll() is not None or owner(self.hwnd) != self.proc.pid:
            raise RuntimeError("Window or process changed")

    def post(self, message, w=0, l=0):
        self.check()
        if not user.PostMessageW(self.hwnd, message, w, l):
            raise C.WinError(C.get_last_error())
        self.messages += 1

    def move(self, x, y):
        point = round(y * self.scale) << 16 | round(x * self.scale)
        self.post(0x200, 0, point)
        return point

    def click(self, x, y, right=False):
        point = self.move(x, y)
        self.post(0x204 if right else 0x201, 2 if right else 1, point)
        self.post(0x205 if right else 0x202, 0, point)
        time.sleep(.09)

    def key(self, vk):
        code = 1 | user.MapVirtualKeyW(vk, 0) << 16
        self.post(0x100, vk, code)
        # Winit assembles WM_KEYDOWN + WM_CHAR before the following key transition.
        time.sleep(.05)
        self.post(0x101, vk, code | 0xc0000000)
        time.sleep(.04)

    def resize(self, width, height):
        self.check()
        if not user.SetWindowPos(self.hwnd, None, 0, 0, round(width * self.scale),
                                 round(height * self.scale), 0x16):
            raise C.WinError(C.get_last_error())

    def menu(self, row=None):
        self.click(WIDTH - 24, 60)
        if row is not None:
            self.click(WIDTH - 176, 110 + row * 32 + 9 * sum(row > g for g in (2, 5, 9)))

    def act(self, case, log, baseline):
        if case == "focused":
            self.click(330, 60)
        elif case == "autocomplete":
            self.click(330, 60)
            for ch in "O":
                self.key(ord(ch))
        elif case == "shields":
            self.click(WIDTH - (26 if baseline else 63), 60)
        elif case == "menu":
            self.menu()
        elif case in ("settings", "bookmarks", "downloads", "records", "history", "appearance"):
            self.menu({"settings": 10, "bookmarks": 5, "downloads": 4, "records": 4, "history": 3,
                       "appearance": 10}[case])
            if case == "appearance":
                self.click(WIDTH - 277, 210)
                self.click(WIDTH - 277, 242)
        elif case in ("pinned", "duplicate", "others", "right", "restore"):
            if case == "restore":
                # Middle-click the last of five tabs then reopen it from the context menu.
                point = self.move(846, 20)
                self.post(0x207, 0x10, point)
                self.post(0x208, 0, point)
                time.sleep(.12)
            x = 285 if case == "right" else 64
            self.click(x, 20, right=True)
            slot = {"pinned": 0, "duplicate": 1, "restore": 2, "others": 3, "right": 4}[case]
            self.click(x + 85, 62 + 32 * slot + (9 if slot > 2 else 0))
        elif case == "drag":
            self.post(0x201, 1, self.move(64, 20))
            for x in [120, 225, 301, 430, 461]:
                self.move(x, 20)
                time.sleep(.04)
            self.post(0x202, 0, self.move(461, 20))
        elif case == "narrow":
            self.resize(370, 328)
            time.sleep(.16)
            self.click(307, 60)
        elif case == "back":
            self.click(790, 116)
            time.sleep(.25)
            log["after_link"] = title(self.hwnd)
            self.click(23, 60)
        elif case == "forward":
            self.click(790, 116)
            time.sleep(.21)
            self.click(23, 60)
            time.sleep(.21)
            log["after_back"] = title(self.hwnd)
            self.click(58, 60)
        elif case in ("f11", "fullscreen"):
            self.key(0x7a)
            time.sleep(.18)
            rect = W.RECT()
            user.GetClientRect(self.hwnd, C.byref(rect))
            log["fullscreen_size"] = [rect.right, rect.bottom]
            if case == "f11":
                self.key(0x7a)
        elif case == "escape":
            self.key(0x75)  # F6 address focus
            self.key(ord("O"))
            time.sleep(.15)
            self.key(0x1b)
        elif case == "complete":
            self.click(300, 60)
            self.key(ord("O"))
            time.sleep(.16)
            self.key(0x28)
            self.key(0x28)
            self.key(0x0d)
        elif case == "context":
            self.click(64, 20, right=True)
        elif case == "resize":
            self.resize(840, 580)
        elif case == "viewport":
            log["initial_viewport"] = title(self.hwnd)
            self.resize(840, 580)
        elif case in ("switch", "timings"):
            # Observe title round-trip latency; not a compositor timing.
            observations = []
            series = [(64, TITLES[0]), (263, TITLES[1])]
            for x, expected in (series * 10 if case == "timings" else series + series[:1]):
                point = self.move(x, 20)
                start = time.perf_counter()
                self.post(0x201, 1, point)
                self.post(0x202, 0, point)
                while time.perf_counter() - start < .25:
                    if expected in title(self.hwnd):
                        observations.append(round((time.perf_counter() - start) * 1000, 2))
                        break
                    time.sleep(.002)
                else:
                    observations.append(None)
                if case == "timings":
                    time.sleep(.10)
            log["tab_to_title_ms"] = observations
            if case == "timings" and not baseline:
                for _ in range(10):
                    self.menu()
                    self.key(0x1b)
                for _ in range(10):
                    self.key(0x75)
                    self.key(ord("O"))
                    self.key(0x1b)
                for _ in range(5):
                    for w, h in [(840, 580), (WIDTH, HEIGHT)]:
                        self.resize(w, h)
                        time.sleep(.16)
        elif case == "dpi":
            # First article navigation link, using the actual viewport after the toolbar.
            self.click(790, 116)
        elif case == "zoom":
            self.menu(6)
        elif case == "find":
            self.menu(9)
            for ch in "PAGE":
                self.key(ord(ch))
        elif case == "scroll":
            self.move(480, 370)
            self.post(0x20a, (-240 & 0xffff) << 16)
        elif case in ("settings_keyboard", "settings_focus"):
            self.key(0x79)  # F10
            self.key(0x26)  # last menu item
            self.key(0x26)
            self.key(0x0d)
            if case == "settings_focus":
                self.key(0x28)
                self.key(0x28)
        elif case == "keyboard":
            self.menu()
            self.key(0x28)
            self.key(0x28)
        self.move(86, 260)  # Prevent incidental tooltips over the capture.


def save_fixture(profile, origin):
    profile.mkdir()
    (profile / "settings.cfg").write_text("HELIX_SETTINGS_V1\ntheme=Dark\n", encoding="utf-8")
    for store, indices in [("bookmarks", [1, 3, 4]), ("history", [0, 2, 3])]:
        data = f"HELIX_{store.upper()}_V1\n"
        for i in indices:
            data += f"{origin}/{i}\t{TITLES[i]}\t{i + 1}\n"
        (profile / f"{store}.tsv").write_text(data, encoding="utf-8")


def viewport_hash(raw, dpi):
    """Compare independent PNG rows below 82 logical px, excluding the browser bars.

    The shell writes noninterlaced RGBA8 with per-row Sub filtering. A different filter
    might depend on pixels from the toolbar, so reject it rather than compare blindly.
    """
    if raw[24:29] != bytes([8, 6, 0, 0, 0]):
        return None
    width, height = struct.unpack(">II", raw[16:24])
    stride = 1 + width * 4
    chunks = []
    pos = 8
    while pos < len(raw):
        length = int.from_bytes(raw[pos:pos + 4], "big")
        if raw[pos + 4:pos + 8] == b"IDAT":
            chunks.append(raw[pos + 8:pos + 8 + length])
        pos += 12 + length
    rows = zlib.decompress(b"".join(chunks))
    if len(rows) != stride * height or set(rows[::stride]) != {1}:
        return None
    top = int(82 * dpi / 96 + 0.5)
    return hashlib.sha256(rows[stride * top:]).hexdigest()


def measure(case, exe, name, profile, work, origin):
    temp_png = work / f"{name}.png"
    logfile = LOG / f"{name}.txt"
    private = case == "private"
    tabs = {"empty": [], "five": list(range(5)), "ten": list(range(10)), "dark": [2],
            "overflow": list(range(21)) + [10], "switch": list(range(5)),
            "context": list(range(5)), "private": []}.get(case, [4])
    if case in ("drag", "pinned", "duplicate", "others", "right", "restore", "timings"):
        tabs = list(range(5))
    if case == "viewport":
        tabs = ["viewport"]
    if case == "records":
        (profile / "downloads.tsv").write_text(
            "HELIX_DOWNLOADS_V1\n"
            f"1\t{origin}/draft\tdraft.pdf\tdraft.pdf\t0\t1200\tcancelled\t0\n"
            f"2\t{origin}/notes\tnotes.txt\tnotes.txt\t1200\t1200\tcompleted\t0\n",
            encoding="utf-8")
    close_ms = {"https": 6500, "timings": 19000}.get(case, 2800)
    args = [str(exe), "-M", "--user-data-dir", str(profile), "--new-window",
            "--width", str(WIDTH), "--height", str(HEIGHT), "--auto-close-ms",
            str(close_ms),
            "--screenshot", str(temp_png)]
    if private:
        args.append("--private")
    if case == "cpu":
        args.append("--cpu-render")
    for tab in tabs:
        args.extend(["--tab", "https://example.org/" if case == "https" else f"{origin}/{tab}"])
    log = {"case": case, "private_mode": private, "tab_count": len(tabs) or 1}
    start = time.perf_counter()
    with logfile.open("wb") as output:
        startup = subprocess.STARTUPINFO()
        startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
        startup.wShowWindow = 4  # SW_SHOWNOACTIVATE
        proc = subprocess.Popen(args, cwd=work, env=dict(os.environ, HELIX_UI_TIMINGS="1"),
                                stdout=output, stderr=subprocess.STDOUT, startupinfo=startup)
        try:
            win = Browser(proc)
            log.update(window_ms=round((time.perf_counter() - start) * 1e3, 1), dpi=win.dpi)
            if case == "https":
                time.sleep(4.6)
            elif case in ("empty", "website"):
                # Allow first paint + initialization to settle before the idle sample.
                time.sleep(1.72)
            else:
                time.sleep(1.28)
            initial = sample(proc)
            if case == "timings":
                time.sleep(4)
                idle = sample(proc)
                interval = idle["time"] - initial["time"]
                log["idle"] = {"seconds": round(interval, 3), "private_B": idle["private"],
                               "working_set_B": idle["ws"],
                               "cpu_single_core_pct": round(100 * (idle["cpu"] - initial["cpu"]) / interval, 2)}
                initial = idle
            if case not in ("empty", "website"):
                win.act(case, log, name.startswith("before_"))
            time.sleep(.7)
            final = sample(proc)
            interval = final["time"] - initial["time"]
            log.update(private_B=final["private"], working_set_B=final["ws"],
                       sampled_s=round(interval, 3), messages=win.messages,
                       cpu_single_core_pct=round(100 * (final["cpu"] - initial["cpu"]) / interval, 2),
                       title=title(win.hwnd))
        except Exception as exc:
            log["interaction_error"] = str(exc)
        finally:
            try:
                proc.wait(timeout=22)
            except subprocess.TimeoutExpired:
                # Only the process handle created above, never by image name.
                proc.kill()
                proc.wait()
                log["timeout"] = True
    log.update(exit=proc.returncode, elapsed_s=round(time.perf_counter() - start, 2))
    if temp_png.is_file():
        raw = temp_png.read_bytes()
        if raw.startswith(b"\x89PNG") and len(raw) > 24:
            log["png"] = list(struct.unpack(">II", raw[16:24]))
            log["sha256"] = hashlib.sha256(raw).hexdigest()
            if "dpi" in log:
                log["viewport_sub_scanlines_sha256"] = viewport_hash(raw, log["dpi"])
            (PNG / f"{name}.png").write_bytes(raw)
    text = logfile.read_text(encoding="utf-8", errors="replace")
    tabs_final = [line.split(" status=", 1)[0].strip() for line in text.splitlines()
                  if line.startswith("  tab-") and " status=" in line]
    log["tabs_at_exit"] = tabs_final
    if case in ("appearance", "light"):
        settings = (profile / "settings.cfg").read_text(encoding="utf-8")
        log["theme_saved"] = next((s for s in settings.splitlines() if s.startswith("theme=")), None)
    if not name.startswith("before_"):
        checks = {}
        expected_tabs = {"duplicate": 6, "others": 1, "right": 2, "restore": 5,
                         "drag": 5, "pinned": 5, "ten": 10, "overflow": 22}
        if case in expected_tabs:
            checks["tab_count"] = len(tabs_final) == expected_tabs[case]
        if case == "drag":
            checks["reordered"] = tabs_final == ["tab-2", "tab-3", "tab-1", "tab-4", "tab-5"]
        if case == "restore":
            checks["closed_and_reopened"] = "tab-6" in tabs_final and "tab-5" not in tabs_final
        if case in ("appearance", "light"):
            checks["theme"] = log.get("theme_saved") == "theme=Light"
        if case in ("back", "forward", "dpi", "complete"):
            expected = {"back": 4, "forward": 0, "dpi": 0, "complete": 3}[case]
            checks["title"] = log.get("title", "").startswith(TITLES[expected])
            if case == "back":
                checks["link"] = log.get("after_link", "").startswith(TITLES[0])
            if case == "forward":
                checks["after_back"] = log.get("after_back", "").startswith(TITLES[4])
        if case in ("switch", "timings"):
            expected_count = 20 if case == "timings" else 3
            checks["switch"] = len(log.get("tab_to_title_ms", [])) == expected_count and all(log["tab_to_title_ms"])
        if case == "f11":
            checks["fullscreen_roundtrip"] = bool(log.get("fullscreen_size")) and log.get("png") != log.get("fullscreen_size")
        if case == "fullscreen":
            checks["fullscreen_size"] = bool(log.get("fullscreen_size")) and log["fullscreen_size"] == log.get("png")
        if case == "viewport":
            checks["reflow"] = all("/" in log.get(k, "") for k in ("title", "initial_viewport")) and log.get("title") != log.get("initial_viewport")
        if case == "resize" and "dpi" in log:
            checks["resized"] = log.get("png") == [round(i * log["dpi"] / 96) for i in (840, 580)]
        if case == "private":
            checks["no_saved_profile"] = not (profile / "settings.cfg").exists()
        if case == "https":
            checks["title"] = log.get("title", "").startswith("Example Domain")
        log["checks"] = checks
    return log


CASES = ["empty", "website", "five", "ten", "focused", "autocomplete", "menu", "shields",
         "downloads", "bookmarks", "settings", "dark", "private", "dpi", "history",
         "context", "switch", "resize", "keyboard", "overflow", "find", "zoom", "scroll",
         "appearance", "light", "drag", "pinned", "duplicate", "others", "right", "restore",
         "narrow", "back", "forward", "f11", "escape", "complete", "cpu", "settings_keyboard",
         "fullscreen", "settings_focus", "records", "viewport"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", action="store_true")
    parser.add_argument("--only", nargs="+", choices=CASES + ["https", "timings"])
    args = parser.parse_args()
    exe = SHELL / "target" / ("ui-baseline.exe" if args.baseline else "release/helix-servo.exe")
    prefix = "before_" if args.baseline else ""
    cases = args.only or (["empty", "website", "switch"] if args.baseline else CASES)
    if "light" in cases and "appearance" not in cases:
        cases.insert(cases.index("light"), "appearance")
    if not exe.is_file():
        parser.error(f"Missing browser binary {exe}")
    with exe.open("rb") as binary:
        exe_hash = hashlib.file_digest(binary, "sha256").hexdigest()
    failed = []
    website_hash = None
    PNG.mkdir(exist_ok=True, parents=True)
    LOG.mkdir(exist_ok=True, parents=True)
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site) as server:
        origin = f"http://127.0.0.1:{server.server_port}"
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            with tempfile.TemporaryDirectory(prefix="helix-ui-") as tmp:
                work = Path(tmp)
                for case in cases:
                    name = prefix + case
                    profile = work / ("appearance" if case == "light" else case)
                    if case not in ("light", "private"):
                        save_fixture(profile, origin)
                    result = measure(case, exe, name, profile, work, origin)
                    result["exe_sha256"] = exe_hash
                    if not args.baseline:
                        viewport = result.get("viewport_sub_scanlines_sha256")
                        if case == "website":
                            website_hash = viewport
                        elif website_hash and viewport:
                            if case in ("five", "light", "focused", "escape"):
                                result["checks"]["same_content"] = viewport == website_hash
                            if case in ("shields", "menu", "autocomplete", "settings", "downloads",
                                        "history", "bookmarks", "keyboard", "settings_keyboard"):
                                result["checks"]["popup_visible"] = viewport != website_hash
                    if (result["exit"] != 0 or "interaction_error" in result or
                            "png" not in result or not all(result.get("checks", {}).values())):
                        failed.append(name)
                    (LOG / f"{name}.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
                    print(name, json.dumps(result), flush=True)
        finally:
            server.shutdown()
    if failed:
        raise SystemExit("Failed cases: " + ", ".join(failed))


if __name__ == "__main__":
    main()
