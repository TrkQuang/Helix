param(
    [string]$Exe = "crates\helix-servo-shell\target\x86_64-pc-windows-msvc\release\helix-servo.exe",
    [string]$OutJson = "docs\phase-13.4\data\real-world-compat.json",
    [int]$TimeoutMs = 25000
)

$ErrorActionPreference = "Continue"
$sites = @(
    @{ name = "google";    url = "https://www.google.com/" },
    @{ name = "github";    url = "https://github.com/" },
    @{ name = "discord";   url = "https://discord.com/" },
    @{ name = "gmail";     url = "https://workspace.google.com/intl/en-US/gmail/" },
    @{ name = "facebook";  url = "https://www.facebook.com/" },
    @{ name = "wikipedia"; url = "https://www.wikipedia.org/" },
    @{ name = "iana";      url = "https://www.iana.org/domains/reserved" }
)

$probeExpr = 'JSON.stringify({ready:document.readyState,links:document.links.length,forms:document.forms.length,inputs:document.querySelectorAll("input,textarea,button").length,imgs:document.images.length,hasIO:typeof(IntersectionObserver)==="function",hasRO:typeof(ResizeObserver)==="function",hasVP:!!window.visualViewport,hasAdopted:("adoptedStyleSheets"in(document)),hasFontFace:typeof(FontFace)==="function",scrollH:document.documentElement?document.documentElement.scrollHeight:0,bodyTextLen:document.body?document.body.innerText.trim().length:0})'

$dir = Split-Path -Parent $OutJson
if ($dir) { New-Item -ItemType Directory -Force -Path $dir | Out-Null }

$results = @()
foreach ($s in $sites) {
    $mj = "$env:TEMP\compat_$($s.name).json"
    $shot = "docs\phase-13.4\data\shot_$($s.name).png"
    $outFile = "$env:TEMP\compat_$($s.name).out"
    $errFile = "$env:TEMP\compat_$($s.name).err"
    Remove-Item $mj,$outFile,$errFile -ErrorAction SilentlyContinue

    $probeArg = $probeExpr.Replace('"', '\"')
    $argsArr = @("-M","--headless","--timeout-ms",$TimeoutMs.ToString(),"--auto-close-ms","2000","--screenshot",$shot,"--metrics-json",$mj,"--probe-js","`"$probeArg`"",$s.url)
    $sw = [Diagnostics.Stopwatch]::StartNew()
    $p = Start-Process -FilePath $Exe -ArgumentList $argsArr -PassThru -NoNewWindow -RedirectStandardOutput $outFile -RedirectStandardError $errFile
    $ok = $p.WaitForExit($TimeoutMs + 15000)
    $sw.Stop()

    if (-not $ok) {
        Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue
        Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        $results += [PSCustomObject]@{ name = $s.name; target = $s.url; exited = $false; wall_ms = $sw.ElapsedMilliseconds }
        Write-Host "[$($s.name)] HUNG_TIMEOUT"
        continue
    }

    $stdout = Get-Content $outFile -ErrorAction SilentlyContinue
    $stderr = Get-Content $errFile -ErrorAction SilentlyContinue
    $probeLine = ($stdout | Where-Object { $_ -like "PROBE_JSON=*" } | Select-Object -First 1)
    $consoleErrs = @($stdout | Where-Object { $_ -like "*console.error*" })
    $consoleWarns = @($stdout | Where-Object { $_ -like "*console.warn*" })
    $oom = @($stderr | Where-Object { $_ -match "memory allocation|TryReserveError|out of memory" })
    $metrics = $null
    if (Test-Path $mj) { $metrics = Get-Content $mj -Raw | ConvertFrom-Json }
    $tab = if ($metrics -and $metrics.tabs.Count -gt 0) { $metrics.tabs[0] } else { $null }

    $row = [PSCustomObject]@{
        name = $s.name
        target = $s.url
        exited = $true
        wall_ms = $sw.ElapsedMilliseconds
        final_url = if ($tab) { $tab.url } else { "" }
        title = if ($tab) { $tab.title } else { "" }
        status = if ($tab) { $tab.status } else { "no-metrics" }
        first_render_ms = if ($metrics) { $metrics.first_render_ms } else { $null }
        private_mb = if ($metrics) { [math]::Round($metrics.private_bytes / 1MB, 2) } else { 0 }
        procs = if ($metrics) { $metrics.content_process_count } else { 0 }
        sandbox_verified = if ($metrics) { $metrics.sandbox_verified_count } else { 0 }
        console_errors = $consoleErrs.Count
        sample_errors = @($consoleErrs | Select-Object -First 5)
        console_warnings = $consoleWarns.Count
        oom_events = $oom.Count
        probe = if ($probeLine) { $probeLine.Substring(11) } else { "" }
    }
    $results += $row
    Write-Host "[$($s.name)] status=$($row.status) first=$($row.first_render_ms)ms priv=$($row.private_mb)MB procs=$($row.procs) sv=$($row.sandbox_verified) errs=$($row.console_errors) oom=$($row.oom_events) probe=$($row.probe)"
    Start-Sleep -Milliseconds 400
}

$left = (Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue | Measure-Object).Count
Write-Host "LEFTOVER=$left"
$results | ConvertTo-Json -Depth 5 | Set-Content $OutJson -Encoding UTF8
