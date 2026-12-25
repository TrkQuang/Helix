# Phase 13.5 Milestone 13.5.2: Real-world rendering compatibility runner (8 sites)
# Uses synchronized WebView::take_screenshot() (NO fixed sleep hack for capture).
param(
    [string]$ExePath = "crates\helix-servo-shell\target\debug\helix-servo.exe",
    [string]$OutDir = "docs\phase-13.5\data"
)

$ErrorActionPreference = "Continue"
$shotDir = Join-Path $OutDir "screenshots"
New-Item -ItemType Directory -Force -Path $shotDir | Out-Null

$sites = @(
    @{ name = "google";    url = "https://www.google.com/" },
    @{ name = "github";    url = "https://github.com/" },
    @{ name = "discord";   url = "https://discord.com/" },
    @{ name = "gmail";     url = "https://mail.google.com/" },
    @{ name = "facebook";  url = "https://www.facebook.com/" },
    @{ name = "wikipedia"; url = "https://en.wikipedia.org/wiki/Rust_(programming_language)" },
    @{ name = "iana";      url = "https://www.iana.org/domains/reserved" },
    @{ name = "youtube";   url = "https://www.youtube.com/" }
)

$probeExpr = 'JSON.stringify({url:location.href,title:document.title,ready:document.readyState,textLen:(document.body?document.body.innerText.trim().length:0),elems:document.querySelectorAll("*").length,imgs:document.images.length,imgsLoaded:Array.from(document.images).filter(i=>i.complete&&i.naturalWidth>0).length,links:document.links.length,scripts:document.scripts.length,videos:document.querySelectorAll("video").length,fontsLoaded:(document.fonts?Array.from(document.fonts).filter(f=>f.status==="loaded").length:-1),hasPushState:typeof history.pushState==="function"})'

$results = @()
foreach ($s in $sites) {
    $png = Join-Path $shotDir "$($s.name).png"
    $metrics = Join-Path $OutDir "$($s.name)-metrics.json"
    if (Test-Path $png) { Remove-Item -Force $png }
    if (Test-Path $metrics) { Remove-Item -Force $metrics }

    Write-Output "=== [$($s.name)] $($s.url) ==="
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $out = & $ExePath -M --headless --width 1280 --height 800 --timeout-ms 20000 --auto-close-ms 3000 --screenshot $png --metrics-json $metrics --probe-js $probeExpr $s.url 2>&1
    $exit = $LASTEXITCODE
    $sw.Stop()

    $stdoutStr = ($out | Out-String)
    $metaLine = ($out | Where-Object { $_ -match '^SCREENSHOT_META=' } | Select-Object -First 1)
    $probeLine = ($out | Where-Object { $_ -match '^PROBE_JSON=' } | Select-Object -First 1)
    $errLine = ($out | Where-Object { $_ -match '^SCREENSHOT_ERR=|^SERVO SHELL ERROR:' } | Select-Object -First 1)
    $consoleErrs = @($out | Where-Object { $_ -match 'console\.error' }).Count
    $consoleWarns = @($out | Where-Object { $_ -match 'console\.warn' }).Count
    $summaryLine = ($out | Where-Object { $_ -match '^Closed Helix Servo shell:' } | Select-Object -First 1)
    $pngSize = if (Test-Path $png) { (Get-Item $png).Length } else { 0 }

    $metaObj = $null
    if ($metaLine) {
        try { $metaObj = ($metaLine -replace '^SCREENSHOT_META=', '') | ConvertFrom-Json } catch {}
    }
    $probeObj = $null
    if ($probeLine) {
        try { $probeObj = ($probeLine -replace '^PROBE_JSON=', '') | ConvertFrom-Json } catch {}
    }

    $rec = [ordered]@{
        name         = $s.name
        requestedUrl = $s.url
        exitCode     = $exit
        wallMs       = [int]$sw.ElapsedMilliseconds
        pngPath      = $png
        pngBytes     = $pngSize
        screenshot   = $metaObj
        probe        = $probeObj
        summary      = "$summaryLine"
        error        = "$errLine"
        consoleErrors = $consoleErrs
        consoleWarns  = $consoleWarns
    }
    $results += $rec
    Write-Output "  exit=$exit wall=$($sw.ElapsedMilliseconds)ms png=$pngSize B meta=$metaLine"
    if ($probeLine) { Write-Output "  $probeLine" }
    if ($errLine)   { Write-Output "  ERR: $errLine" }
    Write-Output "  console_err=$consoleErrs console_warn=$consoleWarns"
}

$jsonPath = Join-Path $OutDir "realworld-compat.json"
$results | ConvertTo-Json -Depth 6 | Set-Content -Encoding UTF8 -Path $jsonPath
Write-Output "SAVED=$jsonPath"
