# Helix Engine — Phase 13.0 Comprehensive 15-Scenario Benchmark Harness
# Compares Servo v0.9.0 (1P and -M true in-window tabs via WebDriver), Brave 159.1.101.67 (true in-window tabs, isolated temp profile), and Helix Phase 11.
# SAFETY: Strictly tracks spawned PID trees; NEVER touches user's existing Brave profile or processes.

param(
    [string]$ServoExe = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase12-poc\servo-v0.9.0\servo\servoshell.exe",
    [string]$HelixExe = "c:\Users\shuut\Documents\HelixEngine\target\release\helix.exe",
    [string]$BraveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
    [string]$FixturesDir = "c:\Users\shuut\Documents\HelixEngine\benchmarks\phase13-fixtures",
    [string]$OutDir = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase13.0-servo-gate",
    [int]$HttpPort = 18131
)

$ErrorActionPreference = "Continue"
$Py = "C:\Users\shuut\AppData\Local\Programs\Python\Python313\python.exe"
$Driver = "c:\Users\shuut\Documents\HelixEngine\tools\phase13_multitab_poc.py"
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

function Get-TreePids([int[]]$RootPids) {
    $all = Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId -ErrorAction SilentlyContinue
    $set = New-Object System.Collections.Generic.HashSet[int]
    $q = New-Object System.Collections.Generic.Queue[int]
    foreach ($rp in $RootPids) { if ($rp -gt 0 -and $set.Add($rp)) { $q.Enqueue($rp) } }
    while ($q.Count -gt 0) {
        $c = $q.Dequeue()
        foreach ($pr in $all) {
            if ($pr.ParentProcessId -eq $c -and $set.Add([int]$pr.ProcessId)) { $q.Enqueue([int]$pr.ProcessId) }
        }
    }
    return @($set)
}

function Stop-PidTree([int[]]$RootPids) {
    foreach ($id in (Get-TreePids $RootPids)) {
        try { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue } catch {}
    }
}

function Get-TreeStats([int[]]$RootPids) {
    $pids = Get-TreePids $RootPids
    $ws = 0.0; $priv = 0.0; $peak = 0.0; $cpu = 0.0; $thr = 0; $alive = 0
    foreach ($id in $pids) {
        $p = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($p) {
            $alive++; $ws += $p.WorkingSet64; $priv += $p.PrivateMemorySize64; $peak += $p.PeakWorkingSet64; $thr += $p.Threads.Count
            try { $cpu += $p.TotalProcessorTime.TotalMilliseconds } catch {}
        }
    }
    $gded = 0.0; $gshr = 0.0
    try {
        foreach ($s in (Get-Counter '\GPU Process Memory(*)\Dedicated Usage' -ErrorAction SilentlyContinue).CounterSamples) {
            if ($s.InstanceName -match 'pid_(\d+)_' -and ($pids -contains [int]$matches[1])) { $gded += $s.CookedValue }
        }
        foreach ($s in (Get-Counter '\GPU Process Memory(*)\Shared Usage' -ErrorAction SilentlyContinue).CounterSamples) {
            if ($s.InstanceName -match 'pid_(\d+)_' -and ($pids -contains [int]$matches[1])) { $gshr += $s.CookedValue }
        }
    } catch {}
    $os = Get-CimInstance Win32_OperatingSystem -Property FreePhysicalMemory -ErrorAction SilentlyContinue
    return [ordered]@{
        proc_count = $alive; thread_count = $thr
        ws_mb = [math]::Round($ws / 1MB, 2); private_mb = [math]::Round($priv / 1MB, 2)
        peak_ws_mb = [math]::Round($peak / 1MB, 2)
        gpu_dedicated_mb = [math]::Round($gded / 1MB, 2); gpu_shared_mb = [math]::Round($gshr / 1MB, 2)
        cpu_ms = [math]::Round($cpu, 1); os_free_ram_mb = [math]::Round($os.FreePhysicalMemory / 1KB, 1)
    }
}

function Get-StatsSummary([double[]]$Values) {
    $s = @($Values | Sort-Object); $n = $s.Count
    if ($n -eq 0) { return @{ n = 0 } }
    $med = if ($n % 2 -eq 1) { $s[[int]($n / 2)] } else { ($s[($n / 2) - 1] + $s[$n / 2]) / 2.0 }
    $p95Idx = [int][math]::Ceiling(0.95 * $n) - 1; if ($p95Idx -lt 0) { $p95Idx = 0 }
    return [ordered]@{ n = $n; samples = $s; median = [math]::Round($med, 1); p95 = [math]::Round($s[$p95Idx], 1) }
}

$srv = Start-Process -FilePath $Py -ArgumentList @("-m", "http.server", "$HttpPort", "--bind", "127.0.0.1", "--directory", $FixturesDir) -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 800
$summary = [ordered]@{ timestamp = (Get-Date).ToString("o"); http_port = $HttpPort; servo_startup = @{}; helix_startup = @{}; brave = [ordered]@{}; live_sites_servo = [ordered]@{} }

