# Phase 16 — Helix Shields Evaluation Harness (A/B Benchmarks, 11-Site Compat, 2x180s Soaks)
#
# STRICT RULES:
#   - ALL soak tests are STRICTLY 180 seconds (3 minutes), checkpoints T=0/60/120/180s.
#   - NEVER touch, enumerate-kill, or close the user's personal Brave browser.
#   - Track and kill ONLY PIDs spawned by this script (LEFTOVER_HELIX=0).
#   - Use System.Diagnostics.ProcessStartInfo + async stdout/stderr + WaitForExit()
#     (never Start-Process, avoiding PS 5.1 $proc.ExitCode == $null).
#   - Pass --private + isolated temp --user-data-dir + isolated temp WorkingDirectory
#     to every helix-servo.exe run so repo bottles/ is NEVER leaked.
#   - Zero login/auth, CAPTCHA, or anti-bot gate bypasses.
#   - Windows PowerShell 5.1 compatible.

param(
    [string]$ExePath = "crates\helix-servo-shell\target\release\helix-servo.exe",
    [string]$MediaBenchExe = "crates\helix-servo-shell\target\release\media_benchmark.exe",
    [string]$OutDir = "docs\phase-16\data",
    [string]$ShotDir = "docs\phase-16\screenshots\shields",
    [int]$SoakSecs = 180,
    [int]$TimeoutMs = 25000,
    [int]$AutoCloseMs = 3500,
    [switch]$SkipAbBench,
    [switch]$SkipCompat,
    [switch]$SkipSoaks
)

if ($SoakSecs -ne 180) {
    Write-Error "Phase 16 requires strictly 180-second soak tests (received SoakSecs=$SoakSecs)."
    exit 2
}

$ErrorActionPreference = "Continue"
$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($ExePath)) { $ExePath = Join-Path $repoRoot $ExePath }
if (-not [System.IO.Path]::IsPathRooted($MediaBenchExe)) { $MediaBenchExe = Join-Path $repoRoot $MediaBenchExe }
if (-not [System.IO.Path]::IsPathRooted($OutDir)) { $OutDir = Join-Path $repoRoot $OutDir }
if (-not [System.IO.Path]::IsPathRooted($ShotDir)) { $ShotDir = Join-Path $repoRoot $ShotDir }

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path $ShotDir | Out-Null

