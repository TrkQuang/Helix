<#
.SYNOPSIS
    Phase 16.4 automated 25-site live web compatibility harness (Shields ON vs OFF).
.DESCRIPTION
    Captures screenshots, console errors, uncaught exceptions, failed subresource logs,
    Shields stats/blocks, and DOM/SVG/image/layout/API probes into
    docs/phase-16.4/data/web_<Label>/ and docs/phase-16.4/screenshots/<Label>/.
    ASCII-safe for Windows PowerShell 5.1.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [ValidateSet("before", "after")]
    [string]$Label = "before",
    [int]$LoadTimeoutMs = 25000,
    [int]$AutoCloseMs = 8000,
    [switch]$IncludeShieldsOff,
    [string[]]$OnlySites = @()
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$resolvedBinary = (Resolve-Path $BinaryPath).Path
$dataDir = Join-Path $repoRoot "docs\phase-16.4\data\web_$Label"
$shotDir = Join-Path $repoRoot "docs\phase-16.4\screenshots\$Label"
$isoCwd = Join-Path $env:TEMP ("helix-p164-compat-" + $Label)
New-Item -ItemType Directory -Force -Path $dataDir, $shotDir, $isoCwd | Out-Null

$sites = @(
    @{ name = "youtube_home";    url = "https://www.youtube.com/" },
    @{ name = "youtube_search";  url = "https://www.youtube.com/results?search_query=danny+go!" },
    @{ name = "youtube_watch";   url = "https://www.youtube.com/watch?v=jNQXAC9IVRw" },
    @{ name = "google";          url = "https://www.google.com/" },
    @{ name = "gmail";           url = "https://mail.google.com/" },
    @{ name = "github";          url = "https://github.com/" },
    @{ name = "discord";         url = "https://discord.com/" },
    @{ name = "reddit";          url = "https://www.reddit.com/" },
    @{ name = "facebook";        url = "https://www.facebook.com/" },
    @{ name = "wikipedia";       url = "https://vi.wikipedia.org/wiki/Vi%E1%BB%87t_Nam" },
    @{ name = "mdn";             url = "https://developer.mozilla.org/" },
    @{ name = "bbc";             url = "https://www.bbc.com/" },
    @{ name = "amazon";          url = "https://www.amazon.com/" },
    @{ name = "microsoft";       url = "https://www.microsoft.com/" },
    @{ name = "chatgpt";         url = "https://chatgpt.com/" },
    @{ name = "notion";          url = "https://www.notion.so/" },
    @{ name = "vnexpress";       url = "https://vnexpress.net/" },
    @{ name = "thanhnien";       url = "https://thanhnien.vn/" },
    @{ name = "shopee";          url = "https://shopee.vn/" },
    @{ name = "tiki";            url = "https://tiki.vn/" },
    @{ name = "zalo_web";        url = "https://chat.zalo.me/" },
    @{ name = "stackoverflow";   url = "https://stackoverflow.com/" },
    @{ name = "figma_landing";   url = "https://www.figma.com/" },
    @{ name = "spotify_landing"; url = "https://open.spotify.com/" },
    @{ name = "cloudflare_docs"; url = "https://developers.cloudflare.com/" }
)

if ($OnlySites.Count -gt 0) {
    $sites = @($sites | Where-Object { $OnlySites -contains $_.name })
    if ($sites.Count -eq 0) {
        throw "No matching sites found for -OnlySites"
    }
}

$probeExpr = "(()=>{const d=document;const de=d.documentElement;const svgs=d.querySelectorAll('svg').length;const uses=d.querySelectorAll('svg use').length;const imgs=Array.from(d.querySelectorAll('img'));const imgsLoaded=imgs.filter(i=>i.complete&&i.naturalWidth>0).length;const imgsBroken=imgs.filter(i=>i.complete&&i.naturalWidth===0&&(i.currentSrc||i.getAttribute('src')||i.getAttribute('srcset'))).length;const vids=d.querySelectorAll('video').length;const ytd=d.querySelectorAll('ytd-video-renderer,ytd-rich-item-renderer').length;const sh=de?de.scrollHeight:0;const swd=de?de.scrollWidth:0;const ih=window.innerHeight||0;const iw=window.innerWidth||0;return JSON.stringify({url:location.href,title:d.title,ready:d.readyState,textLen:d.body?d.body.innerText.trim().length:0,elems:d.querySelectorAll('*').length,svgs,uses,imgs:imgs.length,imgsLoaded,imgsBroken,vids,ytd,scrollHeight:sh,scrollWidth:swd,innerHeight:ih,innerWidth:iw,overflowX:(swd>(iw+2)),sw:'serviceWorker' in navigator,wa:typeof Element.prototype.animate==='function',caches:'caches' in window,mse:typeof MediaSource!=='undefined',lang:navigator.language||''});})()"