try {
    # 1. N=5 Startup (Servo 1P headless, Servo -M headless, Helix window est.)
    Write-Host "=== 1. STARTUP (N=5) ==="
    $s1Cold = 0; $s1Warm = @()
    for ($i = 0; $i -lt 6; $i++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $ServoExe -ArgumentList @("-z", "-x", "--temporary-storage", "--window-size=1280x720", "about:blank") -PassThru -NoNewWindow
        $p.WaitForExit(15000) | Out-Null; $sw.Stop()
        $ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        if ($i -eq 0) { $s1Cold = $ms } else { $s1Warm += $ms }
    }
    $summary.servo_startup = [ordered]@{ cold_ms = $s1Cold; warm = (Get-StatsSummary $s1Warm) }

    $hCold = 0; $hWarm = @()
    for ($i = 0; $i -lt 6; $i++) {
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $p = Start-Process -FilePath $HelixExe -ArgumentList @("open", "about:blank", "--backend", "gpu", "--auto-close-ms", "1200") -PassThru -WindowStyle Hidden
        $p.WaitForExit(15000) | Out-Null; $sw.Stop()
        $ms = [math]::Round($sw.Elapsed.TotalMilliseconds - 1200.0, 1); if ($ms -lt 0) { $ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1) }
        if ($i -eq 0) { $hCold = $ms } else { $hWarm += $ms }
    }
    $summary.helix_startup = [ordered]@{ cold_ms_est = $hCold; warm_est = (Get-StatsSummary $hWarm) }

    # 2. Servo true in-window 10-tab scenarios (light, js, media) for 1P + -M
    Write-Host "=== 2. SERVO TRUE IN-WINDOW SCENARIOS (light, js, media) ==="
    foreach ($sc in @("light", "js", "media")) {
        $pPort1 = 7100 + [array]::IndexOf(@("light","js","media"), $sc) * 2
        $pPortM = $pPort1 + 1
        & $Py $Driver --servo-exe $ServoExe --port $pPort1 --http-port $HttpPort --scenario $sc --out (Join-Path $OutDir "servo_1p_${sc}.json")
        & $Py $Driver --servo-exe $ServoExe --port $pPortM --http-port $HttpPort --multiprocess --scenario $sc --out (Join-Path $OutDir "servo_mp_${sc}.json")
    }

    # 3. Brave 159.1.101.67 true in-window 1/2/5/10 tabs across scenarios (isolated temp profile)
    Write-Host "=== 3. BRAVE TRUE IN-WINDOW SCENARIOS ==="
    $base = "http://127.0.0.1:$HttpPort"
    $bProf = Join-Path $OutDir "brave-temp-profile"
    $bBase = @("--user-data-dir=$bProf", "--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-networking", "--disable-extensions")
    $bScenarios = @(
        @{ key = "idle_blank"; urls = @("about:blank"); wait = 4500 },
        @{ key = "tabs_1_mixed"; urls = @("$base/index.html"); wait = 4000 },
        @{ key = "tabs_2_mixed"; urls = @("$base/index.html", "$base/light.html"); wait = 4500 },
        @{ key = "tabs_5_mixed"; urls = @("$base/index.html", "$base/light.html", "$base/js_heavy.html", "$base/media_heavy.html", "$base/index.html"); wait = 5500 },
        @{ key = "tabs_10_mixed"; urls = @("$base/index.html","$base/light.html","$base/js_heavy.html","$base/media_heavy.html","$base/index.html","$base/light.html","$base/js_heavy.html","$base/media_heavy.html","$base/index.html","$base/light.html"); wait = 7000 },
        @{ key = "tabs_10_light"; urls = (@("$base/light.html") * 10); wait = 5500 },
        @{ key = "tabs_10_js"; urls = (@("$base/js_heavy.html") * 10); wait = 7000 },
        @{ key = "tabs_10_media"; urls = (@("$base/media_heavy.html") * 10); wait = 7000 }
    )
    $summary.brave = [ordered]@{}
    foreach ($bs in $bScenarios) {
        if (Test-Path $bProf) { Remove-Item -Recurse -Force $bProf -ErrorAction SilentlyContinue }
        New-Item -ItemType Directory -Force -Path $bProf | Out-Null
        $p = Start-Process -FilePath $BraveExe -ArgumentList ($bBase + $bs.urls) -PassThru
        Start-Sleep -Milliseconds $bs.wait
        $summary.brave[$bs.key] = Get-TreeStats @($p.Id)
        Stop-PidTree @($p.Id)
        Start-Sleep -Milliseconds 1500
    }
    Remove-Item -Recurse -Force $bProf -ErrorAction SilentlyContinue

    # 4. Controlled live websites in Servo 1P (1 tab each, wait 4.5s after nav for hydration!)
    Write-Host "=== 4. LIVE WEBSITES (SERVO 1P, 4.5s hydration) ==="
    $summary.live_sites_servo = [ordered]@{}
    foreach ($site in @(
        @{ k = "google"; u = "https://www.google.com" },
        @{ k = "github"; u = "https://github.com" },
        @{ k = "facebook"; u = "https://www.facebook.com" },
        @{ k = "youtube"; u = "https://www.youtube.com" }
    )) {
        $p = Start-Process -FilePath $ServoExe -ArgumentList @("--temporary-storage", "--window-size=1280x720", $site.u) -PassThru
        Start-Sleep -Milliseconds 5000
        $summary.live_sites_servo[$site.k] = Get-TreeStats @($p.Id)
        Stop-PidTree @($p.Id)
        Start-Sleep -Milliseconds 1500
    }
} finally {
    Stop-PidTree @($srv.Id)
}

$summary | ConvertTo-Json -Depth 8 | Set-Content -Path (Join-Path $OutDir "phase13_summary.json") -Encoding UTF8
Write-Host "PHASE13_BENCH_COMPLETE"
