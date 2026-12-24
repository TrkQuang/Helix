# Helix Engine — Phase 12 Reproducible Benchmark Harness (Windows 11)
# Measures Helix (Phase 11 release), Servo v0.9.0 (servoshell.exe), and Brave (temp profile)
# SAFETY: Strictly tracks spawned PIDs via parent-PID tree; NEVER runs global Stop-Process -Name brave.

param(
    [string]$HelixExe = "c:\Users\shuut\Documents\HelixEngine\target\release\helix.exe",
    [string]$ServoExe = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase12-poc\servo-v0.9.0\servo\servoshell.exe",
    [string]$BraveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
    [string]$FixturesDir = "c:\Users\shuut\Documents\HelixEngine\benchmarks\phase12-fixtures",
    [string]$ScratchDir = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase12-poc\bench-tmp",
    [string]$OutputJson = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase12-poc\bench_results.json",
    [int]$Port = 18125,
    [int]$Runs = 3
)

$ErrorActionPreference = "Continue"
New-Item -ItemType Directory -Force -Path $ScratchDir | Out-Null

function Get-TreePids([int[]]$RootPids) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId -ErrorAction SilentlyContinue
    $set = New-Object System.Collections.Generic.HashSet[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    foreach ($rp in $RootPids) {
        if ($rp -gt 0 -and $set.Add($rp)) { $queue.Enqueue($rp) }
    }
    while ($queue.Count -gt 0) {
        $cur = $queue.Dequeue()
        foreach ($proc in $all) {
            if ($proc.ParentProcessId -eq $cur) {
                $cpid = [int]$proc.ProcessId
                if ($set.Add($cpid)) { $queue.Enqueue($cpid) }
            }
        }
    }
    return @($set)
}

function Stop-PidTree([int[]]$RootPids) {
    $pids = Get-TreePids $RootPids
    foreach ($id in $pids) {
        try { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } catch {}
    }
}

function Get-GpuDedicatedMb([int[]]$Pids) {
    if (-not $Pids -or $Pids.Count -eq 0) { return 0.0 }
    $total = 0.0
    try {
        $samples = (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction SilentlyContinue).CounterSamples
        foreach ($s in $samples) {
            if ($s.InstanceName -match 'pid_(\d+)_') {
                $spid = [int]$matches[1]
                if ($Pids -contains $spid) { $total += [double]$s.CookedValue }
            }
        }
    } catch {}
    return [math]::Round($total / 1MB, 2)
}

function Get-TreeStats([int[]]$RootPids) {
    $pids = Get-TreePids $RootPids
    $ws = 0.0; $priv = 0.0; $cpu = 0.0; $alive = 0
    foreach ($id in $pids) {
        $p = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($p) {
            $alive++
            $ws += [double]$p.WorkingSet64
            $priv += [double]$p.PrivateMemorySize64
            try { $cpu += [double]$p.TotalProcessorTime.TotalMilliseconds } catch {}
        }
    }
    $gpuMb = Get-GpuDedicatedMb $pids
    $os = Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory, TotalVisibleMemorySize -ErrorAction SilentlyContinue
    $freeMb = if ($os) { [math]::Round($os.FreePhysicalMemory / 1KB, 1) } else { 0.0 }
    return [ordered]@{
        proc_count = $alive
        pids = $pids
        ws_mb = [math]::Round($ws / 1MB, 2)
        private_mb = [math]::Round($priv / 1MB, 2)
        cpu_ms = [math]::Round($cpu, 1)
        gpu_dedicated_mb = $gpuMb
        os_free_ram_mb = $freeMb
    }
}

function Get-Median([double[]]$Values) {
    if (-not $Values -or $Values.Count -eq 0) { return $null }
    $s = @($Values | Sort-Object)
    $n = $s.Count
    if ($n % 2 -eq 1) { return [math]::Round($s[[int]($n / 2)], 2) }
    return [math]::Round(($s[($n / 2) - 1] + $s[$n / 2]) / 2.0, 2)
}

function Get-P95([double[]]$Values) {
    if (-not $Values -or $Values.Count -eq 0) { return $null }
    $s = @($Values | Sort-Object)
    $idx = [int][math]::Ceiling(0.95 * $s.Count) - 1
    if ($idx -lt 0) { $idx = 0 }
    if ($idx -ge $s.Count) { $idx = $s.Count - 1 }
    return [math]::Round($s[$idx], 2)
}

$py = Start-Process -FilePath "C:\Users\shuut\AppData\Local\Programs\Python\Python313\python.exe" `
    -ArgumentList @("-m", "http.server", "$Port", "--bind", "127.0.0.1", "--directory", $FixturesDir) `
    -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 900

