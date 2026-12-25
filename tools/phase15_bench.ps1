# Phase 15 — Release Media/Memory Benchmark, 3-Minute Soak & Fair GUI-vs-GUI Brave Comparison
# USER SCOPE: 3-minute media soak (--seek-loop-secs 180) and 3-minute idle memory recovery check.
# SAFETY: NEVER touch, enumerate-kill, or close the user's personal Brave browser!
#         Strictly launch Brave with a fresh temporary --user-data-dir and kill ONLY via PID.
param(
    [int]$SoakSecs = 180,
    [int]$IdleRecoverySecs = 180,
    [switch]$SkipMediaBench,
    [switch]$SkipSoak,
    [switch]$SkipMemBench,
    [switch]$SkipGuiComparison,
    [switch]$SkipBrave,
    [switch]$SkipIdleRecovery
)

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$relDir = Join-Path $repo "crates\helix-servo-shell\target\release"
$helixExe = Join-Path $relDir "helix-servo.exe"
$mediaBenchExe = Join-Path $relDir "media_benchmark.exe"
$memBenchExe = Join-Path $relDir "memory_benchmark.exe"
$outDir = Join-Path $repo "docs\phase-15\data"
$memOutDir = Join-Path $outDir "mem_bench"
$shotDir = Join-Path $repo "docs\phase-15\screenshots"

New-Item -ItemType Directory -Force -Path $outDir | Out-Null
New-Item -ItemType Directory -Force -Path $memOutDir | Out-Null
New-Item -ItemType Directory -Force -Path $shotDir | Out-Null

foreach ($req in @($helixExe, $mediaBenchExe, $memBenchExe)) {
    if (-not (Test-Path $req)) {
        Write-Error "Missing Release binary: $req"
        exit 1
    }
}

$httpDir = Join-Path $env:TEMP ("helix-p15-http-" + $PID)
$pyProc = $null

function Get-FullTree([int]$rootPid) {
    $all = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue |
        Select-Object ProcessId, ParentProcessId, Name, CommandLine, PrivatePageCount, WorkingSetSize, ThreadCount, HandleCount
    $map = @{}
    foreach ($p in $all) {
        $ppid = [int]$p.ParentProcessId
        if (-not $map.ContainsKey($ppid)) { $map[$ppid] = @() }
        $map[$ppid] += [int]$p.ProcessId
    }
    $q = New-Object System.Collections.Queue
    $seen = New-Object System.Collections.Generic.HashSet[int]
    $q.Enqueue($rootPid)
    $null = $seen.Add($rootPid)
    while ($q.Count -gt 0) {
        $cur = [int]$q.Dequeue()
        if ($map.ContainsKey($cur)) {
            foreach ($c in $map[$cur]) {
                if ($seen.Add([int]$c)) { $q.Enqueue([int]$c) }
            }
        }
    }
    $procs = @($all | Where-Object { $seen.Contains([int]$_.ProcessId) })
    if ($procs.Count -eq 0) {
        return "procs=0 priv=0.00MB ws=0.00MB threads=0 handles=0 []"
    }
    $priv = ($procs | Measure-Object -Property PrivatePageCount -Sum).Sum
    $ws = ($procs | Measure-Object -Property WorkingSetSize -Sum).Sum
    $thr = ($procs | Measure-Object -Property ThreadCount -Sum).Sum
    $hnd = ($procs | Measure-Object -Property HandleCount -Sum).Sum
    $details = ($procs | ForEach-Object {
        $role = if ($_.CommandLine -match '--media-process') { 'media' }
                elseif ($_.CommandLine -match '--content-process') { 'renderer' }
                elseif ($_.CommandLine -match '--type=gpu') { 'gpu' }
                elseif ($_.CommandLine -match '--type=renderer') { 'renderer' }
                elseif ($_.CommandLine -match '--type=utility') { 'utility' }
                elseif ($_.CommandLine -match '--type=') { 'child' }
                else { 'browser' }
        "$role(pid=$($_.ProcessId)):priv=$([math]::Round($_.PrivatePageCount/1MB,1))MB,ws=$([math]::Round($_.WorkingSetSize/1MB,1))MB"
    }) -join '; '
    return "procs=$($procs.Count) priv=$([math]::Round($priv/1MB,2))MB ws=$([math]::Round($ws/1MB,2))MB threads=$([int]$thr) handles=$([int]$hnd) [$details]"
}

