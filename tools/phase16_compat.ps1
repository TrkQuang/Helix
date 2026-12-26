# Phase 16 WP B: Real-world web compatibility runner (14 everyday websites)
# Uses Release helix-servo.exe -M --headless --private --user-data-dir <isolated-temp>.
# FIX vs Phase 15: Uses System.Diagnostics.ProcessStartInfo + async stream readers + WaitForExit()
# instead of PowerShell 5.1 Start-Process (eliminates $proc.ExitCode == $null / exit=-3 bug).
# STRICT SECURITY RULE: Never bypasses login/auth, CAPTCHA, or anti-bot gates.
# Tracks ONLY PIDs spawned by this script and verifies LEFTOVER_HELIX=0 on exit.

param(
    [string]$ExePath = "crates\helix-servo-shell\target\release\helix-servo.exe",
    [string]$OutDir = "docs\phase-16\data",
    [string]$ShotDir = "docs\phase-16\screenshots\web_compat",
    [int]$TimeoutMs = 25000,
    [int]$AutoCloseMs = 3500,
    [switch]$SkipScreenshots
)

$ErrorActionPreference = "Continue"
$repoRoot = Split-Path -Parent $PSScriptRoot
if (-not [System.IO.Path]::IsPathRooted($ExePath)) {
    $ExePath = Join-Path $repoRoot $ExePath
}
if (-not [System.IO.Path]::IsPathRooted($OutDir)) {
    $OutDir = Join-Path $repoRoot $OutDir
}
if (-not [System.IO.Path]::IsPathRooted($ShotDir)) {
    $ShotDir = Join-Path $repoRoot $ShotDir
}

New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
New-Item -ItemType Directory -Force -Path $ShotDir | Out-Null

$txtPath = Join-Path $OutDir "web_compat_results.txt"
$jsonPath = Join-Path $OutDir "web_compat_results.json"

$sites = @(
    @{ name = "google_search";  category = "search";        url = "https://www.google.com/" },
    @{ name = "wikipedia";      category = "knowledge";     url = "https://en.wikipedia.org/wiki/Rust_(programming_language)" },
    @{ name = "github";         category = "dev";           url = "https://github.com/" },
    @{ name = "discord";        category = "chat";          url = "https://discord.com/" },
    @{ name = "reddit";         category = "forum";         url = "https://www.reddit.com/" },
    @{ name = "youtube";        category = "video";         url = "https://www.youtube.com/" },
    @{ name = "microsoft";      category = "enterprise";    url = "https://www.microsoft.com/" },
    @{ name = "amazon";         category = "ecommerce";     url = "https://www.amazon.com/" },
    @{ name = "bbc_news";       category = "news";          url = "https://www.bbc.com/news" },
    @{ name = "stackoverflow";  category = "qa";            url = "https://stackoverflow.com/" },
    @{ name = "gmail";          category = "email";         url = "https://mail.google.com/" },
    @{ name = "facebook";       category = "social";        url = "https://www.facebook.com/" },
    @{ name = "rust_book";      category = "documentation"; url = "https://doc.rust-lang.org/book/" },
    @{ name = "mdn";            category = "documentation"; url = "https://developer.mozilla.org/en-US/" }
)

$probeExpr = "JSON.stringify({url:location.href,title:document.title,ready:document.readyState,textLen:document.body?document.body.innerText.trim().length:0,elems:document.querySelectorAll('*').length,imgs:document.images.length,imgsLoaded:Array.from(document.images).filter(i=>i.complete&&i.naturalWidth>0).length,links:document.links.length,forms:document.forms.length,scripts:document.scripts.length,videos:document.querySelectorAll('video').length})"

$spawnedPids = New-Object System.Collections.Generic.List[int]
$results = @()
$sb = New-Object System.Text.StringBuilder
$bottlesLeakedTotal = 0

$timestamp = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
[void]$sb.AppendLine("=== PHASE 16 REAL-WORLD WEB COMPATIBILITY RESULTS ===")
[void]$sb.AppendLine("TIMESTAMP_UTC=$timestamp")
[void]$sb.AppendLine("EXE=$ExePath")
[void]$sb.AppendLine("MODE=-M --headless --private --user-data-dir <temp> --width 1280 --height 800 --timeout-ms $TimeoutMs --auto-close-ms $AutoCloseMs")
[void]$sb.AppendLine("LAUNCHER=System.Diagnostics.ProcessStartInfo + async redirected streams + WaitForExit()")
[void]$sb.AppendLine("SECURITY_NOTE=No login, CAPTCHA, or anti-bot gate bypass attempted.")
[void]$sb.AppendLine("")

function Quote-Arg {
    param([string]$Value)
    if ($Value -match '[\s"]') {
        return '"' + ($Value -replace '"', '\"') + '"'
    }
    return $Value
}

