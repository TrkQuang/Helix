#!/usr/bin/env python3
"""
Phase 13.0 True In-Window Multi-Tab POC & WebDriver Benchmark Driver for Servo v0.9.0.
Drives ONE `servoshell.exe` window containing 1, 2, 5, and 10 real tabs via W3C WebDriver.
Tracks ONLY spawned PIDs (and child PID trees); never kills unrelated processes.
"""
import argparse
import json
import os
import subprocess
import sys
import time
import urllib.error
import urllib.request


def wd_req(port: int, method: str, path: str, body=None, timeout: float = 20.0):
    url = f"http://127.0.0.1:{port}{path}"
    data = json.dumps(body).encode("utf-8") if body is not None else None
    headers = {"Content-Type": "application/json"} if body is not None else {}
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return resp.status, json.loads(raw) if raw else {}
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        return e.code, {"error_body": raw}


def get_tree_stats(root_pid: int) -> dict:
    ps = f"""
$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, ThreadCount -ErrorAction SilentlyContinue
$set = New-Object System.Collections.Generic.HashSet[int]
$q = New-Object System.Collections.Generic.Queue[int]
if ($set.Add({root_pid})) {{ $q.Enqueue({root_pid}) }}
while ($q.Count -gt 0) {{
  $c = $q.Dequeue()
  foreach ($pr in $all) {{
    if ($pr.ParentProcessId -eq $c -and $set.Add([int]$pr.ProcessId)) {{ $q.Enqueue([int]$pr.ProcessId) }}
  }}
}}
$pids = @($set)
$ws = 0.0; $priv = 0.0; $peak = 0.0; $cpu = 0.0; $thr = 0; $alive = 0
$per = @()
foreach ($id in $pids) {{
  $p = Get-Process -Id $id -ErrorAction SilentlyContinue
  if ($p) {{
    $alive++
    $ws += $p.WorkingSet64; $priv += $p.PrivateMemorySize64; $peak += $p.PeakWorkingSet64
    $thr += $p.Threads.Count
    try {{ $cpu += $p.TotalProcessorTime.TotalMilliseconds }} catch {{}}
    $per += @{{ pid=$id; ws_mb=[math]::Round($p.WorkingSet64/1MB,2); priv_mb=[math]::Round($p.PrivateMemorySize64/1MB,2); threads=$p.Threads.Count }}
  }}
}}
$gded = 0.0; $gshr = 0.0
try {{
  foreach ($s in (Get-Counter '\\GPU Process Memory(*)\\Dedicated Usage' -ErrorAction SilentlyContinue).CounterSamples) {{
    if ($s.InstanceName -match 'pid_(\\d+)_' -and ($pids -contains [int]$matches[1])) {{ $gded += $s.CookedValue }}
  }}
  foreach ($s in (Get-Counter '\\GPU Process Memory(*)\\Shared Usage' -ErrorAction SilentlyContinue).CounterSamples) {{
    if ($s.InstanceName -match 'pid_(\\d+)_' -and ($pids -contains [int]$matches[1])) {{ $gshr += $s.CookedValue }}
  }}
}} catch {{}}
$os = Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory -ErrorAction SilentlyContinue
@{{
  proc_count = $alive
  thread_count = $thr
  ws_mb = [math]::Round($ws/1MB,2)
  private_mb = [math]::Round($priv/1MB,2)
  peak_ws_mb = [math]::Round($peak/1MB,2)
  gpu_dedicated_mb = [math]::Round($gded/1MB,2)
  gpu_shared_mb = [math]::Round($gshr/1MB,2)
  cpu_ms = [math]::Round($cpu,1)
  os_free_ram_mb = [math]::Round($os.FreePhysicalMemory/1KB,1)
  per_process = $per
}} | ConvertTo-Json -Depth 4 -Compress
"""
    out = subprocess.check_output(
        ["powershell", "-NoProfile", "-Command", ps],
        text=True,
        stderr=subprocess.DEVNULL,
    ).strip()
    return json.loads(out) if out else {}