function Run-HelixGuiCase([string]$label, [string[]]$argsList, [int]$sampleAfterSec, [int]$waitTimeoutSec, [System.Text.StringBuilder]$treeSb, [System.Text.StringBuilder]$statsSb) {
    $stdoutFile = Join-Path $env:TEMP ("helix-p15-" + $label + "-" + $PID + ".out")
    $stderrFile = Join-Path $env:TEMP ("helix-p15-" + $label + "-" + $PID + ".err")
    Remove-Item -Force -ErrorAction SilentlyContinue $stdoutFile, $stderrFile
    $p = $null
    try {
        $p = Start-Process -FilePath $helixExe -ArgumentList $argsList -PassThru -RedirectStandardOutput $stdoutFile -RedirectStandardError $stderrFile
        Start-Sleep -Seconds $sampleAfterSec
        [void]$treeSb.AppendLine("${label}: $(Get-FullTree $p.Id)")
        Wait-Process -Id $p.Id -Timeout $waitTimeoutSec -ErrorAction SilentlyContinue
        if (-not $p.HasExited) {
            & taskkill /PID $p.Id /T /F 2>$null | Out-Null
        }
        Start-Sleep -Seconds 1
        [void]$statsSb.AppendLine("--- $label (exit=$($p.ExitCode)) ---")
        if (Test-Path $stdoutFile) {
            $outTxt = Get-Content $stdoutFile -Raw -ErrorAction SilentlyContinue
            if ($outTxt) { [void]$statsSb.AppendLine($outTxt) }
        }
        if (Test-Path $stderrFile) {
            $errTxt = Get-Content $stderrFile -Raw -ErrorAction SilentlyContinue
            if ($errTxt) { [void]$statsSb.AppendLine("[stderr] $errTxt") }
        }
    } finally {
        if ($p -and -not $p.HasExited) {
            & taskkill /PID $p.Id /T /F 2>$null | Out-Null
        }
        Remove-Item -Force -ErrorAction SilentlyContinue $stdoutFile, $stderrFile
    }
}

function Run-HelixIdleCurve([string]$label, [string[]]$argsList, [int]$durationSec, [System.Text.StringBuilder]$treeSb, [System.Text.StringBuilder]$statsSb) {
    $stdoutFile = Join-Path $env:TEMP ("helix-p15-" + $label + "-" + $PID + ".out")
    $stderrFile = Join-Path $env:TEMP ("helix-p15-" + $label + "-" + $PID + ".err")
    Remove-Item -Force -ErrorAction SilentlyContinue $stdoutFile, $stderrFile
    $p = $null
    try {
        $p = Start-Process -FilePath $helixExe -ArgumentList $argsList -PassThru -RedirectStandardOutput $stdoutFile -RedirectStandardError $stderrFile
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $nextS = 5
        while ($sw.Elapsed.TotalSeconds -lt $durationSec -and -not $p.HasExited) {
            if ($sw.Elapsed.TotalSeconds -ge $nextS) {
                $t = [int][math]::Round($sw.Elapsed.TotalSeconds)
                [void]$treeSb.AppendLine("${label}@${t}s: $(Get-FullTree $p.Id)")
                $nextS = if ($nextS -eq 5) { 30 } else { $nextS + 30 }
            }
            Start-Sleep -Milliseconds 500
        }
        if (-not $p.HasExited) {
            $t = [int][math]::Round($sw.Elapsed.TotalSeconds)
            [void]$treeSb.AppendLine("${label}@${t}s: $(Get-FullTree $p.Id)")
            Wait-Process -Id $p.Id -Timeout 12 -ErrorAction SilentlyContinue
        }
        if (-not $p.HasExited) {
            & taskkill /PID $p.Id /T /F 2>$null | Out-Null
        }
        Start-Sleep -Seconds 1
        [void]$statsSb.AppendLine("--- $label (exit=$($p.ExitCode)) ---")
        if (Test-Path $stdoutFile) {
            $outTxt = Get-Content $stdoutFile -Raw -ErrorAction SilentlyContinue
            if ($outTxt) { [void]$statsSb.AppendLine($outTxt) }
        }
        if (Test-Path $stderrFile) {
            $errTxt = Get-Content $stderrFile -Raw -ErrorAction SilentlyContinue
            if ($errTxt) { [void]$statsSb.AppendLine("[stderr] $errTxt") }
        }
    } finally {
        if ($p -and -not $p.HasExited) {
            & taskkill /PID $p.Id /T /F 2>$null | Out-Null
        }
        Remove-Item -Force -ErrorAction SilentlyContinue $stdoutFile, $stderrFile
    }
}