$results = [ordered]@{
    timestamp = (Get-Date).ToString("o")
    runs_per_sample = $Runs
    port = $Port
    os_before = Get-CimInstance Win32_OperatingSystem | Select-Object Caption, Version, BuildNumber, @{N='TotalMB';E={[math]::Round($_.TotalVisibleMemorySize/1KB,1)}}, @{N='FreeMB';E={[math]::Round($_.FreePhysicalMemory/1KB,1)}}
    browsers = [ordered]@{}
}

$localIndex = "http://127.0.0.1:$Port/index.html"
$localJs = "http://127.0.0.1:$Port/js_heavy.html"
$localMedia = "http://127.0.0.1:$Port/media_heavy.html"

try {
    # --- 1. HELIX (Phase 11 release) ---
    Write-Host "=== BENCHMARKING HELIX ==="
    $helixData = [ordered]@{}

    # Startup + idle window (auto-close headless-like timed window)
    $cold = $null; $warm = @()
    for ($i = 0; $i -lt $Runs; $i++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $HelixExe -ArgumentList @("open", "about:blank", "--backend", "gpu", "--auto-close-ms", "1500") -PassThru -WindowStyle Hidden
        $p.WaitForExit(15000) | Out-Null
        $sw.Stop()
        $ms = [math]::Round($sw.Elapsed.TotalMilliseconds - 1500.0, 1)
        if ($ms -lt 0) { $ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1) }
        if ($i -eq 0) { $cold = $ms } else { $warm += $ms }
    }
    $helixData.startup_cold_ms_est = $cold
    $helixData.startup_warm_ms_est_samples = $warm
    $helixData.startup_warm_ms_median = Get-Median $warm

    # Idle memory (open about:blank, hold 4s, measure)
    $p = Start-Process -FilePath $HelixExe -ArgumentList @("open", "about:blank", "--backend", "gpu", "--auto-close-ms", "6000") -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 3500
    $helixData.idle_about_blank = Get-TreeStats @($p.Id)
    $p.WaitForExit(10000) | Out-Null

    # 1 tab local index.html + JS CPU
    $p = Start-Process -FilePath $HelixExe -ArgumentList @("open", $localIndex, "--backend", "gpu", "--auto-close-ms", "7000") -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 3500
    $helixData.one_tab_local_index = Get-TreeStats @($p.Id)
    $p.WaitForExit(12000) | Out-Null

    # js_heavy navigation & CPU
    $p = Start-Process -FilePath $HelixExe -ArgumentList @("open", $localJs, "--backend", "gpu", "--auto-close-ms", "6000") -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 3000
    $helixData.js_heavy_window = Get-TreeStats @($p.Id)
    $p.WaitForExit(12000) | Out-Null

    # media_heavy window
    $p = Start-Process -FilePath $HelixExe -ArgumentList @("open", $localMedia, "--backend", "gpu", "--auto-close-ms", "6000") -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 3000
    $helixData.media_heavy_window = Get-TreeStats @($p.Id)
    $p.WaitForExit(12000) | Out-Null

    # Live navigation timings (headless CLI)
    $helixNav = [ordered]@{}
    foreach ($u in @($localIndex, $localJs, $localMedia, "https://github.com", "https://www.google.com", "https://www.youtube.com", "https://www.facebook.com")) {
        $times = @()
        for ($i = 0; $i -lt 2; $i++) {
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            & $HelixExe navigate $u 2>&1 | Out-Null
            $sw.Stop()
            $times += [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        }
        $helixNav[$u] = [ordered]@{ samples_ms = $times; median_ms = (Get-Median $times) }
    }
    $helixData.navigation_cli_ms = $helixNav

    # 5 and 10 isolated instances (since helix open accepts 1 URL per window CLI)
    foreach ($n in @(5, 10)) {
        $freeNow = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB
        if ($n -eq 10 -and $freeNow -lt 450) {
            $helixData["multi_window_$n"] = @{ skipped = "free_ram_below_450mb"; free_ram_mb = [math]::Round($freeNow, 1) }
            continue
        }
        $procs = @()
        for ($k = 0; $k -lt $n; $k++) {
            $url = switch ($k % 3) { 0 { $localIndex } 1 { $localMedia } default { $localJs } }
            $procs += Start-Process -FilePath $HelixExe -ArgumentList @("open", $url, "--backend", "gpu", "--auto-close-ms", "15000") -PassThru -WindowStyle Hidden
            Start-Sleep -Milliseconds 350
        }
        Start-Sleep -Milliseconds 3000
        $helixData["multi_window_$n"] = Get-TreeStats ($procs | ForEach-Object { $_.Id })
        Stop-PidTree ($procs | ForEach-Object { $_.Id })
        Start-Sleep -Milliseconds 1500
        $helixData["multi_window_${n}_os_free_after_close_mb"] = [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB, 1)
    }
    $results.browsers.helix = $helixData

    # --- 2. SERVO v0.9.0 ---
    Write-Host "=== BENCHMARKING SERVO v0.9.0 ==="
    $servoData = [ordered]@{}

    # Startup (headless -z -x about:blank)
    $sCold = $null; $sWarm = @()
    for ($i = 0; $i -lt $Runs; $i++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $ServoExe -ArgumentList @("-z", "-x", "--temporary-storage", "--window-size=1280x720", "about:blank") -PassThru -NoNewWindow
        $p.WaitForExit(15000) | Out-Null
        $sw.Stop()
        $ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        if ($i -eq 0) { $sCold = $ms } else { $sWarm += $ms }
    }
    $servoData.startup_headless_cold_ms = $sCold
    $servoData.startup_headless_warm_samples_ms = $sWarm
    $servoData.startup_headless_warm_median_ms = Get-Median $sWarm

    # Idle single-process (windowed about:blank)
    $p = Start-Process -FilePath $ServoExe -ArgumentList @("--temporary-storage", "--window-size=1280x720", "about:blank") -PassThru
    Start-Sleep -Milliseconds 4000
    $servoData.idle_single_process = Get-TreeStats @($p.Id)
    Stop-PidTree @($p.Id)
    Start-Sleep -Milliseconds 1200

    # Idle multiprocess (-M)
    $p = Start-Process -FilePath $ServoExe -ArgumentList @("-M", "--temporary-storage", "--window-size=1280x720", "about:blank") -PassThru
    Start-Sleep -Milliseconds 4500
    $servoData.idle_multiprocess = Get-TreeStats @($p.Id)
    Stop-PidTree @($p.Id)
    Start-Sleep -Milliseconds 1200

    # 1 tab local pages (single-process default & js_heavy CPU)
    foreach ($pair in @(
        @{ key = "one_tab_local_index"; url = $localIndex },
        @{ key = "js_heavy_window"; url = $localJs },
        @{ key = "media_heavy_window"; url = $localMedia }
    )) {
        $p = Start-Process -FilePath $ServoExe -ArgumentList @("--temporary-storage", "--window-size=1280x720", $pair.url) -PassThru
        Start-Sleep -Milliseconds 4000
        $servoData[$pair.key] = Get-TreeStats @($p.Id)
        Stop-PidTree @($p.Id)
        Start-Sleep -Milliseconds 1200
    }

    # Live site memory & load times (headless -z -x -o)
    $servoNav = [ordered]@{}
    foreach ($u in @($localIndex, $localJs, $localMedia, "https://github.com", "https://www.google.com", "https://www.youtube.com", "https://www.facebook.com")) {
        $times = @()
        for ($i = 0; $i -lt 2; $i++) {
            $png = Join-Path $ScratchDir "servo_tmp.png"
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $p = Start-Process -FilePath $ServoExe -ArgumentList @("-z", "-x", "--temporary-storage", "--window-size=1280x720", "-o", $png, $u) -PassThru -NoNewWindow
            $done = $p.WaitForExit(20000)
            $sw.Stop()
            if (-not $done) { Stop-PidTree @($p.Id) }
            $times += [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        }
        $servoNav[$u] = [ordered]@{ samples_ms = $times; median_ms = (Get-Median $times) }
    }
    $servoData.navigation_headless_ms = $servoNav

    # 5 and 10 windows (single-process Servo shell takes 1 URL per launch)
    foreach ($n in @(5, 10)) {
        $freeNow = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB
        if ($n -eq 10 -and $freeNow -lt 600) {
            $servoData["multi_window_$n"] = @{ skipped = "free_ram_below_600mb"; free_ram_mb = [math]::Round($freeNow, 1) }
            continue
        }
        $procs = @()
        for ($k = 0; $k -lt $n; $k++) {
            $url = switch ($k % 3) { 0 { $localIndex } 1 { $localMedia } default { $localJs } }
            $procs += Start-Process -FilePath $ServoExe -ArgumentList @("--temporary-storage", "--window-size=1280x720", $url) -PassThru
            Start-Sleep -Milliseconds 400
        }
        Start-Sleep -Milliseconds 3500
        $servoData["multi_window_$n"] = Get-TreeStats ($procs | ForEach-Object { $_.Id })
        Stop-PidTree ($procs | ForEach-Object { $_.Id })
        Start-Sleep -Milliseconds 2000
        $servoData["multi_window_${n}_os_free_after_close_mb"] = [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB, 1)
    }
    $results.browsers.servo = $servoData

    # --- 3. BRAVE (isolated temp user-data-dir; NEVER touches user profile or PIDs) ---
    if (Test-Path $BraveExe) {
        Write-Host "=== BENCHMARKING BRAVE ==="
        $braveData = [ordered]@{}
        $braveProfile = Join-Path $ScratchDir "brave-temp-profile"
        if (Test-Path $braveProfile) { Remove-Item -Recurse -Force $braveProfile -ErrorAction SilentlyContinue }
        New-Item -ItemType Directory -Force -Path $braveProfile | Out-Null
        $baseArgs = @("--user-data-dir=$braveProfile", "--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-networking")

        # Idle about:blank
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $BraveExe -ArgumentList ($baseArgs + @("about:blank")) -PassThru
        Start-Sleep -Milliseconds 5000
        $sw.Stop()
        $braveData.idle_about_blank = Get-TreeStats @($p.Id)
        $braveData.idle_wait_elapsed_ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        Stop-PidTree @($p.Id)
        Start-Sleep -Milliseconds 1500

        # 1 tab local index.html
        $p = Start-Process -FilePath $BraveExe -ArgumentList ($baseArgs + @($localIndex)) -PassThru
        Start-Sleep -Milliseconds 4500
        $braveData.one_tab_local_index = Get-TreeStats @($p.Id)
        Stop-PidTree @($p.Id)
        Start-Sleep -Milliseconds 1500

        # js_heavy & media_heavy
        foreach ($pair in @(
            @{ key = "js_heavy_tab"; url = $localJs },
            @{ key = "media_heavy_tab"; url = $localMedia }
        )) {
            $p = Start-Process -FilePath $BraveExe -ArgumentList ($baseArgs + @($pair.url)) -PassThru
            Start-Sleep -Milliseconds 4500
            $braveData[$pair.key] = Get-TreeStats @($p.Id)
            Stop-PidTree @($p.Id)
            Start-Sleep -Milliseconds 1500
        }

        # 5 tabs in 1 window
        $urls5 = @($localIndex, $localJs, $localMedia, $localIndex, $localMedia)
        $p = Start-Process -FilePath $BraveExe -ArgumentList ($baseArgs + $urls5) -PassThru
        Start-Sleep -Milliseconds 6000
        $braveData.five_tabs = Get-TreeStats @($p.Id)
        Stop-PidTree @($p.Id)
        Start-Sleep -Milliseconds 2000

        # 10 tabs in 1 window (guard free RAM)
        $freeNow = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB
        if ($freeNow -ge 700) {
            $urls10 = @($localIndex, $localJs, $localMedia, $localIndex, $localMedia, $localJs, $localIndex, $localMedia, $localJs, $localIndex)
            $p = Start-Process -FilePath $BraveExe -ArgumentList ($baseArgs + $urls10) -PassThru
            Start-Sleep -Milliseconds 7000
            $braveData.ten_tabs = Get-TreeStats @($p.Id)
            Stop-PidTree @($p.Id)
            Start-Sleep -Milliseconds 2000
            $braveData.ten_tabs_os_free_after_close_mb = [math]::Round((Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory / 1KB, 1)
        } else {
            $braveData.ten_tabs = @{ skipped = "free_ram_below_700mb"; free_ram_mb = [math]::Round($freeNow, 1) }
        }

        # Brave headless screenshot timing on local fixtures
        $braveNav = [ordered]@{}
        foreach ($u in @($localIndex, $localJs, $localMedia)) {
            $png = Join-Path $ScratchDir "brave_tmp.png"
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $bp = Start-Process -FilePath $BraveExe -ArgumentList ($baseArgs + @("--headless=new", "--window-size=1280,720", "--screenshot=$png", $u)) -PassThru -WindowStyle Hidden
            $done = $bp.WaitForExit(20000)
            $sw.Stop()
            if (-not $done) { Stop-PidTree @($bp.Id) }
            $braveNav[$u] = [ordered]@{ ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1); done = $done }
        }
        $braveData.headless_load_ms = $braveNav

        # Cleanup temp Brave profile
        Remove-Item -Recurse -Force $braveProfile -ErrorAction SilentlyContinue
        $results.browsers.brave = $braveData
    }
} finally {
    Stop-PidTree @($py.Id)
}

$results.os_after = Get-CimInstance Win32_OperatingSystem | Select-Object @{N='FreeMB';E={[math]::Round($_.FreePhysicalMemory/1KB,1)}}
$results | ConvertTo-Json -Depth 8 | Set-Content -Path $OutputJson -Encoding UTF8
Write-Host "BENCHMARK_COMPLETE -> $OutputJson"
