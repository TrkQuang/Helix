# Phase 14.3 — Release Benchmark, D3D11 Zero-Copy, Seek-Loop Soak & Fair GUI-vs-GUI Brave Comparison
# TUYỆT ĐỐI không chạm hoặc đóng trình duyệt Brave đang mở của người dùng (chỉ theo dõi PID do script sinh).
$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$relDir = Join-Path $repo "crates\helix-servo-shell\target\release"
$helixExe = Join-Path $relDir "helix-servo.exe"
$benchExe = Join-Path $relDir "media_benchmark.exe"
$outDir = Join-Path $repo "docs\phase-14.3\data"
$shotDir = Join-Path $repo "docs\phase-14.3\screenshots"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null
New-Item -ItemType Directory -Force -Path $shotDir | Out-Null

if (-not (Test-Path $helixExe) -or -not (Test-Path $benchExe)) {
    Write-Error "Missing Release binaries in $relDir"
    exit 1
}

function Get-FullTree([int]$rootPid) {
    $all = Get-CimInstance Win32_Process | Select-Object ProcessId, ParentProcessId, Name, CommandLine, PrivatePageCount, WorkingSetSize, ThreadCount, HandleCount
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
    $stdoutFile = Join-Path $env:TEMP ("helix143-" + $label + ".out")
    $stderrFile = Join-Path $env:TEMP ("helix143-" + $label + ".err")
    Remove-Item -Force -ErrorAction SilentlyContinue $stdoutFile, $stderrFile
    $p = Start-Process -FilePath $helixExe -ArgumentList $argsList -PassThru -RedirectStandardOutput $stdoutFile -RedirectStandardError $stderrFile
    Start-Sleep -Seconds $sampleAfterSec
    [void]$treeSb.AppendLine("${label}: $(Get-FullTree $p.Id)")
    Wait-Process -Id $p.Id -Timeout $waitTimeoutSec -ErrorAction SilentlyContinue
    if (-not $p.HasExited) {
        & taskkill /PID $p.Id /T /F 2>$null | Out-Null
    }
    Start-Sleep -Seconds 1
    [void]$statsSb.AppendLine("--- $label (exit=$($p.ExitCode)) ---")
    if (Test-Path $stdoutFile) { [void]$statsSb.AppendLine((Get-Content $stdoutFile -Raw -ErrorAction SilentlyContinue)) }
    if (Test-Path $stderrFile) {
        $errTxt = Get-Content $stderrFile -Raw -ErrorAction SilentlyContinue
        if ($errTxt) { [void]$statsSb.AppendLine("[stderr] $errTxt") }
    }
    Remove-Item -Force -ErrorAction SilentlyContinue $stdoutFile, $stderrFile
}

Write-Host "=== 1. STANDARD RELEASE BENCHMARK + 5 MIXED ==="
$stdOut = & $benchExe $helixExe 2>&1 | Out-String
$stdOut | Set-Content -Path (Join-Path $outDir "media_benchmark_release.txt") -Encoding UTF8
Write-Host $stdOut

Write-Host "=== 2. D3D11 5-PIPELINE COMPARISON ==="
$d3dOut = & $benchExe $helixExe --d3d11-bench 2>&1 | Out-String
$d3dOut | Set-Content -Path (Join-Path $outDir "d3d11_zero_copy_bench.txt") -Encoding UTF8
Write-Host $d3dOut

Write-Host "=== 3. SEEK-LOOP RESYNC 30s (RELEASE) ==="
$s30 = & $benchExe $helixExe --seek-loop-secs 30 2>&1 | Out-String
$s30 | Set-Content -Path (Join-Path $outDir "seek_loop_30s_release.txt") -Encoding UTF8
Write-Host $s30

Write-Host "=== 4. SEEK-LOOP RESYNC 300s (5 MIN, RELEASE) ==="
$s300 = & $benchExe $helixExe --seek-loop-secs 300 2>&1 | Out-String
$s300 | Set-Content -Path (Join-Path $outDir "seek_loop_300s_release.txt") -Encoding UTF8
Write-Host $s300

Write-Host "=== 5. FAIR GUI-VS-GUI COMPARISON (HELIX NATIVE GPU VS BRAVE STABLE) ==="
$httpDir = Join-Path $env:TEMP "helix-p14-3-http"
if (Test-Path $httpDir) { Remove-Item -Recurse -Force $httpDir }
New-Item -ItemType Directory -Force -Path $httpDir | Out-Null

foreach ($spec in @(@("480p", 854, 480), @("720p", 1280, 720), @("1080p", 1920, 1080))) {
    $lbl = $spec[0]; $w = $spec[1]; $h = $spec[2]
    $mp4 = Join-Path $httpDir "sample_${lbl}.mp4"
    & $benchExe $helixExe --save-mp4 $mp4 $w $h 5 | Write-Host
    $html = "<!doctype html><html><head><meta charset='utf-8'><title>Helix Bench ${lbl}</title><style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:contain;display:block}</style></head><body><video src='/sample_${lbl}.mp4' autoplay muted loop playsinline></video></body></html>"
    Set-Content -Path (Join-Path $httpDir "page_${lbl}.html") -Value $html -Encoding UTF8
}