function Run-BraveGuiCase([string]$braveExe, [string]$label, [string[]]$urls, [int]$sampleAfterSec, [System.Text.StringBuilder]$treeSb) {
    $prof = Join-Path $env:TEMP ("helix-p15-brave-" + $label.ToLower() + "-" + $PID)
    if (Test-Path $prof) { Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $prof | Out-Null
    $bp = $null
    try {
        $bargs = @(
            "--user-data-dir=$prof",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--autoplay-policy=no-user-gesture-required",
            "--window-size=1280,760"
        ) + $urls
        $bp = Start-Process -FilePath $braveExe -ArgumentList $bargs -PassThru
        Start-Sleep -Seconds $sampleAfterSec
        [void]$treeSb.AppendLine("${label}: $(Get-FullTree $bp.Id)")
    } finally {
        if ($bp -and -not $bp.HasExited) {
            & taskkill /PID $bp.Id /T /F 2>$null | Out-Null
        }
        Start-Sleep -Seconds 2
        Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue
    }
}

function Run-BraveIdleCurve([string]$braveExe, [string]$label, [string[]]$urls, [int]$durationSec, [System.Text.StringBuilder]$treeSb) {
    $prof = Join-Path $env:TEMP ("helix-p15-brave-" + $label.ToLower() + "-" + $PID)
    if (Test-Path $prof) { Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $prof | Out-Null
    $bp = $null
    try {
        $bargs = @(
            "--user-data-dir=$prof",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--autoplay-policy=no-user-gesture-required",
            "--window-size=1280,760"
        ) + $urls
        $bp = Start-Process -FilePath $braveExe -ArgumentList $bargs -PassThru
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $nextS = 5
        while ($sw.Elapsed.TotalSeconds -lt $durationSec -and -not $bp.HasExited) {
            if ($sw.Elapsed.TotalSeconds -ge $nextS) {
                $t = [int][math]::Round($sw.Elapsed.TotalSeconds)
                [void]$treeSb.AppendLine("${label}@${t}s: $(Get-FullTree $bp.Id)")
                $nextS = if ($nextS -eq 5) { 30 } else { $nextS + 30 }
            }
            Start-Sleep -Milliseconds 500
        }
        if (-not $bp.HasExited) {
            $t = [int][math]::Round($sw.Elapsed.TotalSeconds)
            [void]$treeSb.AppendLine("${label}@${t}s: $(Get-FullTree $bp.Id)")
        }
    } finally {
        if ($bp -and -not $bp.HasExited) {
            & taskkill /PID $bp.Id /T /F 2>$null | Out-Null
        }
        Start-Sleep -Seconds 2
        Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue
    }
}

try {
    Write-Host "=== 0. LIVE WMF CODEC PROBE (--probe-media) ==="
    $probeOut = & $helixExe --probe-media 2>&1 | Out-String
    $probeOut | Set-Content -Path (Join-Path $outDir "media_probe_release.txt") -Encoding UTF8
    Write-Host $probeOut

    # 1. Standard Release media benchmark (checks 5 mixed < 512 MiB and EOF underruns)
    if (-not $SkipMediaBench) {
        Write-Host "=== 1. STANDARD RELEASE MEDIA BENCHMARK ==="
        $stdOut = & $mediaBenchExe $helixExe 2>&1 | Out-String
        $stdOut | Set-Content -Path (Join-Path $outDir "media_benchmark_release.txt") -Encoding UTF8
        Write-Host $stdOut
    }

    # 2. 3-minute media seek-loop soak (180s per user scope update)
    if (-not $SkipSoak) {
        Write-Host "=== 2. SEEK-LOOP MEDIA SOAK (${SoakSecs}s, RELEASE) ==="
        $soakOut = & $mediaBenchExe $helixExe --seek-loop-secs $SoakSecs 2>&1 | Out-String
        $soakFile = Join-Path $outDir "seek_loop_${SoakSecs}s_release.txt"
        $soakOut | Set-Content -Path $soakFile -Encoding UTF8
        Write-Host $soakOut
    }

    # Generate reusable synthetic MP4 fixtures ONCE (480p 3s and 1080p 5s)
    New-Item -ItemType Directory -Force -Path $httpDir | Out-Null
    $mp4_480  = Join-Path $httpDir "sample_480p.mp4"
    $mp4_1080 = Join-Path $httpDir "sample_1080p.mp4"

    Write-Host "=== GENERATING REUSABLE SYNTHETIC MP4 FIXTURES (ONCE) ==="
    & $mediaBenchExe $helixExe --save-mp4 $mp4_480  854  480  3 | Write-Host
    & $mediaBenchExe $helixExe --save-mp4 $mp4_1080 1920 1080 5 | Write-Host

    # 3. memory_benchmark.exe --exe <helix> --out-prefix <path> --quick --video-mp4 <480p>
    if (-not $SkipMemBench) {
        Write-Host "=== 3. MULTI-PROCESS MEMORY BENCHMARK (QUICK) ==="
        $memPrefix = Join-Path $memOutDir "mem_bench_release"
        $memOut = & $memBenchExe --exe $helixExe --out-prefix $memPrefix --tag "phase15-release" --quick --video-mp4 $mp4_480 2>&1 | Out-String
        $memOut | Set-Content -Path (Join-Path $memOutDir "mem_bench_stdout.txt") -Encoding UTF8
        Write-Host $memOut
    }

    # Local deterministic HTML fixtures for fair GUI-vs-GUI comparison
    foreach ($spec in @(@("480p", "sample_480p.mp4"), @("1080p", "sample_1080p.mp4"))) {
        $lbl = $spec[0]; $fn = $spec[1]
        $html = "<!doctype html><html><head><meta charset='utf-8'><title>Helix Bench ${lbl}</title><style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:contain;display:block}</style></head><body><video src='/${fn}' autoplay muted loop playsinline></video></body></html>"
        Set-Content -Path (Join-Path $httpDir "page_${lbl}.html") -Value $html -Encoding UTF8
    }
    for ($s = 1; $s -le 5; $s++) {
        $sb = New-Object System.Text.StringBuilder
        [void]$sb.Append("<!doctype html><html><head><meta charset='utf-8'><title>Local Ordinary Site $s</title>")
        [void]$sb.Append("<style>body{font-family:system-ui,sans-serif;max-width:820px;margin:2rem auto;line-height:1.6;color:#222}header{border-bottom:2px solid #0a5;padding-bottom:.5rem}article{margin:1rem 0;padding:1rem;background:#f4f6f8;border-radius:6px}</style></head>")
        [void]$sb.Append("<body><header><h1>Ordinary Local Site #$s</h1><nav>Home · Docs · About</nav></header><main>")
        for ($art = 1; $art -le 8; $art++) {
            [void]$sb.Append("<article><h2>Section $s.$art</h2><p>Deterministic local article simulating ordinary layout, typography, CSS borders, and reading flow without network variance.</p></article>")
        }
        [void]$sb.Append("</main></body></html>")
        Set-Content -Path (Join-Path $httpDir "site_${s}.html") -Value $sb.ToString() -Encoding UTF8
    }
    $jsHeavyHtml = @"
<!doctype html><html><head><meta charset="utf-8"><title>Helix JS-Heavy Bench</title></head>
<body><h1>JS-Heavy Workload</h1><div id="out">running</div><script>
const chunks = [];
for (let i = 0; i < 32; i++) {
  const arr = new Uint8Array(512 * 1024);
  for (let j = 0; j < arr.length; j += 4096) arr[j] = (i + j) & 255;
  chunks.push(arr);
}
const frag = document.createDocumentFragment();
for (let i = 0; i < 600; i++) {
  const el = document.createElement('span');
  el.textContent = 'n' + i + ' ';
  frag.appendChild(el);
}
document.body.appendChild(frag);
let sum = 0;
for (let i = 0; i < chunks.length; i++) sum += chunks[i][0];
document.getElementById('out').textContent = 'done:' + sum + ':mb=' + (chunks.length * 0.5);
</script></body></html>
"@
    Set-Content -Path (Join-Path $httpDir "js_heavy.html") -Value $jsHeavyHtml -Encoding UTF8

    # Start local HTTP server
    $port = 18515
    $pyProc = Start-Process -FilePath "python.exe" -ArgumentList @("-m", "http.server", "$port", "--bind", "127.0.0.1", "--directory", $httpDir) -PassThru -WindowStyle Hidden
    Start-Sleep -Milliseconds 900

    $url480  = "http://127.0.0.1:$port/page_480p.html"
    $url1080 = "http://127.0.0.1:$port/page_1080p.html"
    $urlJs   = "http://127.0.0.1:$port/js_heavy.html"
    $siteUrls = 1..5 | ForEach-Object { "http://127.0.0.1:$port/site_${_}.html" }
    $shot1080 = Join-Path $shotDir "gui_p15_1080p.png"

    $treeSb  = New-Object System.Text.StringBuilder
    $statsSb = New-Object System.Text.StringBuilder
    [void]$treeSb.AppendLine("=== PHASE 15 FAIR GUI-VS-GUI COMPARISON (1280x760 native GPU window, no --headless) ===")
    [void]$treeSb.AppendLine("Timestamp: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')")
    [void]$treeSb.AppendLine("Note: Media soak=${SoakSecs}s, Idle recovery=${IdleRecoverySecs}s (30-min soak NOT_TESTED per user scope)")
    [void]$statsSb.AppendLine("=== PHASE 15 RELEASE NATIVE GPU GUI STATS ===")

    if (-not $SkipGuiComparison) {
        Write-Host "=== 4. HELIX NATIVE GPU GUI SCENARIOS (1280x760) ==="
        $t1 = @("--tab", "about:blank")
        $t5 = @(); for ($i = 0; $i -lt 5; $i++) { $t5 += @("--tab", "about:blank") }
        $t10 = @(); for ($i = 0; $i -lt 10; $i++) { $t10 += @("--tab", "about:blank") }
        $tSites5 = @(); foreach ($u in $siteUrls) { $tSites5 += @("--tab", $u) }

        Run-HelixGuiCase "HELIX_ABOUT_BLANK"     ($t1 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "6000")) 4 14 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_1_BLANK_TAB"     ($t1 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "6000")) 4 14 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_5_BLANK_TABS"    ($t5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "7000")) 5 15 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_10_BLANK_TABS"   ($t10 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "8000")) 6 16 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_5_LOCAL_SITES"   ($tSites5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "9000")) 6 18 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_JS_HEAVY"        @("--tab", $urlJs, "-M", "--width", "1280", "--height", "760", "--auto-close-ms", "9000") 6 18 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_GUI_1080P"       @("--tab", $url1080, "-M", "--width", "1280", "--height", "760", "--screenshot", $shot1080, "--auto-close-ms", "11000") 7 20 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_10_PLUS_1_VIDEO" ($t10 + @("--tab", $url480, "-M", "--width", "1280", "--height", "760", "--auto-close-ms", "11000")) 7 20 $treeSb $statsSb
        Run-HelixGuiCase "HELIX_LIFECYCLE_CHURN" ($tSites5 + @("-M", "--width", "1280", "--height", "760", "--lifecycle-test", "--auto-close-ms", "30000")) 6 60 $treeSb $statsSb

        if (-not $SkipIdleRecovery) {
            Write-Host "=== 4B. HELIX 3-MINUTE IDLE MEMORY CHECK (${IdleRecoverySecs}s) ==="
            $idleCloseMs = ($IdleRecoverySecs + 6) * 1000
            Run-HelixIdleCurve "HELIX_IDLE_5_SITES" ($tSites5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "$idleCloseMs")) $IdleRecoverySecs $treeSb $statsSb
        }

        if (-not $SkipBrave) {
            $braveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"
            if (Test-Path $braveExe) {
                Write-Host "=== 5. BRAVE STABLE FAIR GUI-VS-GUI COMPARISON (TEMP PROFILE ONLY) ==="
                $bVer = (Get-Item $braveExe).VersionInfo.ProductVersion
                [void]$treeSb.AppendLine("BRAVE_VERSION=$bVer")
                Run-BraveGuiCase $braveExe "BRAVE_ABOUT_BLANK"     @("about:blank") 6 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_1_BLANK_TAB"     @("about:blank") 6 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_5_BLANK_TABS"    @("about:blank","about:blank","about:blank","about:blank","about:blank") 7 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_10_BLANK_TABS"   @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank") 8 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_5_LOCAL_SITES"   $siteUrls 7 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_JS_HEAVY"        @($urlJs) 7 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_GUI_1080P"       @($url1080) 7 $treeSb
                Run-BraveGuiCase $braveExe "BRAVE_10_PLUS_1_VIDEO" (@("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank") + @($url480)) 8 $treeSb

                if (-not $SkipIdleRecovery) {
                    Write-Host "=== 5B. BRAVE 3-MINUTE IDLE MEMORY CHECK (${IdleRecoverySecs}s) ==="
                    Run-BraveIdleCurve $braveExe "BRAVE_IDLE_5_SITES" $siteUrls $IdleRecoverySecs $treeSb
                }
            } else {
                [void]$treeSb.AppendLine("BRAVE_STATUS=NOT_INSTALLED")
            }
        }
    }

    $left = @(Get-Process -Name "helix-servo", "media_benchmark", "memory_benchmark" -ErrorAction SilentlyContinue).Count
    [void]$treeSb.AppendLine("LEFTOVER_HELIX=$left")

    $treeSb.ToString()  | Set-Content -Path (Join-Path $outDir "gui_vs_brave_p15.txt") -Encoding UTF8
    $statsSb.ToString() | Set-Content -Path (Join-Path $outDir "release_gpu_gui_p15.txt") -Encoding UTF8
    Write-Host $treeSb.ToString()
    Write-Host $statsSb.ToString()
} finally {
    if ($pyProc -and -not $pyProc.HasExited) {
        & taskkill /PID $pyProc.Id /T /F 2>$null | Out-Null
    }
    Remove-Item -Recurse -Force $httpDir -ErrorAction SilentlyContinue
}