function Join-Args([string[]]$ArgList) {
    return ($ArgList | ForEach-Object {
        if ($_ -match '[\s"]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ }
    }) -join ' '
}

function Invoke-SiteCapture($Site, [bool]$ShieldsOn, [int]$Index, [int]$Total) {
    $modeTag = if ($ShieldsOn) { "shields_on" } else { "shields_off" }
    $baseName = "$($Site.name)_$modeTag"
    $pngPath = Join-Path $shotDir "$baseName.png"
    $metricsPath = Join-Path $dataDir "$baseName.metrics.json"
    $logPath = Join-Path $dataDir "$baseName.log.txt"
    $profileDir = Join-Path $env:TEMP ("helix-p164-prof-$baseName-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))

    if (Test-Path $pngPath) { Remove-Item -Force $pngPath -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $profileDir | Out-Null

    $argsList = @(
        "-M", "--headless", "--private", "--verbose", "--trace-resources",
        "--user-data-dir", $profileDir,
        "--width", "1280", "--height", "800",
        "--timeout-ms", "$LoadTimeoutMs",
        "--auto-close-ms", "$AutoCloseMs",
        "--metrics-json", $metricsPath,
        "--probe-js", $probeExpr,
        "--screenshot", $pngPath
    )
    if (-not $ShieldsOn) {
        $argsList += "--disable-shields"
    }
    $argsList += $Site.url

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $resolvedBinary
    $psi.Arguments = Join-Args $argsList
    $psi.WorkingDirectory = $isoCwd
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8

    $exitCode = -1
    $timedOut = $false
    $stdout = ""
    $stderr = ""
    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    try {
        [void]$proc.Start()
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
        $waitMs = $LoadTimeoutMs + $AutoCloseMs + 15000
        if (-not $proc.WaitForExit($waitMs)) {
            $timedOut = $true
            try { taskkill /PID $proc.Id /T /F | Out-Null } catch {}
        } else {
            $proc.WaitForExit()
            $exitCode = [int]$proc.ExitCode
        }
        if ($outTask.Wait(3000)) { $stdout = $outTask.Result }
        if ($errTask.Wait(3000)) { $stderr = $errTask.Result }
    } finally {
        $proc.Dispose()
        Remove-Item -Recurse -Force $profileDir -ErrorAction SilentlyContinue
    }
    $sw.Stop()

    $rawLog = "=== STDOUT ===`r`n$stdout`r`n=== STDERR ===`r`n$stderr`r`n"
    [System.IO.File]::WriteAllText($logPath, $rawLog, (New-Object System.Text.UTF8Encoding($false)))

    $stdoutLines = @($stdout -split "`r?`n")
    $stderrLines = @($stderr -split "`r?`n")
    $allLines = @($stdoutLines + $stderrLines)

    $tabLine = ($stdoutLines | Where-Object { $_ -match '^\s+tab-\d+\s+status=' } | Select-Object -First 1)
    $status = if ($tabLine -match 'status=([^\s]+)') { $Matches[1] } else { "unknown" }

    $probeLine = ($stdoutLines | Where-Object { $_ -match '^PROBE_JSON=' } | Select-Object -First 1)
    $probe = $null
    if ($probeLine) {
        try { $probe = $probeLine.Substring("PROBE_JSON=".Length) | ConvertFrom-Json } catch {}
    }

    $shieldsStatsLine = ($stdoutLines | Where-Object { $_ -match '^SHIELDS_STATS=' } | Select-Object -First 1)
    $shieldsStats = $null
    if ($shieldsStatsLine) {
        try { $shieldsStats = $shieldsStatsLine.Substring("SHIELDS_STATS=".Length) | ConvertFrom-Json } catch {}
    }

    $shotMetaLine = ($stdoutLines | Where-Object { $_ -match '^SCREENSHOT_META=' } | Select-Object -First 1)
    $shotMeta = $null
    if ($shotMetaLine) {
        try { $shotMeta = $shotMetaLine.Substring("SCREENSHOT_META=".Length) | ConvertFrom-Json } catch {}
    }

    $consoleErrors = @($allLines | Where-Object { $_ -notmatch '^\[TRACE ' -and $_ -match '^\[tab-\d+ console\.error\]' })
    $consoleWarns = @($allLines | Where-Object { $_ -notmatch '^\[TRACE ' -and $_ -match '^\[tab-\d+ console\.warn\]' })
    $uncaughtExceptions = @(
        $allLines | Where-Object {
            $_ -and
            $_ -notmatch '^\[TRACE .* req ' -and
            $_ -notmatch '^PROBE_JSON=' -and
            $_ -match '(Uncaught\b|Unhandled\b|unhandledrejection|\b(TypeError|ReferenceError|SyntaxError|RangeError|URIError|SecurityError|AbortError|NotSupportedError):|EXCEPTION|panicked at)'
        }
    )
    $failedSubresources = @(
        $allLines | Where-Object {
            $_ -and
            $_ -notmatch '^\[TRACE .* req ' -and
            $_ -notmatch '^PROBE_JSON=' -and
            $_ -match '(\bFAILED\b|SERVO SHELL ERROR|take_screenshot failed|JS eval error|ERR_[A-Z_]+|status=failed|Failed to load|Failed to fetch|net::ERR_|certificate|TLS.*error|DNS.*error|http_loader.*error|\[ERROR|ERROR\s)'
        }
    )
    $blockedLines = @($stderrLines | Where-Object { $_ -match 'SHIELDS_BLOCK' })
    $reqCount = @($stderrLines | Where-Object { $_ -match '^\[TRACE .* req ' }).Count
    $pngBytes = if (Test-Path $pngPath) { (Get-Item $pngPath).Length } else { 0 }
    $bottlesLeaked = Test-Path (Join-Path $isoCwd "bottles")

    $rec = [pscustomobject]@{
        site                = $Site.name
        mode                = $modeTag
        url                 = $Site.url
        exit_code           = $exitCode
        timed_out           = $timedOut
        elapsed_ms          = [math]::Round($sw.Elapsed.TotalMilliseconds, 0)
        status              = $status
        png_bytes           = $pngBytes
        req_count           = $reqCount
        console_errors      = $consoleErrors.Count
        console_warns       = $consoleWarns.Count
        uncaught_exceptions = $uncaughtExceptions.Count
        failed_subresources = $failedSubresources.Count
        shields_blocks      = $blockedLines.Count
        shields_stats       = $shieldsStats
        screenshot_meta     = $shotMeta
        bottles_leaked      = $bottlesLeaked
        probe               = $probe
        first_errors        = @($consoleErrors | Select-Object -First 8)
        first_uncaught      = @($uncaughtExceptions | Select-Object -First 8)
        first_failed        = @($failedSubresources | Select-Object -First 8)
        blocked_sample      = @($blockedLines | Select-Object -First 15)
    }

    $pInfo = if ($probe) {
        "elems=$($probe.elems) img=$($probe.imgsLoaded)/$($probe.imgs)(brk=$($probe.imgsBroken)) ovfX=$($probe.overflowX) txt=$($probe.textLen) lang=$($probe.lang)"
    } else {
        "probe=none"
    }
    Write-Host ("[{0,2}/{1,2}] {2,-15} {3,-11} exit={4,-2} to={5,-5} st={6,-9} {7,5}ms cerr={8,-2} unc={9,-2} fail={10,-2} blk={11,-2} png={12,7}B {13}" -f $Index, $Total, $rec.site, $rec.mode, $rec.exit_code, $rec.timed_out, $rec.status, $rec.elapsed_ms, $rec.console_errors, $rec.uncaught_exceptions, $rec.failed_subresources, $rec.shields_blocks, $rec.png_bytes, $pInfo)
    return $rec
}

$totalRuns = if ($IncludeShieldsOff) { $sites.Count * 2 } else { $sites.Count }
$runIdx = 0
$suiteSw = [System.Diagnostics.Stopwatch]::StartNew()
$results = @()

Write-Host "=== PHASE 16.4 COMPAT 25 ($Label) binary=$resolvedBinary runs=$totalRuns ==="
foreach ($s in $sites) {
    $runIdx++
    $results += Invoke-SiteCapture $s $true $runIdx $totalRuns
    if ($IncludeShieldsOff) {
        $runIdx++
        $results += Invoke-SiteCapture $s $false $runIdx $totalRuns
    }
}
$suiteSw.Stop()

$summaryPath = Join-Path $dataDir "summary.json"
$jsonText = $results | ConvertTo-Json -Depth 8
[System.IO.File]::WriteAllText($summaryPath, $jsonText, (New-Object System.Text.UTF8Encoding($false)))

$strayProcs = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue)
$anyBottlesLeaked = (@($results | Where-Object { $_.bottles_leaked }).Count -gt 0) -or (Test-Path (Join-Path $isoCwd "bottles"))

$meta = [pscustomobject]@{
    label              = $Label
    binary             = $resolvedBinary
    site_count         = $sites.Count
    run_count          = $results.Count
    include_shields_off = [bool]$IncludeShieldsOff
    total_elapsed_s    = [math]::Round($suiteSw.Elapsed.TotalSeconds, 1)
    timed_out_runs     = @($results | Where-Object { $_.timed_out }).Count
    nonzero_exit_runs  = @($results | Where-Object { $_.exit_code -ne 0 }).Count
    bottles_leaked     = $anyBottlesLeaked
    stray_helix_servo  = $strayProcs.Count
    completed_utc      = (Get-Date).ToUniversalTime().ToString("o")
}
$metaPath = Join-Path $dataDir "run_meta.json"
[System.IO.File]::WriteAllText($metaPath, ($meta | ConvertTo-Json -Depth 4), (New-Object System.Text.UTF8Encoding($false)))

Write-Host "=== DONE ($Label) elapsed=$($meta.total_elapsed_s)s runs=$($meta.run_count) timeouts=$($meta.timed_out_runs) nonzero=$($meta.nonzero_exit_runs) bottles_leaked=$($meta.bottles_leaked) stray_procs=$($meta.stray_helix_servo) ==="
Write-Host "Summary: $summaryPath"