$port = 18435
$py = Start-Process -FilePath "python.exe" -ArgumentList @("-m","http.server","$port","--bind","127.0.0.1","--directory",$httpDir) -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 800

$url480 = "http://127.0.0.1:$port/page_480p.html"
$url720 = "http://127.0.0.1:$port/page_720p.html"
$url1080 = "http://127.0.0.1:$port/page_1080p.html"
$shot1080 = Join-Path $shotDir "gui_release_1080p.png"

$treeSb = New-Object System.Text.StringBuilder
$statsSb = New-Object System.Text.StringBuilder
[void]$treeSb.AppendLine("=== PHASE 14.3 FAIR GUI-VS-GUI COMPARISON (1280x760 native GPU window, 5s H.264+AAC loop) ===")
[void]$statsSb.AppendLine("=== PHASE 14.3 RELEASE NATIVE GPU GUI STATS ===")

$t1 = @("--tab","about:blank")
$t5 = @(); for ($i=0; $i -lt 5; $i++) { $t5 += @("--tab","about:blank") }
$t10 = @(); for ($i=0; $i -lt 10; $i++) { $t10 += @("--tab","about:blank") }

Run-HelixGuiCase "HELIX_IDLE_ABOUT_BLANK" ($t1 + @("-M","--width","1280","--height","760","--auto-close-ms","6000")) 4 12 $treeSb $statsSb
Run-HelixGuiCase "HELIX_1_TAB_IDLE"       ($t1 + @("-M","--width","1280","--height","760","--auto-close-ms","6000")) 4 12 $treeSb $statsSb
Run-HelixGuiCase "HELIX_5_TABS_IDLE"      ($t5 + @("-M","--width","1280","--height","760","--auto-close-ms","7000")) 4 12 $treeSb $statsSb
Run-HelixGuiCase "HELIX_10_TABS_IDLE"     ($t10 + @("-M","--width","1280","--height","760","--auto-close-ms","8000")) 5 14 $treeSb $statsSb

Run-HelixGuiCase "HELIX_GUI_480P"  @("--tab",$url480,"-M","--width","1280","--height","760","--auto-close-ms","10500") 6 16 $treeSb $statsSb
Run-HelixGuiCase "HELIX_GUI_720P"  @("--tab",$url720,"-M","--width","1280","--height","760","--auto-close-ms","10500") 6 16 $treeSb $statsSb
Run-HelixGuiCase "HELIX_GUI_1080P" @("--tab",$url1080,"-M","--width","1280","--height","760","--screenshot",$shot1080,"--auto-close-ms","11000") 7 18 $treeSb $statsSb
Run-HelixGuiCase "HELIX_10_PLUS_1_VIDEO" ($t10 + @("--tab",$url480,"-M","--width","1280","--height","760","--auto-close-ms","11000")) 7 18 $treeSb $statsSb

$braveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"
if (Test-Path $braveExe) {
    $bVer = (Get-Item $braveExe).VersionInfo.ProductVersion
    [void]$treeSb.AppendLine("BRAVE_VERSION=$bVer")
    $braveCases = @(
        @("BRAVE_IDLE_ABOUT_BLANK", @("about:blank")),
        @("BRAVE_5_TABS_IDLE",      @("about:blank","about:blank","about:blank","about:blank","about:blank")),
        @("BRAVE_10_TABS_IDLE",     @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank")),
        @("BRAVE_GUI_480P",         @($url480)),
        @("BRAVE_GUI_720P",         @($url720)),
        @("BRAVE_GUI_1080P",        @($url1080)),
        @("BRAVE_10_PLUS_1_VIDEO",  @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank",$url480))
    )
    foreach ($bc in $braveCases) {
        $blbl = $bc[0]
        $burls = $bc[1]
        $prof = Join-Path $env:TEMP ("helix143-" + $blbl.ToLower())
        if (Test-Path $prof) { Remove-Item -Recurse -Force $prof }
        New-Item -ItemType Directory -Force -Path $prof | Out-Null
        $bargs = @(
            "--user-data-dir=$prof",
            "--no-first-run",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--autoplay-policy=no-user-gesture-required",
            "--window-size=1280,760"
        ) + $burls
        $bp = Start-Process -FilePath $braveExe -ArgumentList $bargs -PassThru
        Start-Sleep -Seconds 7
        [void]$treeSb.AppendLine("${blbl}: $(Get-FullTree $bp.Id)")
        & taskkill /PID $bp.Id /T /F 2>$null | Out-Null
        Start-Sleep -Seconds 2
        Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue
    }
}

& taskkill /PID $py.Id /T /F 2>$null | Out-Null
Remove-Item -Recurse -Force $httpDir -ErrorAction SilentlyContinue
$left = @(Get-Process -Name helix-servo,media_benchmark -ErrorAction SilentlyContinue).Count
[void]$treeSb.AppendLine("LEFTOVER_HELIX=$left")

$treeSb.ToString() | Set-Content -Path (Join-Path $outDir "gui_vs_brave_comparison.txt") -Encoding UTF8
$statsSb.ToString() | Set-Content -Path (Join-Path $outDir "release_gpu_gui_stats.txt") -Encoding UTF8
Write-Host $treeSb.ToString()
Write-Host $statsSb.ToString()