# Add safe Win32 PostMessage helper strictly for posting messages to our OWN spawned HWND.
if (-not ("HelixShieldsWin32Post" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HelixShieldsWin32Post {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
}
"@ -ErrorAction SilentlyContinue
}

$script:SpawnedPids = New-Object System.Collections.Generic.List[int]
$tempRoot = Join-Path $env:TEMP ("helix-p16-shields-" + $PID + "-" + [System.Guid]::NewGuid().ToString("N").Substring(0, 8))
$fpDir = Join-Path $tempRoot "first_party"
$listsDir = Join-Path $tempRoot "lists"
$serverScript = Join-Path $tempRoot "ab_servers.py"
$serverProc = $null

$portFp = 18715
$portAd = 18716
$portOrigin2 = 18718
$urlFpBase = "http://127.0.0.1:$portFp"
$urlAdBase = "http://127.0.0.1:$portAd"

$probeExpr = "JSON.stringify({url:location.href,title:document.title,ready:document.readyState,textLen:document.body?document.body.innerText.trim().length:0,elems:document.querySelectorAll('*').length,imgs:document.images.length,imgsLoaded:Array.from(document.images).filter(i=>i.complete&&i.naturalWidth>0).length,links:document.links.length,forms:document.forms.length,scripts:document.scripts.length,videos:document.querySelectorAll('video').length})"

# ==============================================================================
# Helper Functions (Process tracking, escaping, stats parsing, tree snapshots)
# ==============================================================================

function Format-ProcessArg([string]$arg) {
    if ($null -eq $arg -or $arg.Length -eq 0) { return '""' }
    if ($arg -notmatch '[\s"]') { return $arg }
    $escaped = $arg -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Join-ProcessArgs([string[]]$argList) {
    if (-not $argList -or $argList.Count -eq 0) { return "" }
    return (($argList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
}

function Register-SpawnedPid([int]$procId) {
    if ($procId -gt 0 -and -not $script:SpawnedPids.Contains($procId)) {
        $script:SpawnedPids.Add($procId)
    }
}

function Stop-SpawnedPidTree([int]$procId) {
    if ($procId -le 0) { return }
    & taskkill.exe /PID $procId /T /F 2>$null | Out-Null
}

function Start-TrackedProcess {
    param(
        [string]$FilePath,
        [string[]]$ArgList,
        [string]$WorkingDirectory = "",
        [switch]$CaptureStdio,
        [switch]$CreateNoWindow
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = Join-ProcessArgs $ArgList
    if ($WorkingDirectory) { $psi.WorkingDirectory = $WorkingDirectory }
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = [bool]$CreateNoWindow
    $psi.RedirectStandardOutput = [bool]$CaptureStdio
    $psi.RedirectStandardError = [bool]$CaptureStdio
    if ($CaptureStdio) {
        $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
        $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8
    }

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    if (-not $proc.Start()) {
        throw "Failed to start process: $FilePath $($psi.Arguments)"
    }
    Register-SpawnedPid ([int]$proc.Id)

    $outTask = $null
    $errTask = $null
    if ($CaptureStdio) {
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
    }
    return [pscustomobject]@{
        Proc    = $proc
        Id      = [int]$proc.Id
        OutTask = $outTask
        ErrTask = $errTask
    }
}

function Complete-TrackedCapture($handle, [int]$waitTimeoutMs) {
    $timedOut = $false
    $exitCode = -1
    $stdOut = ""
    $stdErr = ""
    try {
        if (-not $handle.Proc.WaitForExit($waitTimeoutMs)) {
            $timedOut = $true
            Stop-SpawnedPidTree $handle.Id
            Start-Sleep -Milliseconds 300
        } else {
            # Zero-arg WaitForExit ensures async redirected streams and ExitCode are finalized.
            $handle.Proc.WaitForExit()
            $exitCode = [int]$handle.Proc.ExitCode
        }
        if ($handle.OutTask -and $handle.OutTask.Wait(5000)) { $stdOut = $handle.OutTask.Result }
        if ($handle.ErrTask -and $handle.ErrTask.Wait(5000)) { $stdErr = $handle.ErrTask.Result }
    } finally {
        try { $handle.Proc.Dispose() } catch {}
    }
    return [pscustomobject]@{
        ExitCode = $exitCode
        TimedOut = $timedOut
        StdOut   = $stdOut
        StdErr   = $stdErr
    }
}

function Invoke-ExternalCaptured([string]$filePath, [string[]]$argList, [int]$timeoutSec = 120, [string]$workDir = "") {
    $handle = Start-TrackedProcess -FilePath $filePath -ArgList $argList -WorkingDirectory $workDir -CaptureStdio -CreateNoWindow
    return Complete-TrackedCapture $handle ($timeoutSec * 1000)
}

function Get-PrivateWsByPid([int[]]$targetPids) {
    $map = @{}
    if (-not $targetPids -or $targetPids.Count -eq 0) { return $map }
    try {
        $rows = @(Get-CimInstance -ClassName "Win32_PerfRawData_PerfProc_Process" -ErrorAction Stop |
            Select-Object IDProcess, WorkingSetPrivate)
        $pidSet = New-Object System.Collections.Generic.HashSet[int]
        foreach ($tp in $targetPids) { $null = $pidSet.Add([int]$tp) }
        foreach ($r in $rows) {
            $rpid = [int]$r.IDProcess
            if ($pidSet.Contains($rpid)) {
                $map[$rpid] = [uint64]$r.WorkingSetPrivate
            }
        }
    } catch {}
    return $map
}

function Get-ProcessRole([int]$procId, [int]$rootPid, [string]$cmdLine) {
    if ($procId -eq $rootPid) { return "browser" }
    if (-not $cmdLine) { return "other" }
    if ($cmdLine -match '--media-process') { return "media" }
    if ($cmdLine -match '--content-process') { return "renderer" }
    if ($cmdLine -match '--type=renderer') { return "renderer" }
    if ($cmdLine -match '--type=gpu|--gpu-process') { return "gpu" }
    if ($cmdLine -match '--type=utility') { return "utility" }
    return "child"
}

function Get-FullTreeSnapshot([int]$rootPid, [hashtable]$prevCpuMap, [double]$elapsedDeltaSec) {
    $all = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue |
        Select-Object ProcessId, ParentProcessId, Name, CommandLine, PrivatePageCount, WorkingSetSize, ThreadCount, HandleCount, UserModeTime, KernelModeTime
    $childMap = @{}
    foreach ($p in $all) {
        $ppid = [int]$p.ParentProcessId
        if (-not $childMap.ContainsKey($ppid)) { $childMap[$ppid] = @() }
        $childMap[$ppid] += [int]$p.ProcessId
    }
    $q = New-Object System.Collections.Queue
    $seen = New-Object System.Collections.Generic.HashSet[int]
    $q.Enqueue($rootPid)
    $null = $seen.Add($rootPid)
    while ($q.Count -gt 0) {
        $cur = [int]$q.Dequeue()
        if ($childMap.ContainsKey($cur)) {
            foreach ($c in $childMap[$cur]) {
                if ($seen.Add([int]$c)) { $q.Enqueue([int]$c) }
            }
        }
    }
    $procs = @($all | Where-Object { $seen.Contains([int]$_.ProcessId) })
    if ($procs.Count -eq 0) {
        return [pscustomobject]@{
            Line      = "procs=0 priv=0.00MB ws=0.00MB ws_priv=N/A cpu=N/A threads=0 handles=0 []"
            PrivMB    = 0.0
            WsMB      = 0.0
            WsPrivMB  = $null
            CpuPct    = $null
            ProcCount = 0
            Threads   = 0
            Handles   = 0
            CpuMap    = @{}
        }
    }

    $pidArr = @($procs | ForEach-Object { [int]$_.ProcessId })
    $pwsMap = Get-PrivateWsByPid $pidArr
    $privSum = [double]0
    $wsSum = [double]0
    $wsPrivSum = [double]0
    $wsPrivMatched = 0
    $thrSum = 0
    $hndSum = 0
    $newCpuMap = @{}
    $cpuDelta100ns = [double]0
    $hasCpuDelta = $false
    $details = New-Object System.Collections.Generic.List[string]
    $roleTotals = @{}

    foreach ($p in $procs) {
        $pidInt = [int]$p.ProcessId
        $role = Get-ProcessRole $pidInt $rootPid $p.CommandLine
        $priv = [double]$p.PrivatePageCount
        $ws = [double]$p.WorkingSetSize
        $cpu100 = [double]$p.UserModeTime + [double]$p.KernelModeTime
        $newCpuMap[$pidInt] = $cpu100
        if ($prevCpuMap -and $prevCpuMap.ContainsKey($pidInt)) {
            $d = $cpu100 - [double]$prevCpuMap[$pidInt]
            if ($d -ge 0) {
                $cpuDelta100ns += $d
                $hasCpuDelta = $true
            }
        }
        $privSum += $priv
        $wsSum += $ws
        $thrSum += [int]$p.ThreadCount
        $hndSum += [int]$p.HandleCount
        if (-not $roleTotals.ContainsKey($role)) {
            $roleTotals[$role] = [pscustomobject]@{ Count = 0; Priv = 0.0; Ws = 0.0 }
        }
        $roleTotals[$role].Count++
        $roleTotals[$role].Priv += $priv
        $roleTotals[$role].Ws += $ws

        $pwsTxt = "N/A"
        if ($pwsMap.ContainsKey($pidInt)) {
            $pwsVal = [double]$pwsMap[$pidInt]
            $wsPrivSum += $pwsVal
            $wsPrivMatched++
            $pwsTxt = "$([math]::Round($pwsVal / 1MB, 1))MB"
        }
        $details.Add("${role}(pid=${pidInt}):priv=$([math]::Round($priv / 1MB, 1))MB,ws=$([math]::Round($ws / 1MB, 1))MB,ws_priv=$pwsTxt")
    }

    $privMB = [math]::Round($privSum / 1MB, 2)
    $wsMB = [math]::Round($wsSum / 1MB, 2)
    $wsPrivMB = if ($wsPrivMatched -gt 0) { [math]::Round($wsPrivSum / 1MB, 2) } else { $null }
    $wsPrivStr = if ($null -ne $wsPrivMB) { "${wsPrivMB}MB" } else { "N/A" }

    $cpuPct = $null
    $cpuStr = "N/A"
    if ($hasCpuDelta -and $elapsedDeltaSec -gt 0.05) {
        $cpuPct = [math]::Round((($cpuDelta100ns / 10000000.0) / $elapsedDeltaSec) * 100.0, 1)
        $cpuStr = "${cpuPct}%"
    }
    $roleStr = (($roleTotals.Keys | Sort-Object) | ForEach-Object {
        $rt = $roleTotals[$_]
        "${_}(n=$($rt.Count)):priv=$([math]::Round($rt.Priv / 1MB, 1))MB,ws=$([math]::Round($rt.Ws / 1MB, 1))MB"
    }) -join ', '
    $line = "procs=$($procs.Count) priv=${privMB}MB ws=${wsMB}MB ws_priv=$wsPrivStr cpu=$cpuStr threads=$thrSum handles=$hndSum roles={$roleStr} [$($details -join '; ')]"

    return [pscustomobject]@{
        Line      = $line
        PrivMB    = $privMB
        WsMB      = $wsMB
        WsPrivMB  = $wsPrivMB
        CpuPct    = $cpuPct
        ProcCount = $procs.Count
        Threads   = $thrSum
        Handles   = $hndSum
        CpuMap    = $newCpuMap
    }
}

function Parse-ShieldsStats([string]$stdoutText) {
    $empty = [ordered]@{
        present             = $false
        evaluated_requests  = 0L
        blocked_requests    = 0L
        cosmetic_injections = 0L
        active_rule_count   = 0
        engine_load_ms      = 0L
        median_match_us     = 0.0
        p95_match_us        = 0.0
        blocked_by_type     = $null
        blocked_by_site     = $null
    }
    if (-not $stdoutText) { return $empty }
    $line = ($stdoutText -split "`r?`n" | Where-Object { $_ -match '^SHIELDS_STATS=' } | Select-Object -Last 1)
    if (-not $line) { return $empty }
    try {
        $obj = ($line -replace '^SHIELDS_STATS=', '') | ConvertFrom-Json
        return [ordered]@{
            present             = $true
            evaluated_requests  = [int64]$obj.evaluated_requests
            blocked_requests    = [int64]$obj.blocked_requests
            cosmetic_injections = [int64]$obj.cosmetic_injections
            active_rule_count   = [int]$obj.active_rule_count
            engine_load_ms      = [int64]$obj.engine_load_ms
            median_match_us     = [double]$obj.median_match_us
            p95_match_us        = [double]$obj.p95_match_us
            blocked_by_type     = $obj.blocked_by_type
            blocked_by_site     = $obj.blocked_by_site
        }
    } catch {
        return $empty
    }
}

function Parse-HelixRunOutput([string]$stdoutText, [string]$stderrText, [string]$metricsFile, [string]$defaultUrl) {
    $stdoutLines = @($stdoutText -split "`r?`n")
    $stderrLines = @($stderrText -split "`r?`n")
    $summaryLine = ($stdoutLines | Where-Object { $_ -match '^Closed Helix Servo shell:' } | Select-Object -First 1)
    $tabLine = ($stdoutLines | Where-Object { $_ -match '^\s+tab-\d+\s+status=' } | Select-Object -First 1)
    $metaLine = ($stdoutLines | Where-Object { $_ -match '^SCREENSHOT_META=' } | Select-Object -First 1)
    $probeLine = ($stdoutLines | Where-Object { $_ -match '^PROBE_JSON=' } | Select-Object -First 1)
    $errLine = (($stderrLines + $stdoutLines) | Where-Object { $_ -match '^SERVO SHELL ERROR:|^SCREENSHOT_ERR=|^PROBE_ERR=' } | Select-Object -First 1)
    $consoleErrs = @($stdoutLines | Where-Object { $_ -match 'console\.error' }).Count
    $consoleWarns = @($stdoutLines | Where-Object { $_ -match 'console\.warn' }).Count

    $initMs = $null
    $elapsedMs = $null
    $privB = 0L
    $wsB = 0L
    $frames = 0
    if ($summaryLine) {
        if ($summaryLine -match 'frames=(\d+)') { $frames = [int]$Matches[1] }
        if ($summaryLine -match 'init_ms=([0-9.]+)') { $initMs = [double]$Matches[1] }
        if ($summaryLine -match 'elapsed_ms=([0-9.]+)') { $elapsedMs = [double]$Matches[1] }
        if ($summaryLine -match 'private_B=(\d+)') { $privB = [int64]$Matches[1] }
        if ($summaryLine -match 'ws_B=(\d+)') { $wsB = [int64]$Matches[1] }
    }

    $status = "unknown"
    $finalUrl = $defaultUrl
    $title = ""
    if ($tabLine) {
        if ($tabLine -match 'status=(\S+)') { $status = $Matches[1] }
        if ($tabLine -match 'url=(\S+)') { $finalUrl = $Matches[1] }
        if ($tabLine -match 'title="(.*)"\s+hist=') { $title = $Matches[1] }
    }

    $shotSource = ""
    if ($metaLine) {
        try {
            $metaObj = ($metaLine -replace '^SCREENSHOT_META=', '') | ConvertFrom-Json
            $shotSource = "$($metaObj.source)"
        } catch {}
    }

    $probeObj = $null
    $textLen = 0
    $elems = 0
    $scripts = 0
    if ($probeLine) {
        try {
            $probeObj = ($probeLine -replace '^PROBE_JSON=', '') | ConvertFrom-Json
            if ($null -ne $probeObj.textLen) { $textLen = [int]$probeObj.textLen }
            if ($null -ne $probeObj.elems) { $elems = [int]$probeObj.elems }
            if ($null -ne $probeObj.scripts) { $scripts = [int]$probeObj.scripts }
            if ($probeObj.title -and -not $title) { $title = "$($probeObj.title)" }
            if ($probeObj.url -and $finalUrl -eq $defaultUrl) { $finalUrl = "$($probeObj.url)" }
        } catch {}
    }

    if ($metricsFile -and (Test-Path $metricsFile)) {
        try {
            $m = Get-Content -Path $metricsFile -Raw | ConvertFrom-Json
            if ($m.tabs -and $m.tabs.Count -gt 0) {
                $t0 = $m.tabs[0]
                if ($t0.status) { $status = "$($t0.status)" }
                if ($t0.url) { $finalUrl = "$($t0.url)" }
                if ($t0.title) { $title = "$($t0.title)" }
            }
            if ($privB -eq 0 -and $m.private_bytes) { $privB = [int64]$m.private_bytes }
            if ($wsB -eq 0 -and $m.working_set_bytes) { $wsB = [int64]$m.working_set_bytes }
        } catch {}
    }

    return [pscustomobject]@{
        Status        = $status
        FinalUrl      = $finalUrl
        Title         = $title
        InitMs        = $initMs
        ElapsedMs     = $elapsedMs
        PrivateB      = $privB
        WsB           = $wsB
        Frames        = $frames
        ShotSource    = $shotSource
        TextLen       = $textLen
        Elems         = $elems
        Scripts       = $scripts
        ConsoleErrors = $consoleErrs
        ConsoleWarns  = $consoleWarns
        ErrorLine     = "$errLine"
        ProbeLine     = "$probeLine"
        ProbeObj      = $probeObj
        Shields       = (Parse-ShieldsStats $stdoutText)
    }
}

function Reset-AdServerHits {
    try {
        $null = Invoke-RestMethod -Uri "$urlAdBase/__reset" -Method Get -TimeoutSec 5 -ErrorAction Stop
    } catch {
        Write-Warning "Failed to reset ad server hits: $_"
    }
}

function Get-AdServerHits {
    try {
        return Invoke-RestMethod -Uri "$urlAdBase/__hits" -Method Get -TimeoutSec 5 -ErrorAction Stop
    } catch {
        return [pscustomobject]@{
            total          = -1
            ads            = -1
            track          = -1
            pagead         = -1
            adserver       = -1
            tracking_paths = -1
            other          = -1
        }
    }
}

function Get-CompatClassification {
    param(
        [bool]$TimedOut,
        [int]$ExitCode,
        [string]$Status,
        [string]$FinalUrl,
        [string]$Title,
        [string]$ErrorText,
        [int]$TextLen,
        [int]$Elems,
        [int]$Scripts,
        [int]$PngBytes,
        [string]$ShotSource,
        [int]$ConsoleErrors
    )
    if ($TimedOut) { return @{ cls = "FAIL"; reason = "process_timeout_killed" } }
    if ($ExitCode -ne 0) { return @{ cls = "FAIL"; reason = "nonzero_exit_$ExitCode" } }
    if ($Status -eq "failed" -or $ErrorText -match '^SERVO SHELL ERROR:') {
        return @{ cls = "FAIL"; reason = "load_or_shell_failed" }
    }
    if ($FinalUrl -match 'accounts\.google\.com|login\.microsoftonline\.com|/login|/signin|/checkpoint|ServiceLogin|js_challenge|challenge' -or
        $Title -match '(?i)(just a moment|attention required|verify you are human|are you a robot|robot check|captcha|access denied|whoa there|prove your humanity|security check)') {
        return @{ cls = "BLOCKED_BY_AUTH"; reason = "auth_or_antibot_gate" }
    }
    if ($Title -match '(?i)(unsupported browser|browser not supported|upgrade your browser)') {
        return @{ cls = "BLOCKED_BY_UPSTREAM"; reason = "explicit_unsupported_browser" }
    }
    if ($TextLen -lt 20 -and $Scripts -ge 3 -and $ConsoleErrors -gt 0) {
        return @{ cls = "BLOCKED_BY_UPSTREAM"; reason = "empty_spa_shell_with_js_errors" }
    }
    if ($Status -eq "complete" -and $TextLen -ge 100 -and $Elems -ge 25 -and $PngBytes -ge 5000) {
        if ($ShotSource -eq "frame_ready_fallback") {
            return @{ cls = "PARTIAL"; reason = "rendered_via_frame_ready_fallback" }
        }
        if ($ConsoleErrors -gt 0) {
            return @{ cls = "PARTIAL"; reason = "loaded_with_console_errors_$ConsoleErrors" }
        }
        return @{ cls = "PASS"; reason = "complete_with_content_and_clean_screenshot" }
    }
    if ($Status -eq "complete" -and $TextLen -ge 20) {
        return @{ cls = "PARTIAL"; reason = "sparse_content_or_small_screenshot" }
    }
    if ($Status -eq "complete") {
        return @{ cls = "PARTIAL"; reason = "minimal_dom_text" }
    }
    return @{ cls = "FAIL"; reason = "incomplete_status_$Status" }
}

function Invoke-HelixIsolatedRun {
    param(
        [string]$Label,
        [string[]]$Urls,
        [string[]]$ExtraArgs = @(),
        [int]$RunTimeoutMs = 25000,
        [int]$RunAutoCloseMs = 3500,
        [string]$ScreenshotPath = "",
        [switch]$MeasureTree,
        [int]$SampleAfterSec = 3,
        [switch]$ResetAdHits
    )
    $runId = [System.Guid]::NewGuid().ToString("N").Substring(0, 8)
    $isoCwd = Join-Path $tempRoot "cwd_${Label}_${runId}"
    $tempProfile = Join-Path $tempRoot "ud_${Label}_${runId}"
    $metricsFile = Join-Path $tempRoot "metrics_${Label}_${runId}.json"
    New-Item -ItemType Directory -Force -Path $isoCwd | Out-Null
    New-Item -ItemType Directory -Force -Path $tempProfile | Out-Null
    if ($ScreenshotPath -and (Test-Path $ScreenshotPath)) {
        Remove-Item -Force $ScreenshotPath -ErrorAction SilentlyContinue
    }

    $argList = @(
        "-M", "--headless", "--private",
        "--user-data-dir", $tempProfile,
        "--width", "1280", "--height", "800",
        "--timeout-ms", "$RunTimeoutMs",
        "--auto-close-ms", "$RunAutoCloseMs",
        "--metrics-json", $metricsFile,
        "--probe-js", $probeExpr
    )
    if ($ScreenshotPath) {
        $argList += @("--screenshot", $ScreenshotPath)
    }
    if ($ExtraArgs -and $ExtraArgs.Count -gt 0) {
        $argList += $ExtraArgs
    }
    if ($Urls.Count -eq 1) {
        $argList += $Urls[0]
    } else {
        foreach ($u in $Urls) {
            $argList += @("--tab", $u)
        }
    }

    if ($ResetAdHits) { Reset-AdServerHits }

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $handle = Start-TrackedProcess -FilePath $ExePath -ArgList $argList -WorkingDirectory $isoCwd -CaptureStdio -CreateNoWindow
    $treeSnap = $null
    if ($MeasureTree) {
        Start-Sleep -Seconds $SampleAfterSec
        if (-not $handle.Proc.HasExited) {
            $snap0 = Get-FullTreeSnapshot $handle.Id $null 0.0
            Start-Sleep -Seconds 1
            if (-not $handle.Proc.HasExited) {
                $treeSnap = Get-FullTreeSnapshot $handle.Id $snap0.CpuMap 1.0
            } else {
                $treeSnap = $snap0
            }
        }
    }
    $waitMs = $RunTimeoutMs + $RunAutoCloseMs + 15000
    $cap = Complete-TrackedCapture $handle $waitMs
    $sw.Stop()

    $adHits = if ($ResetAdHits) { Get-AdServerHits } else { $null }
    $bottlesLeaked = Test-Path (Join-Path $isoCwd "bottles")
    $parsed = Parse-HelixRunOutput $cap.StdOut $cap.StdErr $metricsFile $Urls[0]
    $pngBytes = if ($ScreenshotPath -and (Test-Path $ScreenshotPath)) { (Get-Item $ScreenshotPath).Length } else { 0 }

    Remove-Item -Force -Recurse -ErrorAction SilentlyContinue $isoCwd, $tempProfile, $metricsFile

    return [pscustomobject]@{
        Label         = $Label
        ExitCode      = $cap.ExitCode
        TimedOut      = $cap.TimedOut
        WallMs        = [int]$sw.ElapsedMilliseconds
        BottlesLeaked = $bottlesLeaked
        PngBytes      = $pngBytes
        TreeSnap      = $treeSnap
        AdHits        = $adHits
        Parsed        = $parsed
    }
}

function Format-SoakSeriesSummary([string]$title, [object[]]$records) {
    if (-not $records -or $records.Count -eq 0) {
        return "SOAK_SUMMARY ${title}: no_samples"
    }
    $first = $records[0]
    $last = $records[$records.Count - 1]
    $peakPriv = ($records | Measure-Object -Property PrivMB -Maximum).Maximum
    $peakWs = ($records | Measure-Object -Property WsMB -Maximum).Maximum
    $peakThr = ($records | Measure-Object -Property Threads -Maximum).Maximum
    $peakHnd = ($records | Measure-Object -Property Handles -Maximum).Maximum
    $peakProcs = ($records | Measure-Object -Property ProcCount -Maximum).Maximum
    $deltaPriv = [math]::Round($last.PrivMB - $first.PrivMB, 2)
    $deltaWs = [math]::Round($last.WsMB - $first.WsMB, 2)
    $mins = [math]::Max(($last.ElapsedSec - $first.ElapsedSec) / 60.0, 0.001)
    $slopePriv = [math]::Round($deltaPriv / $mins, 2)
    $pwsVals = @($records | Where-Object { $null -ne $_.WsPrivMB } | ForEach-Object { $_.WsPrivMB })
    $peakWsPrivStr = if ($pwsVals.Count -gt 0) { "$(($pwsVals | Measure-Object -Maximum).Maximum)MB" } else { "N/A" }
    return "SOAK_SUMMARY ${title}: samples=$($records.Count) priv=$($first.PrivMB)->$($last.PrivMB)MB (peak=${peakPriv}MB delta=${deltaPriv}MB slope=${slopePriv}MB/min) ws=$($first.WsMB)->$($last.WsMB)MB (peak=${peakWs}MB delta=${deltaWs}MB) peak_ws_priv=$peakWsPrivStr peak_procs=$peakProcs peak_threads=$peakThr peak_handles=$peakHnd"
}

function Run-ShieldsSoak180s {
    param(
        [string]$Title,
        [string[]]$Urls,
        [string]$OutPath,
        [switch]$MixedInteractions
    )
    $checkpoints = @(0, 60, 120, 180)
    $autoCloseMs = ($SoakSecs + 10) * 1000
    $runId = [System.Guid]::NewGuid().ToString("N").Substring(0, 8)
    $isoCwd = Join-Path $tempRoot "soak_cwd_${runId}"
    $tempProfile = Join-Path $tempRoot "soak_ud_${runId}"
    New-Item -ItemType Directory -Force -Path $isoCwd | Out-Null
    New-Item -ItemType Directory -Force -Path $tempProfile | Out-Null

    $argsList = @()
    foreach ($u in $Urls) { $argsList += @("--tab", $u) }
    $argsList += @("-M", "--private", "--user-data-dir", $tempProfile, "--width", "1280", "--height", "760", "--auto-close-ms", "$autoCloseMs")

    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine("=== PHASE 16 SHIELDS SOAK: $Title (strict ${SoakSecs}s, checkpoints T=0/60/120/180s) ===")
    [void]$sb.AppendLine("Timestamp: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')")
    [void]$sb.AppendLine("Shields: ENABLED (default bundled lists, --private)")
    [void]$sb.AppendLine("Tabs: $($Urls -join ' | ')")
    [void]$sb.AppendLine("MixedInteractions: $([bool]$MixedInteractions)")
    [void]$sb.AppendLine("Note: HOSTS_CORE_RULES includes '0.0.0.0 localhost'; main-frame navigations are never blocked.")

    $handle = $null
    $records = New-Object System.Collections.Generic.List[object]
    $postedMsgs = 0
    $maxPostedMsgs = 33
    $hwndFound = $false
    try {
        $handle = Start-TrackedProcess -FilePath $ExePath -ArgList $argsList -WorkingDirectory $isoCwd -CaptureStdio
        Start-Sleep -Seconds 4 # settle initial render/process tree before T=0s baseline
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $prevCpu = $null
        $prevSec = 0.0
        $nextCpIdx = 0
        $nextInteractSec = 15

        while ($nextCpIdx -lt $checkpoints.Count -and -not $handle.Proc.HasExited) {
            $el = $sw.Elapsed.TotalSeconds
            $target = [double]$checkpoints[$nextCpIdx]
            if ($el -ge $target) {
                $dt = if ($null -eq $prevCpu) { 0.0 } else { [math]::Max($el - $prevSec, 0.1) }
                $snap = Get-FullTreeSnapshot $handle.Id $prevCpu $dt
                $prevCpu = $snap.CpuMap
                $prevSec = $el
                $records.Add([pscustomobject]@{
                    ElapsedSec = $target
                    PrivMB     = $snap.PrivMB
                    WsMB       = $snap.WsMB
                    WsPrivMB   = $snap.WsPrivMB
                    ProcCount  = $snap.ProcCount
                    Threads    = $snap.Threads
                    Handles    = $snap.Handles
                })
                [void]$sb.AppendLine("T=${target}s (actual=$([math]::Round($el,1))s): $($snap.Line)")
                $nextCpIdx++
            }
            # 11 pulses at T=15,30,...,165s x 3 messages each = 33 PostMessage calls to OWN HWND only.
            if ($MixedInteractions -and $postedMsgs -lt $maxPostedMsgs -and $el -ge $nextInteractSec -and $el -lt $SoakSecs) {
                try {
                    $gp = Get-Process -Id $handle.Id -ErrorAction SilentlyContinue
                    if ($gp -and $gp.MainWindowHandle -ne [IntPtr]::Zero) {
                        $hwndFound = $true
                        $wmKeyDown = [uint32]0x0100
                        $wmKeyUp = [uint32]0x0101
                        $wmMouseWheel = [uint32]0x020A
                        $vkTab = [IntPtr]0x09
                        $wheelRaw = if (($postedMsgs % 2) -eq 0) { ([int](-120) -shl 16) } else { ([int](120) -shl 16) }
                        $wheelDelta = [IntPtr]$wheelRaw
                        $null = [HelixShieldsWin32Post]::PostMessage($gp.MainWindowHandle, $wmKeyDown, $vkTab, [IntPtr]::Zero)
                        $null = [HelixShieldsWin32Post]::PostMessage($gp.MainWindowHandle, $wmKeyUp, $vkTab, [IntPtr]::Zero)
                        $null = [HelixShieldsWin32Post]::PostMessage($gp.MainWindowHandle, $wmMouseWheel, $wheelDelta, [IntPtr]::Zero)
                        $postedMsgs += 3
                    }
                } catch {}
                $nextInteractSec += 15
            }
            Start-Sleep -Milliseconds 500
        }

        if ($MixedInteractions) {
            [void]$sb.AppendLine("MIXED_INTERACTIONS: hwnd_found=$hwndFound posted_messages=$postedMsgs target_messages=$maxPostedMsgs (PostMessage to own HWND only; zero focus hijack)")
        }
        $cap = Complete-TrackedCapture $handle 15000
        $bottlesLeaked = Test-Path (Join-Path $isoCwd "bottles")
        $shieldsStats = Parse-ShieldsStats $cap.StdOut
        [void]$sb.AppendLine("EXIT_CODE=$($cap.ExitCode) TIMED_OUT=$($cap.TimedOut) BOTTLES_LEAKED=$bottlesLeaked")
        [void]$sb.AppendLine("SHIELDS_SUMMARY: present=$($shieldsStats.present) rules=$($shieldsStats.active_rule_count) load_ms=$($shieldsStats.engine_load_ms) eval=$($shieldsStats.evaluated_requests) blocked=$($shieldsStats.blocked_requests) cosmetic=$($shieldsStats.cosmetic_injections) median_us=$($shieldsStats.median_match_us) p95_us=$($shieldsStats.p95_match_us)")
        if ($cap.StdOut) { [void]$sb.AppendLine("--- HELIX STDOUT ---`r`n$($cap.StdOut.TrimEnd())") }
        [void]$sb.AppendLine((Format-SoakSeriesSummary $Title $records.ToArray()))
    } finally {
        if ($handle -and -not $handle.Proc.HasExited) {
            Stop-SpawnedPidTree $handle.Id
        }
        Remove-Item -Force -Recurse -ErrorAction SilentlyContinue $isoCwd, $tempProfile
    }
    $sb.ToString() | Set-Content -Path $OutPath -Encoding UTF8
    Write-Host $sb.ToString()
}

# ==============================================================================
# Fixture & Local Server Generators (All inside isolated $tempRoot)
# ==============================================================================

function New-LocalFixtures {
    New-Item -ItemType Directory -Force -Path $fpDir | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $fpDir "static") | Out-Null
    New-Item -ItemType Directory -Force -Path $listsDir | Out-Null

    # Benign first-party assets
    Set-Content -Path (Join-Path $fpDir "static\style.css") -Encoding UTF8 -Value @"
body { font-family: system-ui, sans-serif; margin: 0; padding: 16px; background: #f7f8fa; color: #1b2230; }
header { padding-bottom: 10px; border-bottom: 2px solid #2b6cb0; margin-bottom: 14px; }
.grid { display: grid; grid-template-columns: repeat(4, 1fr); gap: 10px; }
.tile { background: #fff; border: 1px solid #d7dde8; border-radius: 6px; padding: 6px; text-align: center; }
.tile img { width: 100%; height: 80px; object-fit: cover; display: block; }
.ad-box { min-height: 20px; border: 1px dashed #c53030; margin: 6px 0; padding: 4px; }
"@
    Set-Content -Path (Join-Path $fpDir "static\app.js") -Encoding UTF8 -Value @"
window.__helixFpLoaded = true;
document.addEventListener('DOMContentLoaded', function () {
  var el = document.getElementById('fp-status');
  if (el) el.textContent = 'first_party_ok';
});
"@
    $heroSvg = '<svg xmlns="http://www.w3.org/2000/svg" width="320" height="120"><rect width="320" height="120" fill="#2b6cb0"/><text x="20" y="68" fill="#fff" font-size="22" font-family="sans-serif">First-Party Asset</text></svg>'
    Set-Content -Path (Join-Path $fpDir "static\hero.svg") -Encoding UTF8 -Value $heroSvg

    for ($i = 0; $i -lt 12; $i++) {
        $hue = ($i * 28) % 360
        $tileSvg = "<svg xmlns='http://www.w3.org/2000/svg' width='240' height='160'><rect width='240' height='160' fill='hsl($hue,55%,48%)'/><text x='18' y='88' fill='#fff' font-size='20' font-family='sans-serif'>Tile $i</text></svg>"
        Set-Content -Path (Join-Path $fpDir "static\tile_${i}.svg") -Encoding UTF8 -Value $tileSvg
    }

    # Ad-heavy local page (triggers BOTH bundled-list rules AND --shields-list 127.0.0.1:18716 rules + cosmetic targets)
    $adHeavyHtml = @"
<!doctype html>
<html>
<head>
  <meta charset="utf-8">
  <title>Helix P16 Ad-Heavy Bench</title>
  <link rel="stylesheet" href="/static/style.css">
  <script src="/static/app.js"></script>
  <script src="$urlAdBase/pagead/js/adsbygoogle.js"></script>
  <script src="$urlAdBase/ads/loader.js"></script>
  <script src="$urlAdBase/track/analytics.js"></script>
</head>
<body>
  <header><h1>Local Ad-Heavy Test Page</h1><span id="fp-status">pending</span></header>
  <main>
    <p>Benign first-party content must remain visible and functional even when Shields blocks third-party ads and trackers.</p>
    <img id="fp-hero" src="/static/hero.svg" alt="First party hero">
    <div class="ad-box"><ins class="adsbygoogle">ad-slot-ins</ins></div>
    <div id="google_ads_top" class="ad-box">google-ads-top</div>
    <div id="div-gpt-ad-slot1" class="ad-box">gpt-ad-slot</div>
    <div data-ad-slot="1001" class="ad-box">data-ad-slot</div>
    <section>
      <img src="$urlAdBase/ads/banner.png" alt="ad1">
      <img src="$urlAdBase/ads/skyscraper.png" alt="ad2">
      <img src="$urlAdBase/ads/native_1.png" alt="ad3">
      <img src="$urlAdBase/ads/native_2.png" alt="ad4">
      <img src="$urlAdBase/pixel.gif?cid=1&amp;t=1" alt="px1">
      <img src="$urlAdBase/track/pixel.png" alt="px2">
      <iframe src="$urlAdBase/adserver/frame.html" width="300" height="60"></iframe>
    </section>
  </main>
  <script>
    fetch('$urlAdBase/collect?v=1&tid=UA-TEST').catch(function(){});
    fetch('$urlAdBase/track/event?e=pageview').catch(function(){});
    fetch('$urlAdBase/ads/bid?slot=1').catch(function(){});
    if (navigator.sendBeacon) {
      try { navigator.sendBeacon('$urlAdBase/beacon/track', 'evt=load'); } catch (e) {}
    }
  </script>
</body>
</html>
"@
    Set-Content -Path (Join-Path $fpDir "ad_heavy.html") -Encoding UTF8 -Value $adHeavyHtml

    # JS-heavy local page with simulated ad/tracker script & fetch calls
    $jsHeavyHtml = @"
<!doctype html>
<html>
<head>
  <meta charset="utf-8">
  <title>Helix P16 JS-Heavy Shields Bench</title>
  <script src="$urlAdBase/pagead/js/adsbygoogle.js"></script>
  <script src="$urlAdBase/track/analytics.js"></script>
</head>
<body>
  <h1>JS-Heavy Workload with Third-Party Trackers</h1>
  <div id="out">running</div>
  <script>
    const chunks = [];
    for (let i = 0; i < 24; i++) {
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
    for (let k = 0; k < 6; k++) {
      fetch('$urlAdBase/track/event?seq=' + k).catch(function(){});
      fetch('$urlAdBase/ads/bid?seq=' + k).catch(function(){});
    }
    let sum = 0;
    for (let i = 0; i < chunks.length; i++) sum += chunks[i][0];
    document.getElementById('out').textContent = 'done:' + sum + ':mb=' + (chunks.length * 0.5);
  </script>
</body>
</html>
"@
    Set-Content -Path (Join-Path $fpDir "js_heavy.html") -Encoding UTF8 -Value $jsHeavyHtml

    # Image-grid / search-like page (benign first-party images + third-party ad/tracker pixels)
    $gridSb = New-Object System.Text.StringBuilder
    [void]$gridSb.AppendLine("<!doctype html><html><head><meta charset='utf-8'><title>Helix P16 Image Grid Bench</title><link rel='stylesheet' href='/static/style.css'><script src='/static/app.js'></script></head><body>")
    [void]$gridSb.AppendLine("<header><h1>Local Search &amp; Image Grid</h1><span id='fp-status'>pending</span></header>")
    [void]$gridSb.AppendLine("<div class='grid'>")
    for ($i = 0; $i -lt 12; $i++) {
        [void]$gridSb.AppendLine("<div class='tile'><img src='/static/tile_${i}.svg' alt='Result $i'><div>Result #$i</div></div>")
    }
    [void]$gridSb.AppendLine("</div>")
    [void]$gridSb.AppendLine("<img src='$urlAdBase/ads/banner.png' alt='sponsored'><img src='$urlAdBase/ads/native_1.png' alt='sponsored2'><img src='$urlAdBase/track/pixel.png' alt='tracker'><img src='$urlAdBase/pixel.gif?cid=grid' alt='px'>")
    [void]$gridSb.AppendLine("</body></html>")
    Set-Content -Path (Join-Path $fpDir "image_grid.html") -Encoding UTF8 -Value $gridSb.ToString()

    # 5 ordinary local site pages for C1/C2 multi-origin soaks
    for ($s = 1; $s -le 5; $s++) {
        $hsb = New-Object System.Text.StringBuilder
        [void]$hsb.Append("<!doctype html><html><head><meta charset='utf-8'><title>Local Ordinary Site $s</title><link rel='stylesheet' href='/static/style.css'></head><body>")
        [void]$hsb.Append("<header><h1>Ordinary Local Site #$s</h1><nav>Home · Docs · About</nav></header><main>")
        for ($art = 1; $art -le 8; $art++) {
            [void]$hsb.Append("<article><h2>Section $s.$art</h2><p>Deterministic local article simulating ordinary layout and reading flow for Shields soak testing.</p></article>")
        }
        [void]$hsb.Append("</main></body></html>")
        Set-Content -Path (Join-Path $fpDir "site_${s}.html") -Encoding UTF8 -Value $hsb.ToString()
    }

    # 480p video page
    $videoHtml = "<!doctype html><html><head><meta charset='utf-8'><title>Helix P16 Video 480p</title><style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:contain;display:block}</style></head><body><video src='/sample_480p.mp4' autoplay muted loop playsinline></video></body></html>"
    Set-Content -Path (Join-Path $fpDir "video_480p.html") -Encoding UTF8 -Value $videoHtml

    # Filter list 1: targeted local A/B rules (filename avoids 'host'/'privacy'/'tracker' -> ListKind::AdStandard)
    $abList = @"
! Title: Helix P16 Local A/B Test Rules
! Blocks ad/tracker endpoints on 127.0.0.1:18716 without affecting first-party 127.0.0.1:18715
||127.0.0.1:18716/ads/
||127.0.0.1:18716/track/
||127.0.0.1:18716/pagead/
||127.0.0.1:18716/adserver/
||127.0.0.1:18716/beacon/
||127.0.0.1:18716/collect
||127.0.0.1:18716/pixel.gif
##div[id^="google_ads_"]
##div[id^="div-gpt-ad"]
##ins.adsbygoogle
"@
    $abListPath = Join-Path $listsDir "ab_local_rules.txt"
    Set-Content -Path $abListPath -Encoding UTF8 -Value $abList

    # Filter list 2: multi-list realistic EasyList-style ruleset (1,800+ valid rules)
    $elSb = New-Object System.Text.StringBuilder
    [void]$elSb.AppendLine("! Title: Synthetic EasyList Multi-Bench")
    [void]$elSb.AppendLine("||127.0.0.1:18716/ads/")
    [void]$elSb.AppendLine("||127.0.0.1:18716/track/")
    [void]$elSb.AppendLine("||127.0.0.1:18716/pagead/")
    [void]$elSb.AppendLine("||127.0.0.1:18716/adserver/")
    for ($i = 1; $i -le 1200; $i++) {
        [void]$elSb.AppendLine("||ad-net-$i.example.invalid^")
    }
    for ($i = 1; $i -le 400; $i++) {
        [void]$elSb.AppendLine("||banner-cdn-$i.example.invalid^`$image,third-party")
    }
    for ($i = 1; $i -le 220; $i++) {
        [void]$elSb.AppendLine("##.helix-bench-ad-slot-$i")
    }
    $multiAdPath = Join-Path $listsDir "easylist_multi.txt"
    Set-Content -Path $multiAdPath -Encoding UTF8 -Value $elSb.ToString()

    # Filter list 3: privacy/tracking list (400+ valid rules; 'privacy' triggers ListKind::TrackingStandard)
    $epSb = New-Object System.Text.StringBuilder
    [void]$epSb.AppendLine("! Title: Synthetic EasyPrivacy Multi-Bench")
    [void]$epSb.AppendLine("||127.0.0.1:18716/beacon/")
    [void]$epSb.AppendLine("||127.0.0.1:18716/collect")
    [void]$epSb.AppendLine("||127.0.0.1:18716/pixel.gif")
    for ($i = 1; $i -le 420; $i++) {
        [void]$epSb.AppendLine("||telemetry-$i.example.invalid^`$third-party")
    }
    $multiPrivacyPath = Join-Path $listsDir "easyprivacy_multi.txt"
    Set-Content -Path $multiPrivacyPath -Encoding UTF8 -Value $epSb.ToString()

    # Filter list 4: hosts-format list (300+ valid rules; 'hosts' triggers ListKind::Hosts)
    $hoSb = New-Object System.Text.StringBuilder
    [void]$hoSb.AppendLine("# Synthetic Hosts Multi-Bench")
    for ($i = 1; $i -le 320; $i++) {
        [void]$hoSb.AppendLine("0.0.0.0 host-ad-$i.example.invalid")
    }
    $multiHostsPath = Join-Path $listsDir "hosts_multi.txt"
    Set-Content -Path $multiHostsPath -Encoding UTF8 -Value $hoSb.ToString()

    # Python dual-origin HTTP servers (18715 first-party, 18716 ad/tracker hit-counter, 18718 soak origin 2)
    $pyCode = @"
import functools
import http.server
import json
import os
import sys
import threading

FP_DIR = sys.argv[1]
PORT_FP = int(sys.argv[2])
PORT_AD = int(sys.argv[3])
PORT_O2 = int(sys.argv[4])

hits_lock = threading.Lock()
hits = {
    "total": 0,
    "ads": 0,
    "track": 0,
    "pagead": 0,
    "adserver": 0,
    "tracking_paths": 0,
    "other": 0,
}

GIF_1X1 = b"GIF89a\x01\x00\x01\x00\x80\x00\x00\x00\x00\x00\xff\xff\xff!\xf9\x04\x01\x00\x00\x00\x00,\x00\x00\x00\x00\x01\x00\x01\x00\x00\x02\x02D\x01\x00;"

class QuietSimpleHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

class AdCounterHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, format, *args):
        pass

    def _send_bytes(self, code, ctype, data):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Cache-Control", "no-store")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _record_and_respond(self):
        path = self.path.split("?", 1)[0]
        if path == "/__health":
            self._send_bytes(200, "text/plain", b"ok")
            return
        if path == "/__reset":
            with hits_lock:
                for k in hits:
                    hits[k] = 0
            self._send_bytes(200, "application/json", b'{"reset":true}')
            return
        if path == "/__hits":
            with hits_lock:
                body = json.dumps(hits).encode("utf-8")
            self._send_bytes(200, "application/json", body)
            return

        with hits_lock:
            hits["total"] += 1
            if path.startswith("/ads/"):
                hits["ads"] += 1
            elif path.startswith("/track/"):
                hits["track"] += 1
            elif path.startswith("/pagead/"):
                hits["pagead"] += 1
            elif path.startswith("/adserver/"):
                hits["adserver"] += 1
            elif path.startswith("/beacon/") or path.startswith("/collect") or path.startswith("/pixel.gif"):
                hits["tracking_paths"] += 1
            else:
                hits["other"] += 1

        if path.endswith(".js"):
            self._send_bytes(200, "application/javascript", b"window.__helixAdScriptLoaded = true;")
        elif path.endswith(".png") or path.endswith(".gif"):
            self._send_bytes(200, "image/gif", GIF_1X1)
        elif path.endswith(".html"):
            self._send_bytes(200, "text/html; charset=utf-8", b"<!doctype html><html><body>ad-frame</body></html>")
        else:
            self._send_bytes(200, "text/plain", b"ok")

    def do_GET(self):
        self._record_and_respond()

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0") or "0")
        if length > 0:
            self.rfile.read(min(length, 65536))
        self._record_and_respond()

def serve(srv):
    srv.serve_forever()

fp_handler = functools.partial(QuietSimpleHandler, directory=FP_DIR)
srv_fp = http.server.ThreadingHTTPServer(("127.0.0.1", PORT_FP), fp_handler)
srv_ad = http.server.ThreadingHTTPServer(("127.0.0.1", PORT_AD), AdCounterHandler)
srv_o2 = http.server.ThreadingHTTPServer(("127.0.0.1", PORT_O2), fp_handler)

for srv in (srv_fp, srv_ad, srv_o2):
    t = threading.Thread(target=serve, args=(srv,), daemon=True)
    t.start()

print("SERVERS_READY", flush=True)
try:
    threading.Event().wait()
except KeyboardInterrupt:
    pass
"@
    Set-Content -Path $serverScript -Encoding UTF8 -Value $pyCode

    return [pscustomobject]@{
        AbListPath       = $abListPath
        MultiAdPath      = $multiAdPath
        MultiPrivacyPath = $multiPrivacyPath
        MultiHostsPath   = $multiHostsPath
    }
}

# ==============================================================================
# Main Execution
# ==============================================================================

if (-not (Test-Path $ExePath)) {
    Write-Error "Missing Release binary: $ExePath"
    exit 1
}

try {
    $fixtures = New-LocalFixtures
    $serverHandle = Start-TrackedProcess -FilePath "python.exe" -ArgList @($serverScript, $fpDir, "$portFp", "$portAd", "$portOrigin2") -CreateNoWindow
    $serverProc = $serverHandle.Proc

    # Wait for ad server health endpoint
    $serverReady = $false
    for ($attempt = 0; $attempt -lt 30; $attempt++) {
        try {
            $resp = Invoke-RestMethod -Uri "$urlAdBase/__health" -Method Get -TimeoutSec 2 -ErrorAction Stop
            if ($resp -eq "ok") { $serverReady = $true; break }
        } catch {
            Start-Sleep -Milliseconds 200
        }
    }
    if (-not $serverReady) {
        throw "Local A/B HTTP servers failed to become ready on ports $portFp/$portAd/$portOrigin2"
    }

    $urlAdHeavy = "$urlFpBase/ad_heavy.html"
    $urlJsHeavy = "$urlFpBase/js_heavy.html"
    $urlImgGrid = "$urlFpBase/image_grid.html"
    $urlVideo480 = "$urlFpBase/video_480p.html"
    $adTabs5 = 1..5 | ForEach-Object { "$urlFpBase/ad_heavy.html?tab=$_" }
    $multiOriginUrls = @(
        "http://127.0.0.1:$portFp/site_1.html",
        "http://localhost:$portFp/site_2.html",
        "http://127.0.0.1:$portOrigin2/site_3.html",
        "http://localhost:$portOrigin2/site_4.html",
        "http://127.0.0.1:$portFp/site_5.html"
    )
    $multiListArgs = @(
        "--shields-list", $fixtures.MultiAdPath,
        "--shields-list", $fixtures.MultiPrivacyPath,
        "--shields-list", $fixtures.MultiHostsPath
    )
    $abListArgs = @("--shields-list", $fixtures.AbListPath)

    # --------------------------------------------------------------------------
    # SECTION A — Controlled A/B Benchmarks (Scenarios A–I)
    # --------------------------------------------------------------------------
    if (-not $SkipAbBench) {
        Write-Host "=== SECTION A: CONTROLLED SHIELDS A/B BENCHMARKS (SCENARIOS A-I) ==="
        $abTxtPath = Join-Path $OutDir "shields_ab_bench.txt"
        $abJsonPath = Join-Path $OutDir "shields_ab_bench.json"
        $abResults = @()
        $abSb = New-Object System.Text.StringBuilder
        $abBottlesLeaked = 0

        [void]$abSb.AppendLine("=== PHASE 16 SHIELDS CONTROLLED A/B BENCHMARK (SCENARIOS A-I) ===")
        [void]$abSb.AppendLine("TIMESTAMP_UTC=$((Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'))")
        [void]$abSb.AppendLine("EXE=$ExePath")
        [void]$abSb.AppendLine("FIRST_PARTY_ORIGIN=$urlFpBase AD_TRACKER_ORIGIN=$urlAdBase")
        [void]$abSb.AppendLine("MODE=-M --headless --private --user-data-dir <temp> --width 1280 --height 800")
        [void]$abSb.AppendLine("YOUTUBE_NOTE=HTML shell and essential endpoint check only; MSE/EME/DRM playback is NOT claimed here.")
        [void]$abSb.AppendLine("")

        $scenarios = @(
            @{ id = "A_DISABLED_AD_HEAVY";           group = "A"; mode = "off";       urls = @($urlAdHeavy);  extra = @("--disable-shields");                         reset = $true;  closeMs = 4000; timeoutMs = 20000; tree = $true;  sampleSec = 2 },
            @{ id = "B_DEFAULT_BUNDLED_AD_HEAVY";    group = "B"; mode = "on";        urls = @($urlAdHeavy);  extra = @();                                          reset = $true;  closeMs = 4000; timeoutMs = 20000; tree = $true;  sampleSec = 2 },
            @{ id = "C_MULTI_LIST_AD_HEAVY";         group = "C"; mode = "on_multi";  urls = @($urlAdHeavy);  extra = $multiListArgs;                               reset = $true;  closeMs = 4500; timeoutMs = 25000; tree = $true;  sampleSec = 2 },
            @{ id = "D_5TABS_AD_HEAVY_OFF";          group = "D"; mode = "off";       urls = $adTabs5;        extra = @("--disable-shields");                         reset = $true;  closeMs = 5000; timeoutMs = 25000; tree = $true;  sampleSec = 3 },
            @{ id = "D_5TABS_AD_HEAVY_ON";           group = "D"; mode = "on_ab";     urls = $adTabs5;        extra = $abListArgs;                                  reset = $true;  closeMs = 5000; timeoutMs = 25000; tree = $true;  sampleSec = 3 },
            @{ id = "E_JS_HEAVY_OFF";                group = "E"; mode = "off";       urls = @($urlJsHeavy);  extra = @("--disable-shields");                         reset = $true;  closeMs = 4500; timeoutMs = 25000; tree = $true;  sampleSec = 2 },
            @{ id = "E_JS_HEAVY_ON";                 group = "E"; mode = "on_ab";     urls = @($urlJsHeavy);  extra = $abListArgs;                                  reset = $true;  closeMs = 4500; timeoutMs = 25000; tree = $true;  sampleSec = 2 },
            @{ id = "F_IMAGE_GRID_OFF";              group = "F"; mode = "off";       urls = @($urlImgGrid);  extra = @("--disable-shields");                         reset = $true;  closeMs = 4000; timeoutMs = 20000; tree = $true;  sampleSec = 2 },
            @{ id = "F_IMAGE_GRID_ON";               group = "F"; mode = "on_ab";     urls = @($urlImgGrid);  extra = $abListArgs;                                  reset = $true;  closeMs = 4000; timeoutMs = 20000; tree = $true;  sampleSec = 2 },
            @{ id = "G_YOUTUBE_OFF";                 group = "G"; mode = "off";       urls = @("https://www.youtube.com/"); extra = @("--disable-shields");           reset = $false; closeMs = 4500; timeoutMs = 25000; tree = $true;  sampleSec = 3 },
            @{ id = "G_YOUTUBE_ON";                  group = "G"; mode = "on";        urls = @("https://www.youtube.com/"); extra = @();                            reset = $false; closeMs = 4500; timeoutMs = 25000; tree = $true;  sampleSec = 3 },
            @{ id = "H_LIST_OVERHEAD_DEFAULT";       group = "H"; mode = "on";        urls = @($urlAdHeavy);  extra = @();                                          reset = $true;  closeMs = 3500; timeoutMs = 20000; tree = $true;  sampleSec = 2 },
            @{ id = "H_LIST_OVERHEAD_AB_SMALL";      group = "H"; mode = "on_ab";     urls = @($urlAdHeavy);  extra = $abListArgs;                                  reset = $true;  closeMs = 3500; timeoutMs = 20000; tree = $true;  sampleSec = 2 },
            @{ id = "H_LIST_OVERHEAD_MULTI_2K";      group = "H"; mode = "on_multi";  urls = @($urlAdHeavy);  extra = $multiListArgs;                               reset = $true;  closeMs = 3500; timeoutMs = 25000; tree = $true;  sampleSec = 2 },
            @{ id = "I_IDLE_15S_AFTER_FILTER_OFF";   group = "I"; mode = "off";       urls = @($urlAdHeavy);  extra = @("--disable-shields");                         reset = $true;  closeMs = 15000; timeoutMs = 25000; tree = $true; sampleSec = 13 },
            @{ id = "I_IDLE_15S_AFTER_FILTER_ON";    group = "I"; mode = "on_ab";     urls = @($urlAdHeavy);  extra = $abListArgs;                                  reset = $true;  closeMs = 15000; timeoutMs = 25000; tree = $true; sampleSec = 13 }
        )

        foreach ($sc in $scenarios) {
            Write-Host "  Running $($sc.id) ..."
            $run = Invoke-HelixIsolatedRun `
                -Label $sc.id `
                -Urls $sc.urls `
                -ExtraArgs $sc.extra `
                -RunTimeoutMs $sc.timeoutMs `
                -RunAutoCloseMs $sc.closeMs `
                -MeasureTree:$sc.tree `
                -SampleAfterSec $sc.sampleSec `
                -ResetAdHits:$sc.reset

            if ($run.BottlesLeaked) { $abBottlesLeaked++ }
            $p = $run.Parsed
            $sh = $p.Shields
            $cpuStr = if ($run.TreeSnap -and $null -ne $run.TreeSnap.CpuPct) { $run.TreeSnap.CpuPct } else { $null }
            $hitsObj = if ($run.AdHits) {
                [ordered]@{
                    total          = [int]$run.AdHits.total
                    ads            = [int]$run.AdHits.ads
                    track          = [int]$run.AdHits.track
                    pagead         = [int]$run.AdHits.pagead
                    adserver       = [int]$run.AdHits.adserver
                    tracking_paths = [int]$run.AdHits.tracking_paths
                    other          = [int]$run.AdHits.other
                }
            } else { $null }

            $row = [ordered]@{
                id                  = $sc.id
                group               = $sc.group
                mode                = $sc.mode
                exit_code           = $run.ExitCode
                timed_out           = $run.TimedOut
                status              = $p.Status
                title               = $p.Title
                final_url           = $p.FinalUrl
                init_ms             = $p.InitMs
                elapsed_ms          = $p.ElapsedMs
                wall_ms             = $run.WallMs
                private_B           = $p.PrivateB
                ws_B                = $p.WsB
                private_MB          = [math]::Round($p.PrivateB / 1MB, 2)
                ws_MB               = [math]::Round($p.WsB / 1MB, 2)
                tree_cpu_pct        = $cpuStr
                tree_priv_MB        = if ($run.TreeSnap) { $run.TreeSnap.PrivMB } else { $null }
                tree_ws_MB          = if ($run.TreeSnap) { $run.TreeSnap.WsMB } else { $null }
                shields_present     = $sh.present
                engine_load_ms      = $sh.engine_load_ms
                active_rule_count   = $sh.active_rule_count
                evaluated_requests  = $sh.evaluated_requests
                blocked_requests    = $sh.blocked_requests
                cosmetic_injections = $sh.cosmetic_injections
                median_match_us     = $sh.median_match_us
                p95_match_us        = $sh.p95_match_us
                blocked_by_type     = $sh.blocked_by_type
                blocked_by_site     = $sh.blocked_by_site
                server_ad_hits      = $hitsObj
                textLen             = $p.TextLen
                elems               = $p.Elems
                console_errors      = $p.ConsoleErrors
                bottles_leaked      = $run.BottlesLeaked
                note                = if ($sc.group -eq "G") { "YouTube shell/endpoints only; MSE/EME playback not claimed." } else { "" }
            }
            $abResults += $row

            $hitTxt = if ($hitsObj) { "srv_hits=$($hitsObj.total)(ads=$($hitsObj.ads),trk=$($hitsObj.track),pg=$($hitsObj.pagead),as=$($hitsObj.adserver),tp=$($hitsObj.tracking_paths))" } else { "srv_hits=N/A" }
            $cpuTxt = if ($null -ne $cpuStr) { "${cpuStr}%" } else { "N/A" }
            $line = "[$($sc.id)] exit=$($run.ExitCode) status=$($p.Status) priv_B=$($p.PrivateB) ws_B=$($p.WsB) cpu=$cpuTxt rules=$($sh.active_rule_count) load_ms=$($sh.engine_load_ms) eval=$($sh.evaluated_requests) blocked=$($sh.blocked_requests) cos=$($sh.cosmetic_injections) med_us=$($sh.median_match_us) p95_us=$($sh.p95_match_us) $hitTxt textLen=$($p.TextLen) elems=$($p.Elems) console_err=$($p.ConsoleErrors) bottles_leaked=$($run.BottlesLeaked)"
            Write-Host "    $line"
            [void]$abSb.AppendLine($line)
            Start-Sleep -Milliseconds 300
        }

        [void]$abSb.AppendLine("")
        [void]$abSb.AppendLine("BOTTLES_LEAKED_SCENARIOS=$abBottlesLeaked")
        $abSb.ToString() | Set-Content -Path $abTxtPath -Encoding UTF8
        $abResults | ConvertTo-Json -Depth 6 | Set-Content -Path $abJsonPath -Encoding UTF8
        Write-Host "SAVED_AB_TXT=$abTxtPath"
        Write-Host "SAVED_AB_JSON=$abJsonPath"
    }

    # --------------------------------------------------------------------------
    # SECTION B — Real-World 11-Site Compatibility Regression (ON vs OFF) + Allowlist
    # --------------------------------------------------------------------------
    if (-not $SkipCompat) {
        Write-Host "=== SECTION B: 11-SITE COMPATIBILITY REGRESSION (SHIELDS ON vs OFF) + ALLOWLIST ==="
        $compatTxtPath = Join-Path $OutDir "shields_compat_results.txt"
        $compatJsonPath = Join-Path $OutDir "shields_compat_results.json"
        $compatResults = @()
        $compatSb = New-Object System.Text.StringBuilder
        $compatBottlesLeaked = 0

        [void]$compatSb.AppendLine("=== PHASE 16 SHIELDS 11-SITE COMPATIBILITY REGRESSION (ON vs OFF + ALLOWLIST) ===")
        [void]$compatSb.AppendLine("TIMESTAMP_UTC=$((Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'))")
        [void]$compatSb.AppendLine("EXE=$ExePath")
        [void]$compatSb.AppendLine("MODE=-M --headless --private --user-data-dir <temp> --width 1280 --height 800 --timeout-ms $TimeoutMs --auto-close-ms $AutoCloseMs")
        [void]$compatSb.AppendLine("SECURITY_NOTE=Zero login/auth, CAPTCHA, or anti-bot gate bypasses attempted.")
        [void]$compatSb.AppendLine("")

        $sites = @(
            @{ id = "google_search";     category = "search";     url = "https://www.google.com/" },
            @{ id = "youtube";           category = "video";      url = "https://www.youtube.com/" },
            @{ id = "github";            category = "dev";        url = "https://github.com/" },
            @{ id = "discord";           category = "chat";       url = "https://discord.com/" },
            @{ id = "wikipedia";         category = "knowledge";  url = "https://en.wikipedia.org/wiki/Rust_(programming_language)" },
            @{ id = "reddit";            category = "forum";      url = "https://www.reddit.com/" },
            @{ id = "duckduckgo_images"; category = "search";     url = "https://duckduckgo.com/?q=rust+programming&iax=images&ia=images" },
            @{ id = "microsoft";         category = "enterprise"; url = "https://www.microsoft.com/" },
            @{ id = "amazon";            category = "ecommerce";  url = "https://www.amazon.com/" },
            @{ id = "bbc_news";          category = "news";       url = "https://www.bbc.com/news" },
            @{ id = "gmail";             category = "email";      url = "https://mail.google.com/" }
        )

        foreach ($s in $sites) {
            foreach ($mode in @("on", "off")) {
                $extra = if ($mode -eq "off") { @("--disable-shields") } else { @() }
                $pngFile = Join-Path $ShotDir "$($s.id)_${mode}.png"
                Write-Host "  [$($s.id)_$mode] $($s.url)"
                $run = Invoke-HelixIsolatedRun `
                    -Label "$($s.id)_$mode" `
                    -Urls @($s.url) `
                    -ExtraArgs $extra `
                    -RunTimeoutMs $TimeoutMs `
                    -RunAutoCloseMs $AutoCloseMs `
                    -ScreenshotPath $pngFile

                if ($run.BottlesLeaked) { $compatBottlesLeaked++ }
                $p = $run.Parsed
                $sh = $p.Shields
                $verdict = Get-CompatClassification `
                    -TimedOut $run.TimedOut `
                    -ExitCode $run.ExitCode `
                    -Status $p.Status `
                    -FinalUrl $p.FinalUrl `
                    -Title $p.Title `
                    -ErrorText $p.ErrorLine `
                    -TextLen $p.TextLen `
                    -Elems $p.Elems `
                    -Scripts $p.Scripts `
                    -PngBytes $run.PngBytes `
                    -ShotSource $p.ShotSource `
                    -ConsoleErrors $p.ConsoleErrors

                $row = [ordered]@{
                    id                  = $s.id
                    category            = $s.category
                    mode                = $mode
                    requested_url       = $s.url
                    final_url           = $p.FinalUrl
                    classification      = $verdict.cls
                    reason              = $verdict.reason
                    exit_code           = $run.ExitCode
                    status              = $p.Status
                    title               = $p.Title
                    textLen             = $p.TextLen
                    elems               = $p.Elems
                    console_errors      = $p.ConsoleErrors
                    console_warns       = $p.ConsoleWarns
                    evaluated_requests  = $sh.evaluated_requests
                    blocked_requests    = $sh.blocked_requests
                    cosmetic_injections = $sh.cosmetic_injections
                    median_match_us     = $sh.median_match_us
                    p95_match_us        = $sh.p95_match_us
                    active_rule_count   = $sh.active_rule_count
                    engine_load_ms      = $sh.engine_load_ms
                    private_MB          = [math]::Round($p.PrivateB / 1MB, 2)
                    ws_MB               = [math]::Round($p.WsB / 1MB, 2)
                    bottles_leaked      = $run.BottlesLeaked
                    png_bytes           = $run.PngBytes
                    shot_source         = $p.ShotSource
                    server_ad_hits      = $null
                    probe               = $p.ProbeObj
                    error               = $p.ErrorLine
                }
                $compatResults += $row

                $line = "[$($s.id)_$mode] class=$($verdict.cls) reason=$($verdict.reason) exit=$($run.ExitCode) status=$($p.Status) title=`"$($p.Title)`" url=$($p.FinalUrl) textLen=$($p.TextLen) elems=$($p.Elems) console_err=$($p.ConsoleErrors) eval=$($sh.evaluated_requests) blocked=$($sh.blocked_requests) med_us=$($sh.median_match_us) p95_us=$($sh.p95_match_us) cos=$($sh.cosmetic_injections) priv_MB=$($row.private_MB) ws_MB=$($row.ws_MB) bottles_leaked=$($run.BottlesLeaked) png_B=$($run.PngBytes)"
                Write-Host "    $line"
                [void]$compatSb.AppendLine($line)
                Start-Sleep -Milliseconds 300
            }
        }

        # Targeted allowlist check (--shields-allow 127.0.0.1 on local ad-heavy page)
        Write-Host "  [local_allowlist_check] Comparing enforced vs --shields-allow 127.0.0.1"
        $enforcedRun = Invoke-HelixIsolatedRun `
            -Label "local_allowlist_enforced" `
            -Urls @($urlAdHeavy) `
            -ExtraArgs $abListArgs `
            -RunTimeoutMs 20000 `
            -RunAutoCloseMs 4000 `
            -ResetAdHits
        $allowRun = Invoke-HelixIsolatedRun `
            -Label "local_allowlist_bypassed" `
            -Urls @($urlAdHeavy) `
            -ExtraArgs ($abListArgs + @("--shields-allow", "127.0.0.1")) `
            -RunTimeoutMs 20000 `
            -RunAutoCloseMs 4000 `
            -ResetAdHits

        $allowPass = ($enforcedRun.ExitCode -eq 0 -and $allowRun.ExitCode -eq 0 -and
            $enforcedRun.Parsed.Shields.blocked_requests -gt 0 -and
            $allowRun.Parsed.Shields.blocked_requests -eq 0 -and
            $allowRun.AdHits.total -gt $enforcedRun.AdHits.total)

        foreach ($item in @(
            @{ id = "local_allowlist_enforced"; mode = "enforced";  run = $enforcedRun },
            @{ id = "local_allowlist_allowed";  mode = "allowlist"; run = $allowRun }
        )) {
            $r = $item.run
            if ($r.BottlesLeaked) { $compatBottlesLeaked++ }
            $p = $r.Parsed
            $sh = $p.Shields
            $hitsObj = [ordered]@{
                total          = [int]$r.AdHits.total
                ads            = [int]$r.AdHits.ads
                track          = [int]$r.AdHits.track
                pagead         = [int]$r.AdHits.pagead
                adserver       = [int]$r.AdHits.adserver
                tracking_paths = [int]$r.AdHits.tracking_paths
                other          = [int]$r.AdHits.other
            }
            $row = [ordered]@{
                id                  = $item.id
                category            = "allowlist_check"
                mode                = $item.mode
                requested_url       = $urlAdHeavy
                final_url           = $p.FinalUrl
                classification      = if ($allowPass) { "PASS" } else { "FAIL" }
                reason              = if ($allowPass) { "allowlist_passed_requests" } else { "allowlist_expectation_not_met" }
                exit_code           = $r.ExitCode
                status              = $p.Status
                title               = $p.Title
                textLen             = $p.TextLen
                elems               = $p.Elems
                console_errors      = $p.ConsoleErrors
                console_warns       = $p.ConsoleWarns
                evaluated_requests  = $sh.evaluated_requests
                blocked_requests    = $sh.blocked_requests
                cosmetic_injections = $sh.cosmetic_injections
                median_match_us     = $sh.median_match_us
                p95_match_us        = $sh.p95_match_us
                active_rule_count   = $sh.active_rule_count
                engine_load_ms      = $sh.engine_load_ms
                private_MB          = [math]::Round($p.PrivateB / 1MB, 2)
                ws_MB               = [math]::Round($p.WsB / 1MB, 2)
                bottles_leaked      = $r.BottlesLeaked
                png_bytes           = 0
                shot_source         = ""
                server_ad_hits      = $hitsObj
                probe               = $p.ProbeObj
                error               = $p.ErrorLine
            }
            $compatResults += $row
            $line = "[$($item.id)] class=$($row.classification) exit=$($r.ExitCode) eval=$($sh.evaluated_requests) blocked=$($sh.blocked_requests) srv_hits=$($hitsObj.total)(ads=$($hitsObj.ads),trk=$($hitsObj.track)) cos=$($sh.cosmetic_injections) bottles_leaked=$($r.BottlesLeaked)"
            Write-Host "    $line"
            [void]$compatSb.AppendLine($line)
        }

        [void]$compatSb.AppendLine("")
        [void]$compatSb.AppendLine("=== SUMMARY ===")
        [void]$compatSb.AppendLine("ALLOWLIST_CHECK=$(if ($allowPass) { 'PASS' } else { 'FAIL' })")
        [void]$compatSb.AppendLine("BOTTLES_LEAKED_RUNS=$compatBottlesLeaked")

        $compatSb.ToString() | Set-Content -Path $compatTxtPath -Encoding UTF8
        $compatResults | ConvertTo-Json -Depth 6 | Set-Content -Path $compatJsonPath -Encoding UTF8
        Write-Host "SAVED_COMPAT_TXT=$compatTxtPath"
        Write-Host "SAVED_COMPAT_JSON=$compatJsonPath"
    }

    # --------------------------------------------------------------------------
    # SECTION C — Affected Strictly 180-Second Soak Tests (Shields ENABLED)
    # --------------------------------------------------------------------------
    if (-not $SkipSoaks) {
        Write-Host "=== SECTION C: STRICTLY 180-SECOND SOAK TESTS (SHIELDS ENABLED + --private) ==="

        # Generate sample_480p.mp4 once via media_benchmark.exe --save-mp4 inside temp $fpDir
        $mp4_480 = Join-Path $fpDir "sample_480p.mp4"
        if (Test-Path $MediaBenchExe) {
            Write-Host "  Generating 480p MP4 fixture once via media_benchmark.exe --save-mp4 ..."
            $g480 = Invoke-ExternalCaptured $MediaBenchExe @($ExePath, "--save-mp4", $mp4_480, "854", "480", "3") 60
            Write-Host "  480p fixture exit=$($g480.ExitCode): $($g480.StdOut.Trim())"
        } else {
            Write-Warning "media_benchmark.exe not found at $MediaBenchExe; C2 video tab may not have sample_480p.mp4."
        }

        Write-Host "  C1: Browser Idle Soak (180s, 5 multi-origin tabs, Shields enabled) ..."
        Run-ShieldsSoak180s `
            -Title "BROWSER_IDLE_SHIELDS_180S" `
            -Urls $multiOriginUrls `
            -OutPath (Join-Path $OutDir "soak_idle_shields_180s.txt")

        Write-Host "  C2: Mixed Workload Soak (180s, 5 multi-origin tabs + 480p video + 33 PostMessage, Shields enabled) ..."
        $mixedUrls = $multiOriginUrls + @($urlVideo480)
        Run-ShieldsSoak180s `
            -Title "MIXED_WORKLOAD_SHIELDS_180S" `
            -Urls $mixedUrls `
            -OutPath (Join-Path $OutDir "soak_mixed_shields_180s.txt") `
            -MixedInteractions
    }
} finally {
    if ($serverProc -and -not $serverProc.HasExited) {
        Stop-SpawnedPidTree ([int]$serverProc.Id)
    }
    $leftoverSpawned = 0
    foreach ($sp in $script:SpawnedPids) {
        $alive = Get-Process -Id $sp -ErrorAction SilentlyContinue
        if ($alive) {
            Stop-SpawnedPidTree $sp
            Start-Sleep -Milliseconds 150
            if (Get-Process -Id $sp -ErrorAction SilentlyContinue) {
                $leftoverSpawned++
            }
        }
    }
    Remove-Item -Recurse -Force $tempRoot -ErrorAction SilentlyContinue
    Write-Host "LEFTOVER_HELIX=$leftoverSpawned"
}
