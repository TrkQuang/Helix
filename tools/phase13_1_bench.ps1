# Helix Browser — Phase 13.1 Memory & Resource Observability Benchmark Harness
# Runs `helix-servo.exe` headlessly across idle/light/mixed/JS/media scenarios using `--metrics-json`.
# Strictly tracks spawned PIDs only; never touches user browser profiles or processes.

param(
    [string]$BinPath = "crates\helix-servo-shell\target\x86_64-pc-windows-msvc\debug\helix-servo.exe",
    [string]$OutJson = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase13.1\bench_results.json",
    [int]$TimeoutMs = 15000
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path $BinPath)) {
    throw "helix-servo.exe not found at $BinPath"
}

$fixtureDir = Join-Path (Get-Location) "benchmarks\phase12-fixtures"
$outDir = Split-Path -Parent $OutJson
if ($outDir -and -not (Test-Path $outDir)) {
    New-Item -ItemType Directory -Path $outDir -Force | Out-Null
}

# Start a lightweight local Python HTTP server for deterministic fixtures (zero external flakiness).
$pyScript = Join-Path $outDir "serve_fixtures.py"
@"
import http.server, socketserver, sys
PORT = 0
class QuietHandler(http.server.SimpleHTTPRequestHandler):
    def log_message(self, format, *args): pass
httpd = socketserver.TCPServer(("127.0.0.1", 0), lambda *a, **kw: QuietHandler(*a, directory=sys.argv[1], **kw))
print(f"PORT={httpd.server_address[1]}", flush=True)
httpd.serve_forever()
"@ | Set-Content -Path $pyScript -Encoding UTF8

$srvProc = Start-Process -FilePath "python" -ArgumentList @($pyScript, $fixtureDir) -PassThru -NoNewWindow -RedirectStandardOutput (Join-Path $outDir "srv_out.txt")
$port = $null
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 100
    $txt = Get-Content (Join-Path $outDir "srv_out.txt") -ErrorAction SilentlyContinue
    if ($txt -match "PORT=(\d+)") { $port = $Matches[1]; break }
}
if (-not $port) {
    Stop-Process -Id $srvProc.Id -Force -ErrorAction SilentlyContinue
    throw "Failed to start local fixture HTTP server"
}
$baseUrl = "http://127.0.0.1:$port"

function Run-Scenario {
    param(
        [string]$Name,
        [string[]]$Urls,
        [switch]$Multiprocess
    )
    $mPath = Join-Path $outDir "metrics_$Name.json"
    if (Test-Path $mPath) { Remove-Item $mPath -Force }

    $cliArgs = @("--headless", "--timeout-ms", "$TimeoutMs", "--metrics-json", $mPath, "--width", "1280", "--height", "760")
    if ($Multiprocess) { $cliArgs += "--multiprocess" }
    foreach ($u in $Urls) { $cliArgs += @("--tab", $u) }

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $proc = Start-Process -FilePath $BinPath -ArgumentList $cliArgs -PassThru -NoNewWindow -RedirectStandardOutput (Join-Path $outDir "out_$Name.txt") -RedirectStandardError (Join-Path $outDir "err_$Name.txt")
    $peakPriv = 0
    $peakWs = 0
    $maxProcs = 0
    while (-not $proc.HasExited) {
        Start-Sleep -Milliseconds 150
        try {
            $all = @(Get-CimInstance Win32_Process | Where-Object { $_.ProcessId -eq $proc.Id -or $_.ParentProcessId -eq $proc.Id })
            $gp = @($all | ForEach-Object { Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue } | Where-Object { $_ })
            if ($gp.Count -gt 0) {
                $priv = ($gp | Measure-Object -Property PrivateMemorySize64 -Sum).Sum
                $ws = ($gp | Measure-Object -Property WorkingSet64 -Sum).Sum
                if ($priv -gt $peakPriv) { $peakPriv = $priv }
                if ($ws -gt $peakWs) { $peakWs = $ws }
                if ($gp.Count -gt $maxProcs) { $maxProcs = $gp.Count }
            }
        } catch {}
    }
    $sw.Stop()

    $mJson = $null
    if (Test-Path $mPath) {
        $mJson = Get-Content $mPath -Raw | ConvertFrom-Json
    }

    [ordered]@{
        scenario = $Name
        multiprocess = [bool]$Multiprocess
        tabs_requested = $Urls.Count
        exit_code = $proc.ExitCode
        wall_ms = [math]::Round($sw.Elapsed.TotalMilliseconds, 1)
        tree_peak_private_mb = [math]::Round($peakPriv / 1MB, 2)
        tree_peak_ws_mb = [math]::Round($peakWs / 1MB, 2)
        tree_max_procs = $maxProcs
        shell_private_mb = if ($mJson) { [math]::Round($mJson.private_bytes / 1MB, 2) } else { $null }
        shell_ws_mb = if ($mJson) { [math]::Round($mJson.working_set_bytes / 1MB, 2) } else { $null }
        webview_count = if ($mJson) { $mJson.webview_count } else { $null }
        tab_count = if ($mJson) { $mJson.tab_count } else { $null }
        rendering_context_count = if ($mJson) { $mJson.rendering_context_count } else { $null }
        first_render_ms = if ($mJson) { $mJson.first_render_ms } else { $null }
        tabs_settled = if ($mJson) { @($mJson.tabs | Where-Object { $_.status -eq "complete" -or $_.url -eq "helix://newtab" }).Count } else { 0 }
    }
}

$results = @()
try {
    $idle = "about:blank"
    $light = "$baseUrl/index.html"
    $media = "$baseUrl/media_heavy.html"
    $js = "$baseUrl/js_heavy.html"

    $results += Run-Scenario -Name "1p_1_idle" -Urls @($idle)
    $results += Run-Scenario -Name "1p_2_idle" -Urls @(1..2 | ForEach-Object { $idle })
    $results += Run-Scenario -Name "1p_5_idle" -Urls @(1..5 | ForEach-Object { $idle })
    $results += Run-Scenario -Name "1p_10_idle" -Urls @(1..10 | ForEach-Object { $idle })
    $results += Run-Scenario -Name "1p_10_light" -Urls @(1..10 | ForEach-Object { $light })
    $mixed = @($light, $media, $js, $light, $media, $js, $light, $media, $js, $light)
    $results += Run-Scenario -Name "1p_10_mixed" -Urls $mixed
    $results += Run-Scenario -Name "1p_10_js_heavy" -Urls @(1..10 | ForEach-Object { $js })
    $results += Run-Scenario -Name "1p_10_media_heavy" -Urls @(1..10 | ForEach-Object { $media })
    $results += Run-Scenario -Name "1p_1_media_heavy" -Urls @($media)
    $results += Run-Scenario -Name "1p_1_https_example" -Urls @("https://example.com/")
} finally {
    Stop-Process -Id $srvProc.Id -Force -ErrorAction SilentlyContinue
}

$results | ConvertTo-Json -Depth 5 | Set-Content -Path $OutJson -Encoding UTF8
$results | Format-Table -AutoSize
Write-Output "SAVED=$OutJson"
