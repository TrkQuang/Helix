param(
    [string]$ExePath = "c:\Users\shuut\Documents\HelixEngine\crates\helix-servo-shell\target\x86_64-pc-windows-msvc\debug\helix-servo.exe",
    [string]$OutJson = "c:\Users\shuut\Documents\HelixEngine\docs\PHASE-13.2\bench-results.json",
    [int]$TimeoutMs = 25000
)

$ErrorActionPreference = 'Stop'

if (-not (Test-Path $ExePath)) {
    Write-Error "Executable not found: $ExePath"
    exit 1
}

function Measure-Scenario {
    param(
        [string]$Label,
        [string[]]$Urls,
        [string[]]$ExtraArgs,
        [int]$WaitAfterMs = 4500
    )
    $tmpMetrics = [System.IO.Path]::GetTempFileName()
    $argsList = @()
    foreach ($u in $Urls) { $argsList += @("--tab", $u) }
    $argsList += $ExtraArgs
    $argsList += @("--auto-close-ms", "$($WaitAfterMs + 3000)", "--timeout-ms", "$TimeoutMs", "--metrics-json", $tmpMetrics)

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $ExePath -ArgumentList $argsList -PassThru -WindowStyle Hidden
    $samples = @()
    $deadline = (Get-Date).AddMilliseconds($WaitAfterMs + 2500)
    $maxProcs = 0
    $childPids = @()

    while ((Get-Date) -lt $deadline -and -not $proc.HasExited) {
        Start-Sleep -Milliseconds 300
        $all = Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue
        if ($all) {
            $totalPriv = ($all | Measure-Object -Property PrivateMemorySize64 -Sum).Sum
            $totalWs = ($all | Measure-Object -Property WorkingSet64 -Sum).Sum
            $cnt = $all.Count
            if ($cnt -gt $maxProcs) {
                $maxProcs = $cnt
                $childPids = @($all | Where-Object { $_.Id -ne $proc.Id } | Select-Object -ExpandProperty Id)
            }
            $samples += [PSCustomObject]@{
                Count = $cnt
                PrivateMB = [Math]::Round($totalPriv / 1MB, 2)
                WorkingSetMB = [Math]::Round($totalWs / 1MB, 2)
            }
        }
    }

    if (-not $proc.HasExited) {
        $proc.WaitForExit(8000) | Out-Null
    }
    $sw.Stop()
    # Ensure no lingering processes pollute next scenario
    Start-Sleep -Milliseconds 400
    Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue

    $peak = $samples | Sort-Object -Property PrivateMB -Descending | Select-Object -First 1
    $finalSample = $samples | Select-Object -Last 1
    $metricsObj = $null
    if (Test-Path $tmpMetrics) {
        $raw = Get-Content -Raw $tmpMetrics -ErrorAction SilentlyContinue
        if ($raw) { $metricsObj = $raw | ConvertFrom-Json }
        Remove-Item -Force $tmpMetrics -ErrorAction SilentlyContinue
    }

    $result = [PSCustomObject]@{
        scenario = $Label
        tabs = $Urls.Count
        mode = ($ExtraArgs -join " ")
        process_count_peak = $maxProcs
        child_count_peak = [Math]::Max(0, $maxProcs - 1)
        total_private_peak_mb = if ($peak) { $peak.PrivateMB } else { 0 }
        total_ws_peak_mb = if ($peak) { $peak.WorkingSetMB } else { 0 }
        total_private_end_mb = if ($finalSample) { $finalSample.PrivateMB } else { 0 }
        total_ws_end_mb = if ($finalSample) { $finalSample.WorkingSetMB } else { 0 }
        init_ms = if ($metricsObj) { $metricsObj.init_ms } else { $null }
        first_render_ms = if ($metricsObj) { $metricsObj.first_render_ms } else { $null }
        sandbox_enabled = if ($metricsObj) { $metricsObj.sandbox_enabled } else { $false }
        sandbox_verified_count = if ($metricsObj) { $metricsObj.sandbox_verified_count } else { 0 }
        wall_ms = [Math]::Round($sw.Elapsed.TotalMilliseconds, 1)
    }
    Write-Output ("[{0}] tabs={1} procs={2} privPeak={3}MB wsPeak={4}MB init={5}ms sandboxVerified={6}" -f `
        $result.scenario, $result.tabs, $result.process_count_peak, $result.total_private_peak_mb, `
        $result.total_ws_peak_mb, $result.init_ms, $result.sandbox_verified_count)
    return $result
}

$light10 = @(
    "https://example.com/", "https://example.org/", "https://example.net/",
    "https://info.cern.ch/", "https://example.com/?t=1",
    "https://example.org/?t=1", "https://example.net/?t=1", "https://example.com/?t=2",
    "https://example.org/?t=2", "https://example.net/?t=2"
)
$mixed10 = @(
    "https://example.com/", "https://example.org/", "https://example.net/",
    "https://info.cern.ch/", "https://www.rust-lang.org/",
    "https://httpbin.org/html", "https://news.ycombinator.com/",
    "https://example.com/?m=1", "https://example.org/?m=1", "https://example.net/?m=1"
)

$allResults = @()
foreach ($n in @(1, 2, 5, 10)) {
    $urls = $light10[0..($n - 1)]
    $allResults += Measure-Scenario -Label "1P_${n}tab_light" -Urls $urls -ExtraArgs @("--headless") -WaitAfterMs 4000
    $allResults += Measure-Scenario -Label "M_AppContainer_${n}tab_light" -Urls $urls -ExtraArgs @("--headless", "-M") -WaitAfterMs 4500
    $allResults += Measure-Scenario -Label "M_NoSandbox_${n}tab_light" -Urls $urls -ExtraArgs @("--headless", "-M", "--no-sandbox-dev-only") -WaitAfterMs 4500
}
$allResults += Measure-Scenario -Label "1P_10tab_mixed" -Urls $mixed10 -ExtraArgs @("--headless") -WaitAfterMs 5500
$allResults += Measure-Scenario -Label "M_AppContainer_10tab_mixed" -Urls $mixed10 -ExtraArgs @("--headless", "-M") -WaitAfterMs 6500
$allResults += Measure-Scenario -Label "M_NoSandbox_10tab_mixed" -Urls $mixed10 -ExtraArgs @("--headless", "-M", "--no-sandbox-dev-only") -WaitAfterMs 6500

$parent = Split-Path -Parent $OutJson
if ($parent -and -not (Test-Path $parent)) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
$allResults | ConvertTo-Json -Depth 4 | Set-Content -Path $OutJson -Encoding UTF8
Write-Output "Saved: $OutJson"
