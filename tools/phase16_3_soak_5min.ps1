<#
.SYNOPSIS
    Phase 16.3 5-minute real multi-tab soak test (5 live websites).
.DESCRIPTION
    Launches helix-servo.exe in GUI GPU mode with 5 real websites, checks CMD/conhost absence,
    alternates idle and active interaction windows, logs t = 0, 1, 2, 3, 4, 5 min CPU%,
    Private Bytes, Working Set, and confirms 0 leftover helix-servo.exe processes after close.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [string]$OutJson = "docs\phase-16.3\data\soak_5min.json",
    [string]$OutTxt = "docs\phase-16.3\data\soak_5min.txt",
    [int]$DurationMinutes = 5
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$jsonPath = Join-Path $repoRoot $OutJson
$txtPath = Join-Path $repoRoot $OutTxt
New-Item -ItemType Directory -Force -Path (Split-Path $jsonPath) | Out-Null

$profileDir = Join-Path $env:TEMP ("helix-p163-soak5m-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
New-Item -ItemType Directory -Force -Path $profileDir | Out-Null

$urls = @(
    "https://en.wikipedia.org/wiki/Rust_(programming_language)",
    "https://developer.mozilla.org/",
    "https://github.com/",
    "https://www.google.com/",
    "https://www.bbc.com/news"
)

function Get-TreeSnapshot([int]$RootPid) {
    $all = Get-CimInstance Win32_Process -Filter "Name='helix-servo.exe'" -ErrorAction SilentlyContinue
    $map = @{}
    foreach ($p in $all) { $map[[int]$p.ProcessId] = $p }
    $visited = New-Object System.Collections.Generic.HashSet[int]
    $q = New-Object System.Collections.Generic.Queue[int]
    if ($map.ContainsKey($RootPid)) {
        [void]$visited.Add($RootPid)
        $q.Enqueue($RootPid)
    }
    while ($q.Count -gt 0) {
        $cur = $q.Dequeue()
        foreach ($p in $all) {
            if ([int]$p.ParentProcessId -eq $cur -and -not $visited.Contains([int]$p.ProcessId)) {
                [void]$visited.Add([int]$p.ProcessId)
                $q.Enqueue([int]$p.ProcessId)
            }
        }
    }
    $priv = [int64]0
    $ws = [int64]0
    $cpuSec = 0.0
    foreach ($pidVal in $visited) {
        try {
            $gp = Get-Process -Id $pidVal -ErrorAction Stop
            $priv += [int64]$gp.PrivateMemorySize64
            $ws += [int64]$gp.WorkingSet64
            $cpuSec += [double]$gp.TotalProcessorTime.TotalSeconds
        } catch {}
    }
    return [pscustomobject]@{
        pids       = $visited.Count
        private_b  = $priv
        ws_b       = $ws
        cpu_total  = $cpuSec
    }
}

$argStr = "-M --private --user-data-dir `"$profileDir`" --width 1280 --height 800 " + ($urls -join " ")
$proc = Start-Process -FilePath $BinaryPath -ArgumentList $argStr -WorkingDirectory $env:TEMP -PassThru
Start-Sleep -Seconds 8

$conhosts = @(Get-CimInstance Win32_Process -Filter "Name='conhost.exe'" -ErrorAction SilentlyContinue |
    Where-Object { [int]$_.ParentProcessId -eq $proc.Id })
$cmdCount = $conhosts.Count

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HelixSoakWin {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
}
"@ -ErrorAction SilentlyContinue

$log = New-Object System.Collections.Generic.List[string]
$samples = @()
$logicalCpus = [Environment]::ProcessorCount
$prev = Get-TreeSnapshot $proc.Id
$prevTime = Get-Date

$header = "min  pids  idle_cpu%  priv_MiB  ws_MiB  delta_priv_MiB"
$log.Add("CONHOST_CHILDREN_OF_GUI=$cmdCount")
$log.Add("LOGICAL_CPUS=$logicalCpus")
$log.Add($header)
Write-Host $header

$s0 = [pscustomobject]@{
    minute         = 0
    pids           = $prev.pids
    cpu_pct_norm   = 0.0
    cpu_pct_core   = 0.0
    private_mib    = [math]::Round($prev.private_b / 1MB, 2)
    ws_mib         = [math]::Round($prev.ws_b / 1MB, 2)
    delta_priv_mib = 0.0
}
$samples += $s0
$line0 = ("{0,3}  {1,4}  {2,9:F2}  {3,8:F1}  {4,6:F1}  {5,14:F2}" -f 0, $s0.pids, 0.0, $s0.private_mib, $s0.ws_mib, 0.0)
$log.Add($line0)
Write-Host $line0

$basePriv = $prev.private_b
for ($m = 1; $m -le $DurationMinutes; $m++) {
    # Active nudge in first 5s (mouse wheel scroll), then 55s true idle measurement.
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
        $hwnd = $proc.MainWindowHandle
        $lParam = [IntPtr]((400 -shl 16) -bor 640)
        $wParam = [IntPtr]((-120) -shl 16)
        [void][HelixSoakWin]::PostMessageW($hwnd, 0x020A, $wParam, $lParam)
    }
    Start-Sleep -Seconds 5
    $tA = Get-Date
    $snapA = Get-TreeSnapshot $proc.Id
    Start-Sleep -Seconds 55
    $tB = Get-Date
    $snapB = Get-TreeSnapshot $proc.Id
    $dt = ($tB - $tA).TotalSeconds
    $dCpu = [math]::Max(0.0, $snapB.cpu_total - $snapA.cpu_total)
    $cpuCorePct = if ($dt -gt 0) { ($dCpu / $dt) * 100.0 } else { 0.0 }
    $cpuNormPct = $cpuCorePct / [math]::Max(1, $logicalCpus)
    $deltaPriv = [math]::Round(($snapB.private_b - $basePriv) / 1MB, 2)

    $s = [pscustomobject]@{
        minute         = $m
        pids           = $snapB.pids
        cpu_pct_norm   = [math]::Round($cpuNormPct, 2)
        cpu_pct_core   = [math]::Round($cpuCorePct, 2)
        private_mib    = [math]::Round($snapB.private_b / 1MB, 2)
        ws_mib         = [math]::Round($snapB.ws_b / 1MB, 2)
        delta_priv_mib = $deltaPriv
    }
    $samples += $s
    $line = ("{0,3}  {1,4}  {2,9:F2}  {3,8:F1}  {4,6:F1}  {5,14:F2}" -f $m, $s.pids, $s.cpu_pct_norm, $s.private_mib, $s.ws_mib, $s.delta_priv_mib)
    $log.Add($line)
    Write-Host $line
}

# Close cleanly via WM_CLOSE and confirm 0 leftover helix-servo.exe processes.
if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
    [void][HelixSoakWin]::PostMessageW($proc.MainWindowHandle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
}
$exited = $proc.WaitForExit(10000)
if (-not $exited) {
    try { taskkill /PID $proc.Id /T /F | Out-Null } catch {}
}
Start-Sleep -Seconds 2
$leftover = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue).Count
$log.Add("CLEAN_EXIT=$exited")
$log.Add("LEFTOVER_PROCESSES=$leftover")
Remove-Item -Recurse -Force $profileDir -ErrorAction SilentlyContinue

$report = [pscustomobject]@{
    timestamp_utc      = (Get-Date).ToUniversalTime().ToString("o")
    binary             = $BinaryPath
    duration_minutes   = $DurationMinutes
    conhost_children   = $cmdCount
    logical_cpus       = $logicalCpus
    clean_exit         = $exited
    leftover_processes = $leftover
    samples            = $samples
}
$report | ConvertTo-Json -Depth 5 | Set-Content -Path $jsonPath -Encoding UTF8
$log | Set-Content -Path $txtPath -Encoding UTF8
Write-Host "CLEAN_EXIT=$exited LEFTOVER_PROCESSES=$leftover CONHOST=$cmdCount"