function Get-Classification {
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

    # Detect login / sign-in redirects and explicit anti-bot / CAPTCHA pages honestly.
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
    if ($Status -eq "complete" -and $TextLen -ge 100 -and $Elems -ge 25 -and ($SkipScreenshots -or $PngBytes -ge 5000)) {
        if (-not $SkipScreenshots -and $ShotSource -eq "frame_ready_fallback") {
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

$exeExists = Test-Path $ExePath
if (-not $exeExists) {
    Write-Warning "Release binary not found at $ExePath; recording NOT_TESTED."
}

foreach ($s in $sites) {
    $runId = [System.Guid]::NewGuid().ToString("N").Substring(0, 8)
    $isoCwd = Join-Path $env:TEMP "hx16_cwd_$($s.name)_$runId"
    $tempProfile = Join-Path $env:TEMP "hx16_ud_$($s.name)_$runId"
    $metricsFile = Join-Path $env:TEMP "hx16_compat_$($s.name)_$runId.json"
    $pngFile = Join-Path $ShotDir "$($s.name).png"

    if (-not $exeExists) {
        $row = [ordered]@{
            name           = $s.name
            category       = $s.category
            requested_url  = $s.url
            final_url      = ""
            classification = "NOT_TESTED"
            reason         = "missing_release_binary"
            exit_code      = -1
            status         = "not_tested"
            title          = ""
            init_ms        = $null
            elapsed_ms     = $null
            wall_ms        = 0
            private_B      = 0
            ws_B           = 0
            frames         = 0
            png_bytes      = 0
            shot_source    = ""
            console_errors = 0
            console_warns  = 0
            bottles_leaked = $false
            probe          = $null
            error          = "Release binary missing"
        }
        $results += $row
        [void]$sb.AppendLine("[$($s.name)] class=NOT_TESTED reason=missing_release_binary url=$($s.url)")
        continue
    }

    New-Item -ItemType Directory -Force -Path $isoCwd | Out-Null
    New-Item -ItemType Directory -Force -Path $tempProfile | Out-Null
    if (Test-Path $pngFile) { Remove-Item -Force $pngFile -ErrorAction SilentlyContinue }

    $argList = @(
        "-M", "--headless", "--private",
        "--user-data-dir", (Quote-Arg $tempProfile),
        "--width", "1280", "--height", "800",
        "--timeout-ms", "$TimeoutMs",
        "--auto-close-ms", "$AutoCloseMs",
        "--metrics-json", (Quote-Arg $metricsFile),
        "--probe-js", (Quote-Arg $probeExpr)
    )
    if (-not $SkipScreenshots) {
        $argList += @("--screenshot", (Quote-Arg $pngFile))
    }
    $argList += (Quote-Arg $s.url)

    Write-Host "=== [$($s.name)] $($s.url) ==="
    $timedOut = $false
    $exitCode = -1
    $stdoutText = ""
    $stderrText = ""
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = $null
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $ExePath
        $psi.Arguments = ($argList -join " ")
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
        [void]$spawnedPids.Add([int]$proc.Id)

        $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
        $stderrTask = $proc.StandardError.ReadToEndAsync()

        $waitMs = $TimeoutMs + $AutoCloseMs + 15000
        $finished = $proc.WaitForExit($waitMs)
        if (-not $finished) {
            $timedOut = $true
            & taskkill /PID $proc.Id /T /F 2>$null | Out-Null
            Start-Sleep -Milliseconds 300
        } else {
            # Zero-arg WaitForExit guarantees redirected streams and ExitCode are finalized.
            $proc.WaitForExit()
            $exitCode = [int]$proc.ExitCode
        }
        if ($stdoutTask.Wait(2000)) { $stdoutText = $stdoutTask.Result }
        if ($stderrTask.Wait(2000)) { $stderrText = $stderrTask.Result }
    } catch {
        $exitCode = -2
        Write-Warning "Failed launching $($s.name): $_"
    } finally {
        if ($null -ne $proc) {
            $proc.Dispose()
        }
    }
    $sw.Stop()

    $bottlesLeaked = Test-Path (Join-Path $isoCwd "bottles")
    if ($bottlesLeaked) { $bottlesLeakedTotal++ }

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
    $finalUrl = $s.url
    $title = ""
    if ($tabLine) {
        if ($tabLine -match 'status=(\S+)') { $status = $Matches[1] }
        if ($tabLine -match 'url=(\S+)') { $finalUrl = $Matches[1] }
        if ($tabLine -match 'title="(.*)"\s+hist=') { $title = $Matches[1] }
    }

    $metaObj = $null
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
            if ($probeObj.url -and $finalUrl -eq $s.url) { $finalUrl = "$($probeObj.url)" }
        } catch {}
    }

    if (Test-Path $metricsFile) {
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

    $pngBytes = if ((-not $SkipScreenshots) -and (Test-Path $pngFile)) { (Get-Item $pngFile).Length } else { 0 }

    $verdict = Get-Classification `
        -BinaryExists $true `
        -TimedOut $timedOut `
        -ExitCode $exitCode `
        -Status $status `
        -FinalUrl $finalUrl `
        -Title $title `
        -ErrorText "$errLine" `
        -TextLen $textLen `
        -Elems $elems `
        -Scripts $scripts `
        -PngBytes $pngBytes `
        -ShotSource $shotSource `
        -ConsoleErrors $consoleErrs

    $row = [ordered]@{
        name           = $s.name
        category       = $s.category
        requested_url  = $s.url
        final_url      = $finalUrl
        classification = $verdict.cls
        reason         = $verdict.reason
        exit_code      = $exitCode
        status         = $status
        title          = $title
        init_ms        = $initMs
        elapsed_ms     = $elapsedMs
        wall_ms        = [int]$sw.ElapsedMilliseconds
        private_B      = $privB
        ws_B           = $wsB
        frames         = $frames
        png_bytes      = $pngBytes
        shot_source    = $shotSource
        console_errors = $consoleErrs
        console_warns  = $consoleWarns
        bottles_leaked = $bottlesLeaked
        probe          = $probeObj
        error          = "$errLine"
    }
    $results += $row

    $line = "[$($s.name)] class=$($verdict.cls) reason=$($verdict.reason) exit=$exitCode status=$status title=`"$title`" url=$finalUrl init_ms=$initMs elapsed_ms=$elapsedMs wall_ms=$($sw.ElapsedMilliseconds) private_B=$privB ws_B=$wsB frames=$frames png_B=$pngBytes shot=$shotSource textLen=$textLen elems=$elems console_err=$consoleErrs console_warn=$consoleWarns bottles_leaked=$bottlesLeaked"
    Write-Host "  $line"
    [void]$sb.AppendLine($line)
    if ($errLine) {
        [void]$sb.AppendLine("  ERROR=$errLine")
    }
    if ($probeLine) {
        [void]$sb.AppendLine("  $probeLine")
    }

    Remove-Item -Force -Recurse -ErrorAction SilentlyContinue $isoCwd, $tempProfile, $metricsFile
    Start-Sleep -Milliseconds 300
}

# Verify and clean up ONLY PIDs spawned by this script.
$leftoverSpawned = 0
foreach ($spid in $spawnedPids) {
    $alive = Get-Process -Id $spid -ErrorAction SilentlyContinue
    if ($alive) {
        & taskkill /PID $spid /T /F 2>$null | Out-Null
        Start-Sleep -Milliseconds 200
        if (Get-Process -Id $spid -ErrorAction SilentlyContinue) {
            $leftoverSpawned++
        }
    }
}

$counts = [ordered]@{
    PASS                = @($results | Where-Object { $_.classification -eq "PASS" }).Count
    PARTIAL             = @($results | Where-Object { $_.classification -eq "PARTIAL" }).Count
    BLOCKED_BY_AUTH     = @($results | Where-Object { $_.classification -eq "BLOCKED_BY_AUTH" }).Count
    BLOCKED_BY_UPSTREAM = @($results | Where-Object { $_.classification -eq "BLOCKED_BY_UPSTREAM" }).Count
    FAIL                = @($results | Where-Object { $_.classification -eq "FAIL" }).Count
    NOT_TESTED          = @($results | Where-Object { $_.classification -eq "NOT_TESTED" }).Count
}

[void]$sb.AppendLine("")
[void]$sb.AppendLine("=== SUMMARY ===")
[void]$sb.AppendLine("TOTAL=$($results.Count) PASS=$($counts.PASS) PARTIAL=$($counts.PARTIAL) BLOCKED_BY_AUTH=$($counts.BLOCKED_BY_AUTH) BLOCKED_BY_UPSTREAM=$($counts.BLOCKED_BY_UPSTREAM) FAIL=$($counts.FAIL) NOT_TESTED=$($counts.NOT_TESTED)")
[void]$sb.AppendLine("BOTTLES_LEAKED_SITES=$bottlesLeakedTotal")
[void]$sb.AppendLine("LEFTOVER_HELIX=$leftoverSpawned")

$sb.ToString() | Set-Content -Encoding UTF8 -Path $txtPath
$results | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 -Path $jsonPath
Write-Host "SAVED_TXT=$txtPath"
Write-Host "SAVED_JSON=$jsonPath"
Write-Host "BOTTLES_LEAKED_SITES=$bottlesLeakedTotal"
Write-Host "LEFTOVER_HELIX=$leftoverSpawned"
