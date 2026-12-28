<#
.SYNOPSIS
    Phase 16.3 live web rendering diagnostics across 9 real websites (Shields ON vs OFF).
.DESCRIPTION
    Captures screenshots, console errors, network/Shields resource traces, and DOM/SVG/scroll
    probes into docs/phase-16.3/data/<Label>/ and docs/phase-16.3/screenshots/<Label>/.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [ValidateSet("before", "after")]
    [string]$Label = "before",
    [int]$LoadTimeoutMs = 25000,
    [int]$AutoCloseMs = 8000,
    [switch]$IncludeShieldsOff
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$dataDir = Join-Path $repoRoot "docs\phase-16.3\data\web_$Label"
$shotDir = Join-Path $repoRoot "docs\phase-16.3\screenshots\$Label"
$isoCwd = Join-Path $env:TEMP ("helix-p163-diag-" + $Label)
New-Item -ItemType Directory -Force -Path $dataDir, $shotDir, $isoCwd | Out-Null

$sites = @(
    @{ name = "youtube_home";   url = "https://www.youtube.com/" },
    @{ name = "youtube_search"; url = "https://www.youtube.com/results?search_query=danny+go!" },
    @{ name = "github";         url = "https://github.com/" },
    @{ name = "mdn";            url = "https://developer.mozilla.org/" },
    @{ name = "google";         url = "https://www.google.com/" },
    @{ name = "discord";        url = "https://discord.com/" },
    @{ name = "reddit";         url = "https://www.reddit.com/" },
    @{ name = "facebook";       url = "https://www.facebook.com/" },
    @{ name = "amazon";         url = "https://www.amazon.com/" }
)

$probeExpr = "(()=>{const d=document;const svgs=d.querySelectorAll('svg').length;const uses=d.querySelectorAll('svg use').length;const imgs=Array.from(d.querySelectorAll('img'));const imgsLoaded=imgs.filter(i=>i.complete&&i.naturalWidth>0).length;const vids=d.querySelectorAll('video').length;const ytd=d.querySelectorAll('ytd-video-renderer,ytd-rich-item-renderer').length;const sh=d.documentElement?d.documentElement.scrollHeight:0;const ih=window.innerHeight||0;return JSON.stringify({url:location.href,title:d.title,ready:d.readyState,textLen:d.body?d.body.innerText.trim().length:0,elems:d.querySelectorAll('*').length,svgs,uses,imgs:imgs.length,imgsLoaded,vids,ytd,scrollHeight:sh,innerHeight:ih,sw:'serviceWorker' in navigator,wa:typeof Element.prototype.animate==='function',caches:'caches' in window,mse:typeof MediaSource!=='undefined'});})()"

function Join-Args([string[]]$ArgList) {
    return ($ArgList | ForEach-Object {
        if ($_ -match '[\s"]') { '"' + ($_ -replace '"', '\"') + '"' } else { $_ }
    }) -join ' '
}

function Invoke-SiteCapture($Site, [bool]$ShieldsOn) {
    $modeTag = if ($ShieldsOn) { "shields_on" } else { "shields_off" }
    $baseName = "$($Site.name)_$modeTag"
    $pngPath = Join-Path $shotDir "$baseName.png"
    $metricsPath = Join-Path $dataDir "$baseName.metrics.json"
    $logPath = Join-Path $dataDir "$baseName.log.txt"
    $profileDir = Join-Path $env:TEMP ("helix-p163-prof-$baseName-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))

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
    $psi.FileName = $BinaryPath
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
    $tabLine = ($stdoutLines | Where-Object { $_ -match '^\s+tab-\d+\s+status=' } | Select-Object -First 1)
    $status = if ($tabLine -match 'status=([^\s]+)') { $Matches[1] } else { "unknown" }
    $probeLine = ($stdoutLines | Where-Object { $_ -match '^PROBE_JSON=' } | Select-Object -First 1)
    $probe = $null
    if ($probeLine) {
        try { $probe = $probeLine.Substring("PROBE_JSON=".Length) | ConvertFrom-Json } catch {}
    }
    $consoleErrors = @($stdoutLines | Where-Object { $_ -match 'console\.error' })
    $blockedLines = @($stderrLines | Where-Object { $_ -match 'SHIELDS_BLOCK' })
    $pngBytes = if (Test-Path $pngPath) { (Get-Item $pngPath).Length } else { 0 }
    $bottlesLeaked = Test-Path (Join-Path $isoCwd "bottles")

    return [pscustomobject]@{
        site           = $Site.name
        mode           = $modeTag
        url            = $Site.url
        exit_code      = $exitCode
        timed_out      = $timedOut
        elapsed_ms     = [math]::Round($sw.Elapsed.TotalMilliseconds, 0)
        status         = $status
        png_bytes      = $pngBytes
        console_errors = $consoleErrors.Count
        shields_blocks = $blockedLines.Count
        bottles_leaked = $bottlesLeaked
        probe          = $probe
        first_errors   = @($consoleErrors | Select-Object -First 5)
        blocked_sample = @($blockedLines | Select-Object -First 10)
    }
}

$results = @()
foreach ($s in $sites) {
    Write-Host "[DIAG $Label] $($s.name) (Shields ON)..."
    $results += Invoke-SiteCapture $s $true
    if ($IncludeShieldsOff) {
        Write-Host "[DIAG $Label] $($s.name) (Shields OFF)..."
        $results += Invoke-SiteCapture $s $false
    }
}

$summaryPath = Join-Path $dataDir "summary.json"
$results | ConvertTo-Json -Depth 6 | Set-Content -Path $summaryPath -Encoding UTF8
Write-Host "=== DIAGNOSTIC SUMMARY ($Label) ==="
foreach ($r in $results) {
    $t = if ($r.probe) { "elems=$($r.probe.elems) svg=$($r.probe.svgs) use=$($r.probe.uses) img=$($r.probe.imgsLoaded)/$($r.probe.imgs) ytd=$($r.probe.ytd) txt=$($r.probe.textLen)" } else { "probe=none" }
    Write-Host ("{0,-15} {1,-12} exit={2,-3} status={3,-9} err={4,-2} blk={5,-2} png={6,7}B {7}" -f $r.site, $r.mode, $r.exit_code, $r.status, $r.console_errors, $r.shields_blocks, $r.png_bytes, $t)
}
