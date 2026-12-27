# Phase 16.2 — 12-Site Real-World Compatibility Matrix & Fair Brave Stable vs Helix Benchmark (A-M)
# Windows PowerShell 5.1 compatible (NO && / ||, uses System.Diagnostics.ProcessStartInfo).
#
# STRICT SAFETY & HONESTY RULES:
#   - Strict `--private --user-data-dir <temp>` isolation for Helix (isolated CWD too).
#   - Separate temp `--user-data-dir <temp>` for Brave Stable (NEVER touch user's personal Brave profile).
#   - Tracks and kills ONLY PIDs spawned by this script; verifies LEFTOVER_HELIX=0 on exit.
#   - Checks repo `bottles/` count before/after (`BOTTLES_LEAKED=0`).
#   - Zero login/auth, CAPTCHA, or anti-bot bypass.
#   - Unmeasured metrics are recorded honestly as `null` / `"N/A"` or `NOT_TESTED`.

param(
    [switch]$SkipCompat,
    [switch]$SkipBench,
    [switch]$SkipBrave,
    [string]$ExePath = "crates\helix-servo-shell\target\release\helix-servo.exe",
    [string]$BravePath = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
    [string]$OutDir = "docs\phase-16.2\data",
    [string]$ShotDir = "docs\phase-16.2\screenshots\compat",
    [int]$TimeoutMs = 25000,
    [int]$AutoCloseMs = 3500
)

$ErrorActionPreference = "Continue"
$repoRoot = Split-Path -Parent $PSScriptRoot

function Resolve-RepoPath {
    param([string]$PathValue)
    if ([string]::IsNullOrWhiteSpace($PathValue)) { return $PathValue }
    if ([System.IO.Path]::IsPathRooted($PathValue)) { return $PathValue }
    return (Join-Path $repoRoot $PathValue)
}

$ExePath = Resolve-RepoPath $ExePath
$OutDir = Resolve-RepoPath $OutDir
$ShotDir = Resolve-RepoPath $ShotDir

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path $ShotDir | Out-Null

# Auto-detect Brave Stable if default path does not exist.
if (-not (Test-Path $BravePath)) {
    $candidates = @(
        "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
        "C:\Program Files (x86)\BraveSoftware\Brave-Browser\Application\brave.exe",
        (Join-Path $env:LOCALAPPDATA "BraveSoftware\Brave-Browser\Application\brave.exe")
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) {
            $BravePath = $c
            break
        }
    }
}

$bottlesDir = Join-Path $repoRoot "bottles"
function Get-BottlesFileCount {
    if (-not (Test-Path $bottlesDir)) { return 0 }
    return @(Get-ChildItem -Path $bottlesDir -Recurse -File -ErrorAction SilentlyContinue).Count
}

$bottlesBefore = Get-BottlesFileCount
$script:SpawnedPids = New-Object System.Collections.Generic.List[int]
$script:TempDirsToClean = New-Object System.Collections.Generic.List[string]

