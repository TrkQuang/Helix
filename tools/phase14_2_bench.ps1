# Phase 14.2 — Release Benchmark, D3D11 Zero-Copy Comparison, Seek-Loop Soak & Brave Tree Comparison
$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$relDir = Join-Path $repo "crates\helix-servo-shell\target\release"
$helixExe = Join-Path $relDir "helix-servo.exe"
$benchExe = Join-Path $relDir "media_benchmark.exe"
$outDir = Join-Path $repo "docs\phase-14.2\data"
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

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

Write-Host "=== 5. FULL PROCESS-TREE COMPARISON VS BRAVE STABLE ==="
$httpDir = Join-Path $env:TEMP "helix-p14-2-http"
if (Test-Path $httpDir) { Remove-Item -Recurse -Force $httpDir }
New-Item -ItemType Directory -Force -Path $httpDir | Out-Null
$mp4 = Join-Path $httpDir "sample_480p.mp4"
& $benchExe $helixExe --save-480p $mp4 | Write-Host
$html = "<!doctype html><html><head><meta charset='utf-8'><title>Bench 14.2</title><style>body{margin:0;background:#111}video{width:640px;height:360px;display:block}</style></head><body><video src='/sample_480p.mp4' autoplay muted loop playsinline></video></body></html>"
Set-Content -Path (Join-Path $httpDir "index.html") -Value $html -Encoding UTF8

$port = 18422
$py = Start-Process -FilePath "python.exe" -ArgumentList @("-m","http.server","$port","--bind","127.0.0.1","--directory",$httpDir) -PassThru -WindowStyle Hidden
Start-Sleep -Milliseconds 700
$url = "http://127.0.0.1:$port/index.html"

$sb = New-Object System.Text.StringBuilder
[void]$sb.AppendLine("=== PHASE 14.2 FULL PROCESS-TREE COMPARISON (fixture=480p H.264+AAC 2.5s loop) ===")

$p = Start-Process -FilePath $helixExe -ArgumentList @("about:blank","-M","--headless","--width","800","--height","600","--auto-close-ms","7000") -PassThru
Start-Sleep -Seconds 4
[void]$sb.AppendLine("HELIX_IDLE_ABOUT_BLANK: $(Get-FullTree $p.Id)")
Wait-Process -Id $p.Id -Timeout 10 -ErrorAction SilentlyContinue
& taskkill /PID $p.Id /T /F 2>$null | Out-Null
Start-Sleep -Seconds 1

$t10 = @(); for ($i=0; $i -lt 10; $i++) { $t10 += @("--tab","about:blank") }
$p = Start-Process -FilePath $helixExe -ArgumentList ($t10 + @("-M","--headless","--width","800","--height","600","--auto-close-ms","8000")) -PassThru
Start-Sleep -Seconds 4
[void]$sb.AppendLine("HELIX_10_TABS_NO_MEDIA: $(Get-FullTree $p.Id)")
Wait-Process -Id $p.Id -Timeout 12 -ErrorAction SilentlyContinue
& taskkill /PID $p.Id /T /F 2>$null | Out-Null
Start-Sleep -Seconds 1

$p = Start-Process -FilePath $helixExe -ArgumentList @("--tab",$url,"-M","--headless","--width","800","--height","600","--auto-close-ms","10000") -PassThru
Start-Sleep -Seconds 6
[void]$sb.AppendLine("HELIX_1_TAB_480P_HTTP: $(Get-FullTree $p.Id)")
Wait-Process -Id $p.Id -Timeout 12 -ErrorAction SilentlyContinue
& taskkill /PID $p.Id /T /F 2>$null | Out-Null
Start-Sleep -Seconds 1

$p = Start-Process -FilePath $helixExe -ArgumentList ($t10 + @("--tab",$url,"-M","--headless","--width","800","--height","600","--auto-close-ms","10000")) -PassThru
Start-Sleep -Seconds 6
[void]$sb.AppendLine("HELIX_10_PLUS_1_VIDEO: $(Get-FullTree $p.Id)")
Wait-Process -Id $p.Id -Timeout 12 -ErrorAction SilentlyContinue
& taskkill /PID $p.Id /T /F 2>$null | Out-Null
Start-Sleep -Seconds 1

$braveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"
if (Test-Path $braveExe) {
    $bVer = (Get-Item $braveExe).VersionInfo.ProductVersion
    [void]$sb.AppendLine("BRAVE_VERSION=$bVer")
    foreach ($case in @(@("BRAVE_IDLE_ABOUT_BLANK","about:blank"), @("BRAVE_1_TAB_480P_HTTP",$url))) {
        $prof = Join-Path $env:TEMP ("helix142-" + $case[0].ToLower())
        if (Test-Path $prof) { Remove-Item -Recurse -Force $prof }
        New-Item -ItemType Directory -Force -Path $prof | Out-Null
        $bp = Start-Process -FilePath $braveExe -ArgumentList @("--user-data-dir=$prof","--no-first-run","--disable-extensions","--disable-sync","--disable-background-networking","--autoplay-policy=no-user-gesture-required",$case[1]) -PassThru
        Start-Sleep -Seconds 7
        [void]$sb.AppendLine("$($case[0]): $(Get-FullTree $bp.Id)")
        & taskkill /PID $bp.Id /T /F 2>$null | Out-Null
        Start-Sleep -Seconds 2
        Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue
    }
}

& taskkill /PID $py.Id /T /F 2>$null | Out-Null
Remove-Item -Recurse -Force $httpDir -ErrorAction SilentlyContinue
$left = @(Get-Process -Name helix-servo,media_benchmark -ErrorAction SilentlyContinue).Count
[void]$sb.AppendLine("LEFTOVER_HELIX=$left")
$sb.ToString() | Set-Content -Path (Join-Path $outDir "helix_vs_brave_tree.txt") -Encoding UTF8
Write-Host $sb.ToString()