def kill_tree(root_pid: int):
    ps = f"""
$all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId -ErrorAction SilentlyContinue
$set = New-Object System.Collections.Generic.HashSet[int]
$q = New-Object System.Collections.Generic.Queue[int]
if ($set.Add({root_pid})) {{ $q.Enqueue({root_pid}) }}
while ($q.Count -gt 0) {{
  $c = $q.Dequeue()
  foreach ($pr in $all) {{
    if ($pr.ParentProcessId -eq $c -and $set.Add([int]$pr.ProcessId)) {{ $q.Enqueue([int]$pr.ProcessId) }}
  }}
}}
foreach ($id in $set) {{ Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }}
"""
    subprocess.run(["powershell", "-NoProfile", "-Command", ps], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def wait_webdriver(port: int, timeout: float = 15.0) -> bool:
    t0 = time.monotonic()
    while time.monotonic() - t0 < timeout:
        try:
            st, _ = wd_req(port, "GET", "/status", timeout=2.0)
            if st == 200:
                return True
        except Exception:
            pass
        time.sleep(0.2)
    return False


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--servo-exe", required=True)
    ap.add_argument("--port", type=int, default=7007)
    ap.add_argument("--http-port", type=int, default=18130)
    ap.add_argument("--multiprocess", action="store_true")
    ap.add_argument("--scenario", choices=["mixed", "light", "js", "media"], default="mixed")
    ap.add_argument("--out", required=True)
    args = ap.parse_args()

    base = f"http://127.0.0.1:{args.http_port}"
    url_sets = {
        "mixed": [f"{base}/index.html", f"{base}/light.html", f"{base}/js_heavy.html", f"{base}/media_heavy.html"],
        "light": [f"{base}/light.html"],
        "js": [f"{base}/js_heavy.html"],
        "media": [f"{base}/media_heavy.html"],
    }
    urls = url_sets[args.scenario]

    cmd = [
        args.servo_exe,
        f"--webdriver={args.port}",
        "--temporary-storage",
        "--window-size=1280x720",
        "about:blank",
    ]
    if args.multiprocess:
        cmd.insert(1, "-M")

    report = {
        "multiprocess": args.multiprocess,
        "scenario": args.scenario,
        "command": cmd,
        "errors": [],
        "stages": {},
        "tab_switch_ms": [],
        "js_result": None,
        "scroll_cpu_delta_ms": None,
    }

    t_start = time.monotonic()
    proc = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    try:
        ready = wait_webdriver(args.port, 15.0)
        report["webdriver_ready_ms"] = round((time.monotonic() - t_start) * 1000, 1)
        if not ready:
            report["errors"].append("WebDriver did not become ready in 15s")
            return

        st, sess = wd_req(args.port, "POST", "/session", {"capabilities": {}})
        if st != 200 or "value" not in sess or "sessionId" not in sess["value"]:
            report["errors"].append(f"POST /session failed: {st} {sess}")
            return
        sid = sess["value"]["sessionId"]
        time.sleep(1.5)
        report["stages"]["idle_blank"] = get_tree_stats(proc.pid)

        _, hres = wd_req(args.port, "GET", f"/session/{sid}/window/handles")
        handles = list(hres.get("value", []))
        if not handles:
            report["errors"].append("No initial window handle")
            return

        def nav_and_wait(url: str):
            t0 = time.monotonic()
            st_n, rn = wd_req(args.port, "POST", f"/session/{sid}/url", {"url": url}, timeout=25.0)
            if st_n != 200:
                report["errors"].append(f"nav {url} failed: {st_n} {rn}")
            return round((time.monotonic() - t0) * 1000, 1)

        def open_tab(url: str):
            st_t, rt = wd_req(args.port, "POST", f"/session/{sid}/window/new", {"type": "tab"}, timeout=15.0)
            if st_t != 200 or "value" not in rt or "handle" not in rt["value"]:
                report["errors"].append(f"window/new failed at tab #{len(handles)+1}: {st_t} {rt}")
                return False
            nh = rt["value"]["handle"]
            handles.append(nh)
            wd_req(args.port, "POST", f"/session/{sid}/window", {"handle": nh})
            nav_and_wait(url)
            return True

        # Tab 1
        nav_ms_1 = nav_and_wait(urls[0])
        time.sleep(1.2)
        report["nav_tab1_ms"] = nav_ms_1
        report["stages"]["tabs_1"] = get_tree_stats(proc.pid)

        if args.scenario == "js":
            _, jr = wd_req(args.port, "POST", f"/session/{sid}/execute/sync", {"script": "return window.__JS_RESULT || document.getElementById('out').textContent;", "args": []})
            report["js_result"] = jr.get("value")

        # Tabs 2..10 inside the SAME window
        for idx in range(2, 11):
            st_free = report["stages"].get(f"tabs_{idx-1}", {}).get("os_free_ram_mb", 9999)
            if st_free < 300:
                report["errors"].append(f"ABORTED before tab {idx}: OS free RAM {st_free} MB < 300 MB")
                break
            u = urls[(idx - 1) % len(urls)]
            if not open_tab(u):
                break
            if idx in (2, 5, 10):
                time.sleep(2.0 if idx < 10 else 3.0)
                report["stages"][f"tabs_{idx}"] = get_tree_stats(proc.pid)

        # Verify distinct titles across open tabs
        titles = []
        switch_ms = []
        for h in handles[: min(len(handles), 10)]:
            ts0 = time.monotonic()
            wd_req(args.port, "POST", f"/session/{sid}/window", {"handle": h})
            switch_ms.append(round((time.monotonic() - ts0) * 1000, 2))
            _, tr = wd_req(args.port, "GET", f"/session/{sid}/title")
            titles.append(tr.get("value"))
        report["tab_handles_count"] = len(handles)
        report["tab_titles_sample"] = titles[:5]
        report["tab_switch_ms"] = switch_ms

        # Active scrolling on tab 1 (3s programmatic scroll)
        if args.scenario == "mixed":
            wd_req(args.port, "POST", f"/session/{sid}/window", {"handle": handles[0]})
            before = get_tree_stats(proc.pid)
            for step in range(15):
                wd_req(args.port, "POST", f"/session/{sid}/execute/sync", {"script": f"window.scrollTo(0, {step * 250}); return window.scrollY;", "args": []})
                time.sleep(0.15)
            after = get_tree_stats(proc.pid)
            report["scroll_cpu_delta_ms"] = round(after.get("cpu_ms", 0) - before.get("cpu_ms", 0), 1)
            report["scroll_after"] = after

        # Close tabs 10 -> 1
        while len(handles) > 1:
            h_close = handles.pop()
            wd_req(args.port, "POST", f"/session/{sid}/window", {"handle": h_close})
            wd_req(args.port, "DELETE", f"/session/{sid}/window")
        wd_req(args.port, "POST", f"/session/{sid}/window", {"handle": handles[0]})
        time.sleep(1.0)
        report["stages"]["after_close_to_1_immediate"] = get_tree_stats(proc.pid)
        time.sleep(5.0)
        report["stages"]["after_close_to_1_settle5s"] = get_tree_stats(proc.pid)

        # Clean WebDriver session shutdown
        wd_req(args.port, "DELETE", f"/session/{sid}")
        time.sleep(1.0)
    finally:
        kill_tree(proc.pid)
        time.sleep(1.5)
        try:
            ps_free = "[math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory/1KB,1)"
            report["os_free_ram_after_exit_mb"] = float(
                subprocess.check_output(["powershell", "-NoProfile", "-Command", ps_free], text=True).strip()
            )
        except Exception:
            pass
        os.makedirs(os.path.dirname(args.out), exist_ok=True)
        with open(args.out, "w", encoding="utf-8") as f:
            json.dump(report, f, indent=2)
        print(f"DONE scenario={args.scenario} mp={args.multiprocess} tabs={report.get('tab_handles_count')} errs={len(report['errors'])} -> {args.out}")


if __name__ == "__main__":
    main()