function Format-ProcessArg {
    param([string]$Value)
    if ($null -eq $Value -or $Value.Length -eq 0) { return '""' }
    if ($Value -notmatch '[\s"]') { return $Value }
    $escaped = $Value -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Join-ProcessArgs {
    param([string[]]$ArgList)
    if (-not $ArgList -or $ArgList.Count -eq 0) { return "" }
    return (($ArgList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
}

function Register-SpawnedPid {
    param([int]$ProcId)
    if ($ProcId -gt 0 -and -not $script:SpawnedPids.Contains($ProcId)) {
        [void]$script:SpawnedPids.Add($ProcId)
    }
}

function Stop-SpawnedPidTree {
    param([int]$ProcId)
    if ($ProcId -le 0) { return }
    & taskkill.exe /PID $ProcId /T /F 2>$null | Out-Null
}

function Get-DescendantProcessIds {
    param([int]$RootPid)
    $result = New-Object System.Collections.Generic.List[int]
    if ($RootPid -le 0) { return $result }
    try {
        $all = @(Get-CimInstance -ClassName Win32_Process -Property ProcessId, ParentProcessId -ErrorAction SilentlyContinue)
        $queue = New-Object System.Collections.Generic.Queue[int]
        $seen = New-Object System.Collections.Generic.HashSet[int]
        $queue.Enqueue($RootPid)
        [void]$seen.Add($RootPid)
        while ($queue.Count -gt 0) {
            $cur = $queue.Dequeue()
            [void]$result.Add($cur)
            foreach ($p in $all) {
                $ppid = [int]$p.ParentProcessId
                $cid = [int]$p.ProcessId
                if ($ppid -eq $cur -and -not $seen.Contains($cid)) {
                    [void]$seen.Add($cid)
                    $queue.Enqueue($cid)
                }
            }
        }
    } catch {
        [void]$result.Add($RootPid)
    }
    return $result
}

function Sample-ProcessTreeMetrics {
    param([int]$RootPid)
    $pids = Get-DescendantProcessIds -RootPid $RootPid
    $procCount = 0
    $privateBytes = [int64]0
    $workingSetBytes = [int64]0
    $cpuSeconds = [double]0.0
    $livePids = New-Object System.Collections.Generic.List[int]

    foreach ($id in $pids) {
        try {
            $pr = Get-Process -Id $id -ErrorAction Stop
            $procCount++
            $privateBytes += [int64]$pr.PrivateMemorySize64
            $workingSetBytes += [int64]$pr.WorkingSet64
            try { $cpuSeconds += [double]$pr.TotalProcessorTime.TotalSeconds } catch { }
            [void]$livePids.Add($id)
        } catch {
            # Process exited between snapshot and query.
        }
    }

    $gpuPct = $null
    if ($livePids.Count -gt 0) {
        try {
            $patternList = @($livePids | ForEach-Object { "pid_${_}_" })
            $counters = Get-Counter -Counter "\GPU Engine(*)\Utilization Percentage" -ErrorAction Stop
            $sum = [double]0.0
            $matched = $false
            foreach ($sample in $counters.CounterSamples) {
                foreach ($pat in $patternList) {
                    if ($sample.InstanceName -like "*$pat*") {
                        $sum += [double]$sample.CookedValue
                        $matched = $true
                        break
                    }
                }
            }
            if ($matched) { $gpuPct = [math]::Round($sum, 2) }
        } catch {
            $gpuPct = $null
        }
    }

    return [ordered]@{
        process_count     = $procCount
        private_bytes     = $privateBytes
        working_set_bytes = $workingSetBytes
        cpu_seconds       = [math]::Round($cpuSeconds, 4)
        gpu_pct           = $gpuPct
    }
}

function New-TempDir {
    param([string]$Prefix)
    $id = [System.Guid]::NewGuid().ToString("N").Substring(0, 8)
    $dir = Join-Path $env:TEMP "${Prefix}_${id}"
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    [void]$script:TempDirsToClean.Add($dir)
    return $dir
}

function Remove-TempDirsSafe {
    foreach ($d in $script:TempDirsToClean) {
        if ($d -and (Test-Path $d)) {
            Remove-Item -Path $d -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

function Get-CompatClassification {
    param(
        [bool]$BinaryExists,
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

    if (-not $BinaryExists) {
        return @{ cls = "NOT_TESTED"; reason = "missing_release_binary" }
    }
    if ($TimedOut) {
        return @{ cls = "FAIL"; reason = "process_timeout_killed" }
    }
    if ($ExitCode -ne 0) {
        return @{ cls = "FAIL"; reason = "nonzero_exit_$ExitCode" }
    }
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
    if ($Status -eq "complete" -and $TextLen -lt 20) {
        return @{ cls = "PARTIAL"; reason = "minimal_dom_text" }
    }
    return @{ cls = "FAIL"; reason = "incomplete_status_$Status" }
}

function Invoke-HelixCompatSite {
    param(
        [hashtable]$Site,
        [string]$BinaryPath,
        [string]$ScreenshotDir,
        [int]$LoadTimeoutMs,
        [int]$CloseDelayMs
    )

    $pngFile = Join-Path $ScreenshotDir "$($Site.name).png"
    $isoCwd = New-TempDir -Prefix "hx162_cwd_$($Site.name)"
    $tempProfile = New-TempDir -Prefix "hx162_ud_$($Site.name)"
    $metricsFile = Join-Path $isoCwd "metrics.json"

    if (-not (Test-Path $BinaryPath)) {
        return [ordered]@{
            name            = $Site.name
            category        = $Site.category
            requested_url   = $Site.url
            final_url       = ""
            classification  = "NOT_TESTED"
            reason          = "missing_release_binary"
            exit_code       = -1
            status          = "not_tested"
            elapsed_ms      = $null
            console_errors  = 0
            scroll_check    = "NOT_TESTED"
            screenshot_path = $pngFile
            png_bytes       = 0
            shot_source     = ""
            bottles_leaked  = $false
            probe           = $null
            error           = "Release binary missing: $BinaryPath"
        }
    }

    if (Test-Path $pngFile) { Remove-Item -Force $pngFile -ErrorAction SilentlyContinue }

    $probeExpr = "(()=>{var sh=document.documentElement?document.documentElement.scrollHeight:0;var ih=window.innerHeight||0;var canScroll=sh>ih+10;var y0=window.scrollY||0;if(canScroll){try{window.scrollTo(0,Math.min(300,sh-ih));}catch(e){}}var y1=window.scrollY||0;if(canScroll){try{window.scrollTo(0,y0);}catch(e){}}return JSON.stringify({url:location.href,title:document.title,ready:document.readyState,textLen:document.body?document.body.innerText.trim().length:0,elems:document.querySelectorAll('*').length,scripts:document.scripts.length,scrollHeight:sh,innerHeight:ih,canScroll:canScroll,scrollDelta:Math.round(y1-y0)});})()"

    $argList = @(
        "-M", "--headless", "--private",
        "--user-data-dir", $tempProfile,
        "--width", "1280", "--height", "800",
        "--timeout-ms", "$LoadTimeoutMs",
        "--auto-close-ms", "$CloseDelayMs",
        "--metrics-json", $metricsFile,
        "--probe-js", $probeExpr,
        "--screenshot", $pngFile,
        $Site.url
    )

    $timedOut = $false
    $exitCode = -1
    $stdoutText = ""
    $stderrText = ""
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = $null
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $BinaryPath
        $psi.Arguments = Join-ProcessArgs -ArgList $argList
        $psi.WorkingDirectory = $isoCwd
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
        $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8

        $proc = New-Object System.Diagnostics.Process
        $proc.StartInfo = $psi
        [void]$proc.Start()
        Register-SpawnedPid -ProcId ([int]$proc.Id)

        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $waitMs = $LoadTimeoutMs + $CloseDelayMs + 15000
        if (-not $proc.WaitForExit($waitMs)) {
            $timedOut = $true
            Stop-SpawnedPidTree -ProcId ([int]$proc.Id)
            Start-Sleep -Milliseconds 300
        } else {
            $proc.WaitForExit()
            $exitCode = [int]$proc.ExitCode
        }
        if ($outTask.Wait(2000)) { $stdoutText = $outTask.Result }
        if ($errTask.Wait(2000)) { $stderrText = $errTask.Result }
    } catch {
        $exitCode = -2
        $stderrText = "LAUNCH_ERROR: $_"
    } finally {
        if ($null -ne $proc) { $proc.Dispose() }
    }
    $sw.Stop()

    $cwdBottlesLeaked = Test-Path (Join-Path $isoCwd "bottles")
    $stdoutLines = @($stdoutText -split "`r?`n")
    $stderrLines = @($stderrText -split "`r?`n")
    $summaryLine = ($stdoutLines | Where-Object { $_ -match '^Closed Helix Servo shell:' } | Select-Object -First 1)
    $tabLine = ($stdoutLines | Where-Object { $_ -match '^\s+tab-\d+\s+status=' } | Select-Object -First 1)
    $errLine = ($stderrLines | Where-Object { $_ -match '^SERVO SHELL ERROR:' } | Select-Object -First 1)

    $status = "unknown"
    $elapsedMs = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
    $shotSource = ""
    if ($tabLine -match 'status=([^\s]+)') {
        $status = $Matches[1]
    } elseif (Test-Path $metricsFile) {
        try {
            $mJson = Get-Content -Path $metricsFile -Raw | ConvertFrom-Json
            if ($mJson.tabs -and $mJson.tabs.Count -gt 0 -and $mJson.tabs[0].status) {
                $status = [string]$mJson.tabs[0].status
            }
        } catch {}
    }
    if ($summaryLine -match 'elapsed_ms=([0-9.]+)') { $elapsedMs = [double]$Matches[1] }
    $shotMetaLine = ($stdoutLines | Where-Object { $_ -match '^(?:GUI_)?SCREENSHOT_META=' } | Select-Object -First 1)
    if ($shotMetaLine -match 'frame_ready_fallback') {
        $shotSource = "frame_ready_fallback"
    } elseif ($shotMetaLine -match 'servo_take_screenshot') {
        $shotSource = "servo_take_screenshot"
    } elseif (Test-Path $pngFile) {
        $shotSource = "screenshot_saved"
    }

    $consoleErrors = @($stdoutLines | Where-Object { $_ -match '^\s*console\.error\b|\[CONSOLE ERROR\]|CONSOLE_ERROR' }).Count
    $probeLine = ($stdoutLines | Where-Object { $_ -match '^PROBE_JSON=' } | Select-Object -First 1)
    $probeObj = $null
    $finalUrl = $Site.url
    $title = ""
    $textLen = 0
    $elems = 0
    $scripts = 0
    $scrollCheck = "NOT_TESTED"
    if ($probeLine) {
        $rawJson = $probeLine.Substring("PROBE_JSON=".Length)
        try {
            $probeObj = $rawJson | ConvertFrom-Json
            if ($probeObj.url) { $finalUrl = [string]$probeObj.url }
            if ($probeObj.title) { $title = [string]$probeObj.title }
            if ($null -ne $probeObj.textLen) { $textLen = [int]$probeObj.textLen }
            if ($null -ne $probeObj.elems) { $elems = [int]$probeObj.elems }
            if ($null -ne $probeObj.scripts) { $scripts = [int]$probeObj.scripts }
            if ($null -ne $probeObj.canScroll) {
                if ([bool]$probeObj.canScroll) {
                    if ([int]$probeObj.scrollDelta -gt 0) {
                        $scrollCheck = "PASS(delta=$($probeObj.scrollDelta))"
                    } else {
                        $scrollCheck = "FAIL(scrollable_but_delta=0)"
                    }
                } else {
                    $scrollCheck = "N/A(not_scrollable)"
                }
            }
        } catch {
            $probeObj = $null
            $scrollCheck = "PARSE_ERROR"
        }
    }

    $pngBytes = 0
    if (Test-Path $pngFile) {
        $pngBytes = [int](Get-Item $pngFile).Length
    }

    $classInfo = Get-CompatClassification `
        -BinaryExists $true `
        -TimedOut $timedOut `
        -ExitCode $exitCode `
        -Status $status `
        -FinalUrl $finalUrl `
        -Title $title `
        -ErrorText ([string]$errLine) `
        -TextLen $textLen `
        -Elems $elems `
        -Scripts $scripts `
        -PngBytes $pngBytes `
        -ShotSource $shotSource `
        -ConsoleErrors $consoleErrors

    return [ordered]@{
        name            = $Site.name
        category        = $Site.category
        requested_url   = $Site.url
        final_url       = $finalUrl
        classification  = $classInfo.cls
        reason          = $classInfo.reason
        exit_code       = $exitCode
        status          = $status
        elapsed_ms      = $elapsedMs
        wall_ms         = [math]::Round($sw.Elapsed.TotalMilliseconds, 2)
        console_errors  = $consoleErrors
        scroll_check    = $scrollCheck
        screenshot_path = $pngFile
        png_bytes       = $pngBytes
        shot_source     = $shotSource
        bottles_leaked  = $cwdBottlesLeaked
        probe           = $probeObj
        error           = ([string]$errLine)
    }
}

function Run-BenchSampleWindow {
    param(
        [string]$BrowserName,
        [string]$BinaryPath,
        [string[]]$ArgList,
        [string]$WorkingDir,
        [int]$WarmupMs,
        [int]$MeasureMs
    )

    if (-not (Test-Path $BinaryPath)) {
        return [ordered]@{
            browser           = $BrowserName
            status            = "NOT_TESTED"
            reason            = "missing_binary"
            process_count     = $null
            private_bytes_t0  = $null
            private_bytes_end = $null
            memory_growth_b   = $null
            working_set_end_b = $null
            cpu_pct           = $null
            gpu_pct           = $null
            frame_pacing_ms   = $null
            dropped_frames    = $null
            input_latency_ms  = $null
            exit_code         = $null
        }
    }

    $proc = $null
    $m0 = $null
    $m1 = $null
    $wallSec = [double]0.0
    $exitCode = -1
    $stdoutText = ""
    $outTask = $null
    $errTask = $null
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $BinaryPath
        $psi.Arguments = Join-ProcessArgs -ArgList $ArgList
        $psi.WorkingDirectory = $WorkingDir
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $false
        if ($BrowserName -eq "Helix") {
            $psi.RedirectStandardOutput = $true
            $psi.RedirectStandardError = $true
        }

        $proc = New-Object System.Diagnostics.Process
        $proc.StartInfo = $psi
        [void]$proc.Start()
        Register-SpawnedPid -ProcId ([int]$proc.Id)
        if ($BrowserName -eq "Helix") {
            $outTask = $proc.StandardOutput.ReadToEndAsync()
            $errTask = $proc.StandardError.ReadToEndAsync()
        }

        Start-Sleep -Milliseconds $WarmupMs
        if ($proc.HasExited) {
            $exitCode = [int]$proc.ExitCode
            return [ordered]@{
                browser           = $BrowserName
                status            = "FAIL"
                reason            = "exited_during_warmup_$exitCode"
                process_count     = 0
                private_bytes_t0  = $null
                private_bytes_end = $null
                memory_growth_b   = $null
                working_set_end_b = $null
                cpu_pct           = $null
                gpu_pct           = $null
                frame_pacing_ms   = $null
                dropped_frames    = $null
                input_latency_ms  = $null
                exit_code         = $exitCode
            }
        }

        $m0 = Sample-ProcessTreeMetrics -RootPid ([int]$proc.Id)
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Milliseconds $MeasureMs
        $sw.Stop()
        $wallSec = [double]$sw.Elapsed.TotalSeconds
        $m1 = Sample-ProcessTreeMetrics -RootPid ([int]$proc.Id)

        Stop-SpawnedPidTree -ProcId ([int]$proc.Id)
        $null = $proc.WaitForExit(3000)
        if ($proc.HasExited) { $exitCode = [int]$proc.ExitCode }
        if ($null -ne $outTask -and $outTask.Wait(1000)) { $stdoutText = $outTask.Result }
    } catch {
        return [ordered]@{
            browser           = $BrowserName
            status            = "FAIL"
            reason            = "exception: $_"
            process_count     = $null
            private_bytes_t0  = $null
            private_bytes_end = $null
            memory_growth_b   = $null
            working_set_end_b = $null
            cpu_pct           = $null
            gpu_pct           = $null
            frame_pacing_ms   = $null
            dropped_frames    = $null
            input_latency_ms  = $null
            exit_code         = -2
        }
    } finally {
        if ($null -ne $proc) { $proc.Dispose() }
    }

    $cpuPct = $null
    if ($wallSec -gt 0.0 -and $null -ne $m0 -and $null -ne $m1) {
        $dCpu = [double]$m1.cpu_seconds - [double]$m0.cpu_seconds
        if ($dCpu -lt 0) { $dCpu = 0.0 }
        $cpuPct = [math]::Round(($dCpu / $wallSec) * 100.0, 2)
    }

    $framePacing = $null
    $droppedFrames = $null
    $inputLatency = $null
    if ($stdoutText -match 'dropped_frames=(\d+)') { $droppedFrames = [int]$Matches[1] }
    if ($stdoutText -match 'frame_pacing_ms=([0-9.]+)') { $framePacing = [double]$Matches[1] }
    if ($stdoutText -match 'input_latency_ms=([0-9.]+)') { $inputLatency = [double]$Matches[1] }

    return [ordered]@{
        browser           = $BrowserName
        status            = "MEASURED"
        reason            = "ok"
        process_count     = [int]$m1.process_count
        private_bytes_t0  = [int64]$m0.private_bytes
        private_bytes_end = [int64]$m1.private_bytes
        memory_growth_b   = [int64]([int64]$m1.private_bytes - [int64]$m0.private_bytes)
        working_set_end_b = [int64]$m1.working_set_bytes
        cpu_pct           = $cpuPct
        gpu_pct           = $m1.gpu_pct
        frame_pacing_ms   = $framePacing
        dropped_frames    = $droppedFrames
        input_latency_ms  = $inputLatency
        exit_code         = $exitCode
    }
}

$timestampUtc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
$compatResults = @()
$benchResults = @()

try {
    # =========================================================================
    # SECTION A — 12-Site Real-World Compatibility Matrix
    # =========================================================================
    if (-not $SkipCompat) {
        $sites = @(
            @{ name = "google";    category = "search";        url = "https://www.google.com/" },
            @{ name = "youtube";   category = "video";         url = "https://www.youtube.com/" },
            @{ name = "github";    category = "dev";           url = "https://github.com/" },
            @{ name = "discord";   category = "chat";          url = "https://discord.com/" },
            @{ name = "reddit";    category = "forum";         url = "https://www.reddit.com/" },
            @{ name = "wikipedia"; category = "knowledge";     url = "https://en.wikipedia.org/wiki/Rust_(programming_language)" },
            @{ name = "bbc";       category = "news";          url = "https://www.bbc.com/news" },
            @{ name = "microsoft"; category = "enterprise";    url = "https://www.microsoft.com/" },
            @{ name = "mdn";       category = "documentation"; url = "https://developer.mozilla.org/en-US/" },
            @{ name = "amazon";    category = "ecommerce";     url = "https://www.amazon.com/" },
            @{ name = "gmail";     category = "email";         url = "https://mail.google.com/" },
            @{ name = "facebook";  category = "social";        url = "https://www.facebook.com/" }
        )

        $sbA = New-Object System.Text.StringBuilder
        [void]$sbA.AppendLine("=== PHASE 16.2 — 12-SITE REAL-WORLD COMPATIBILITY MATRIX ===")
        [void]$sbA.AppendLine("TIMESTAMP_UTC=$timestampUtc")
        [void]$sbA.AppendLine("EXE=$ExePath")
        [void]$sbA.AppendLine("MODE=-M --headless --private --user-data-dir <temp> --width 1280 --height 800 --timeout-ms $TimeoutMs --auto-close-ms $AutoCloseMs")
        [void]$sbA.AppendLine("SECURITY_NOTE=No login, CAPTCHA, or anti-bot gate bypass attempted.")
        [void]$sbA.AppendLine("")

        $compatBottlesLeaked = 0
        foreach ($site in $sites) {
            Write-Host "[COMPAT] Testing $($site.name): $($site.url)"
            $row = Invoke-HelixCompatSite -Site $site -BinaryPath $ExePath -ScreenshotDir $ShotDir -LoadTimeoutMs $TimeoutMs -CloseDelayMs $AutoCloseMs
            if ($row.bottles_leaked) { $compatBottlesLeaked++ }
            $compatResults += $row
            [void]$sbA.AppendLine("[$($row.name)] class=$($row.classification) reason=$($row.reason) exit=$($row.exit_code) status=$($row.status) elapsed_ms=$($row.elapsed_ms) console_err=$($row.console_errors) scroll=$($row.scroll_check) png_bytes=$($row.png_bytes) shot=$($row.screenshot_path)")
        }

        [void]$sbA.AppendLine("")
        [void]$sbA.AppendLine("COMPAT_BOTTLES_LEAKED_SITES=$compatBottlesLeaked")

        $compatTxt = Join-Path $OutDir "compat_12sites.txt"
        $compatJson = Join-Path $OutDir "compat_12sites.json"
        $compatPayload = [ordered]@{
            timestamp_utc = $timestampUtc
            exe_path      = $ExePath
            timeout_ms    = $TimeoutMs
            auto_close_ms = $AutoCloseMs
            bottles_leaked_sites = $compatBottlesLeaked
            results       = $compatResults
        }
        [System.IO.File]::WriteAllText($compatTxt, $sbA.ToString(), [System.Text.Encoding]::UTF8)
        [System.IO.File]::WriteAllText($compatJson, ($compatPayload | ConvertTo-Json -Depth 6), [System.Text.Encoding]::UTF8)
        Write-Host "[COMPAT] Saved $compatTxt and $compatJson"
    }

    # =========================================================================
    # SECTION B — Fair Brave Stable vs Helix Benchmarks A-M
    # =========================================================================
    if (-not $SkipBench) {
        $realSites5 = @(
            "https://en.wikipedia.org/wiki/Rust_(programming_language)",
            "https://www.bbc.com/news",
            "https://developer.mozilla.org/en-US/",
            "https://github.com/",
            "https://www.microsoft.com/"
        )
        $realSites10 = $realSites5 + @(
            "https://www.google.com/",
            "https://discord.com/",
            "https://www.reddit.com/",
            "https://www.amazon.com/",
            "https://doc.rust-lang.org/book/"
        )

        # Build deterministic local HTML fixtures for F (JS-heavy), G (long scroll), M (IME).
        $fixtureDir = New-TempDir -Prefix "hx162_fixtures"
        $jsHeavyPath = Join-Path $fixtureDir "js_heavy.html"
        $longScrollPath = Join-Path $fixtureDir "long_scroll.html"
        $imePath = Join-Path $fixtureDir "ime_vi.html"

        [System.IO.File]::WriteAllText($jsHeavyPath, "<!doctype html><html><body><div id='out'></div><script>var a=[];for(var i=0;i<2000;i++){a.push({i:i,s:'item_'+i});}document.getElementById('out').textContent='nodes='+a.length;</script></body></html>", [System.Text.Encoding]::UTF8)
        [System.IO.File]::WriteAllText($longScrollPath, "<!doctype html><html><body style='margin:0;font-family:sans-serif'><script>for(var i=0;i<500;i++){var d=document.createElement('div');d.style.height='40px';d.textContent='Line '+i+' — Long scroll benchmark';document.body.appendChild(d);}</script></body></html>", [System.Text.Encoding]::UTF8)
        [System.IO.File]::WriteAllText($imePath, "<!doctype html><html><body><textarea id='vi' rows='6' cols='50' placeholder='Go tieng Viet Telex/VNI...'></textarea></body></html>", [System.Text.Encoding]::UTF8)

        $jsHeavyUrl = "file:///" + ($jsHeavyPath -replace '\\', '/')
        $longScrollUrl = "file:///" + ($longScrollPath -replace '\\', '/')
        $imeUrl = "file:///" + ($imePath -replace '\\', '/')
        $video720Local = Join-Path $repoRoot "docs\phase-16\data\sample_720p.mp4"
        $video1080Local = Join-Path $repoRoot "docs\phase-16\data\sample_1080p.mp4"

        $scenarios = @(
            @{ id = "A"; label = "1_blank";              urls = @("about:blank"); warmup_ms = 2500; measure_ms = 3000; automated = $true;  note = "1 blank tab" },
            @{ id = "B"; label = "5_blank";              urls = @("about:blank","about:blank","about:blank","about:blank","about:blank"); warmup_ms = 3500; measure_ms = 3000; automated = $true; note = "5 blank tabs" },
            @{ id = "C"; label = "10_blank";             urls = @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank"); warmup_ms = 4500; measure_ms = 3000; automated = $true; note = "10 blank tabs" },
            @{ id = "D"; label = "5_real_sites";         urls = $realSites5; warmup_ms = 6000; measure_ms = 4000; automated = $true; note = "5 real public sites" },
            @{ id = "E"; label = "10_real_sites";        urls = $realSites10; warmup_ms = 8000; measure_ms = 4000; automated = $true; note = "10 real public sites" },
            @{ id = "F"; label = "js_heavy";             urls = @($jsHeavyUrl); warmup_ms = 3000; measure_ms = 3000; automated = $true; note = "Deterministic JS-heavy local fixture" },
            @{ id = "G"; label = "long_scroll";          urls = @($longScrollUrl); warmup_ms = 3000; measure_ms = 3000; automated = $true; note = "500-row scrollable local fixture (automated scroll pacing N/A without HWND input driver)" },
            @{ id = "H"; label = "youtube_720p_local";   urls = @("https://www.youtube.com/"); local_video = $video720Local; warmup_ms = 5000; measure_ms = 4000; automated = $true; note = "YouTube shell (MSE absent upstream) + local 720p if present" },
            @{ id = "I"; label = "youtube_1080p_local";  urls = @("https://www.youtube.com/"); local_video = $video1080Local; warmup_ms = 5000; measure_ms = 4000; automated = $true; note = "YouTube shell (MSE absent upstream) + local 1080p if present" },
            @{ id = "J"; label = "5_tabs_plus_video";    urls = @("about:blank","about:blank","about:blank","about:blank","about:blank","https://www.youtube.com/"); warmup_ms = 6000; measure_ms = 4000; automated = $true; note = "5 blank tabs + video URL" },
            @{ id = "K"; label = "10_tabs_plus_video";   urls = @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","https://www.youtube.com/"); warmup_ms = 7500; measure_ms = 4000; automated = $true; note = "10 blank tabs + video URL" },
            @{ id = "L"; label = "devtools_open";        urls = @($jsHeavyUrl); warmup_ms = 3000; measure_ms = 3000; automated = $false; note = "Requires manual/UI DevTools drawer open (F12) + Brave DevTools parity" },
            @{ id = "M"; label = "vietnamese_ime";       urls = @($imeUrl); warmup_ms = 3000; measure_ms = 3000; automated = $false; note = "Requires interactive Vietnamese IME composition (Telex/VNI/TSF)" }
        )

        $sbB = New-Object System.Text.StringBuilder
        [void]$sbB.AppendLine("=== PHASE 16.2 — FAIR BRAVE STABLE VS HELIX BENCHMARK (A-M) ===")
        [void]$sbB.AppendLine("TIMESTAMP_UTC=$timestampUtc")
        [void]$sbB.AppendLine("HELIX_EXE=$ExePath")
        [void]$sbB.AppendLine("BRAVE_EXE=$BravePath (SkipBrave=$SkipBrave)")
        [void]$sbB.AppendLine("ISOLATION=Separate temp --user-data-dir for both Helix (--private) and Brave Stable")
        [void]$sbB.AppendLine("")

        foreach ($sc in $scenarios) {
            if (-not $sc.automated) {
                $entry = [ordered]@{
                    id     = $sc.id
                    label  = $sc.label
                    note   = $sc.note
                    status = "NOT_TESTED"
                    helix  = $null
                    brave  = $null
                }
                $benchResults += $entry
                [void]$sbB.AppendLine("[$($sc.id):$($sc.label)] status=NOT_TESTED note=$($sc.note)")
                continue
            }

            $helixUrls = @($sc.urls)
            if ($sc.local_video -and (Test-Path $sc.local_video)) {
                $helixUrls += ("file:///" + ($sc.local_video -replace '\\', '/'))
            }

            $hxCwd = New-TempDir -Prefix "hx162_bcwd_$($sc.id)"
            $hxProfile = New-TempDir -Prefix "hx162_bud_$($sc.id)"
            $hxArgs = @("-M", "--private", "--user-data-dir", $hxProfile, "--width", "1280", "--height", "800") + $helixUrls
            Write-Host "[BENCH $($sc.id):$($sc.label)] Running Helix..."
            $hxSample = Run-BenchSampleWindow -BrowserName "Helix" -BinaryPath $ExePath -ArgList $hxArgs -WorkingDir $hxCwd -WarmupMs $sc.warmup_ms -MeasureMs $sc.measure_ms

            $brSample = $null
            if ($SkipBrave) {
                $brSample = [ordered]@{
                    browser = "BraveStable"
                    status  = "SKIPPED"
                    reason  = "SkipBrave_flag"
                }
            } else {
                $brProfile = New-TempDir -Prefix "hx162_brave_ud_$($sc.id)"
                $brArgs = @(
                    "--user-data-dir=$brProfile",
                    "--no-first-run",
                    "--no-default-browser-check",
                    "--disable-background-mode",
                    "--window-size=1280,800",
                    "--new-window"
                ) + $helixUrls
                Write-Host "[BENCH $($sc.id):$($sc.label)] Running Brave Stable (isolated temp profile)..."
                $brSample = Run-BenchSampleWindow -BrowserName "BraveStable" -BinaryPath $BravePath -ArgList $brArgs -WorkingDir $hxCwd -WarmupMs $sc.warmup_ms -MeasureMs $sc.measure_ms
            }

            $entry = [ordered]@{
                id     = $sc.id
                label  = $sc.label
                note   = $sc.note
                status = "MEASURED"
                helix  = $hxSample
                brave  = $brSample
            }
            $benchResults += $entry

            $hxGpu = if ($null -eq $hxSample.gpu_pct) { "N/A" } else { "$($hxSample.gpu_pct)%" }
            $brGpu = if ($null -eq $brSample.gpu_pct) { "N/A" } else { "$($brSample.gpu_pct)%" }
            [void]$sbB.AppendLine("[$($sc.id):$($sc.label)] HELIX(status=$($hxSample.status),procs=$($hxSample.process_count),priv_end=$($hxSample.private_bytes_end),ws_end=$($hxSample.working_set_end_b),growth=$($hxSample.memory_growth_b),cpu=$($hxSample.cpu_pct)%,gpu=$hxGpu) | BRAVE(status=$($brSample.status),procs=$($brSample.process_count),priv_end=$($brSample.private_bytes_end),ws_end=$($brSample.working_set_end_b),growth=$($brSample.memory_growth_b),cpu=$($brSample.cpu_pct)%,gpu=$brGpu)")
        }

        $benchTxt = Join-Path $OutDir "bench_a_to_m.txt"
        $benchJson = Join-Path $OutDir "bench_a_to_m.json"
        $benchPayload = [ordered]@{
            timestamp_utc = $timestampUtc
            helix_exe     = $ExePath
            brave_exe     = $BravePath
            skip_brave    = [bool]$SkipBrave
            scenarios     = $benchResults
        }
        [System.IO.File]::WriteAllText($benchTxt, $sbB.ToString(), [System.Text.Encoding]::UTF8)
        [System.IO.File]::WriteAllText($benchJson, ($benchPayload | ConvertTo-Json -Depth 6), [System.Text.Encoding]::UTF8)
        Write-Host "[BENCH] Saved $benchTxt and $benchJson"
    }
} finally {
    # Kill ONLY PIDs spawned by this script.
    $leftover = 0
    foreach ($pidItem in $script:SpawnedPids) {
        try {
            $still = Get-Process -Id $pidItem -ErrorAction SilentlyContinue
            if ($null -ne $still) {
                Stop-SpawnedPidTree -ProcId $pidItem
                Start-Sleep -Milliseconds 150
                $stillAfter = Get-Process -Id $pidItem -ErrorAction SilentlyContinue
                if ($null -ne $stillAfter) { $leftover++ }
            }
        } catch { }
    }
    Remove-TempDirsSafe
    $bottlesAfter = Get-BottlesFileCount
    $bottlesDelta = $bottlesAfter - $bottlesBefore
    Write-Host "LEFTOVER_HELIX=$leftover"
    Write-Host "BOTTLES_BEFORE=$bottlesBefore BOTTLES_AFTER=$bottlesAfter BOTTLES_LEAKED=$bottlesDelta"
}
