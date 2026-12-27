<#
.SYNOPSIS
    Phase 16.3 5-minute real multi-tab soak test (5 live websites).
.DESCRIPTION
    Launches helix-servo.exe in GUI GPU mode with 5 real websites, checks CMD/conhost absence,
    alternates active interaction (5s) and true idle (55s) windows, logs t = 0..5 min alive status,
    exit code, active CPU%, idle CPU%, Private Bytes, Working Set, and confirms 0 leftover processes.
#>
param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [string]$OutJson = "docs\phase-16.3\data\soak_5min.json",
    [string]$OutTxt = "docs\phase-16.3\data\soak_5min.txt",
    [string]$ErrTxt = "docs\phase-16.3\data\soak_5min_stderr.txt",
    [int]$DurationMinutes = 5
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$jsonPath = Join-Path $repoRoot $OutJson
$txtPath = Join-Path $repoRoot $OutTxt
$errPath = Join-Path $repoRoot $ErrTxt
New-Item -ItemType Directory -Force -Path (Split-Path $jsonPath) | Out-Null

$profileDir = Join-Path $env:TEMP ("helix-p163-soak5m-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
$tmpOut = Join-Path $env:TEMP ("helix-p163-soak-out-" + [Guid]::NewGuid().ToString("N").Substring(0, 8) + ".txt")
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
        pids      = $visited.Count
        private_b = $priv
        ws_b      = $ws
        cpu_total = $cpuSec
    }
}

$argStr = "-M --private --user-data-dir `"$profileDir`" --width 1280 --height 800 " + ($urls -join " ")
$proc = Start-Process -FilePath $BinaryPath -ArgumentList $argStr -WorkingDirectory $env:TEMP -RedirectStandardOutput $tmpOut -RedirectStandardError $errPath -PassThru
Start-Sleep -Seconds 8
$proc.Refresh()

$conhosts = @(Get-CimInstance Win32_Process -Filter "Name='conhost.exe'" -ErrorAction SilentlyContinue |
    Where-Object { [int]$_.ParentProcessId -eq $proc.Id })
$cmdCount = $conhosts.Count

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HelixSoakWin2 {
    [DllImport("user32.dll")] public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
}
"@ -ErrorAction SilentlyContinue

$log = New-Object System.Collections.Generic.List[string]
$samples = @()
$logicalCpus = [Environment]::ProcessorCount
$prev = Get-TreeSnapshot $proc.Id

$header = "min  alive  pids  act_cpu%  idle_cpu%  priv_MiB  ws_MiB  delta_priv_MiB"
$log.Add("CONHOST_CHILDREN_OF_GUI=$cmdCount")
$log.Add("LOGICAL_CPUS=$logicalCpus")
$log.Add($header)
Write-Host $header

$s0 = [pscustomobject]@{
    minute         = 0
    alive          = (-not $proc.HasExited)
    exit_code      = $(if ($proc.HasExited) { [int]$proc.ExitCode } else { $null })
    pids           = $prev.pids
    act_cpu_pct    = 0.0
    idle_cpu_pct   = 0.0
    private_mib    = [math]::Round($prev.private_b / 1MB, 2)
    ws_mib         = [math]::Round($prev.ws_b / 1MB, 2)
    delta_priv_mib = 0.0
}
$samples += $s0
$line0 = ("{0,3}  {1,5}  {2,4}  {3,8:F2}  {4,9:F2}  {5,8:F1}  {6,6:F1}  {7,14:F2}" -f 0, $s0.alive, $s0.pids, 0.0, 0.0, $s0.private_mib, $s0.ws_mib, 0.0)
$log.Add($line0)
Write-Host $line0

$basePriv = $prev.private_b
for ($m = 1; $m -le $DurationMinutes; $m++) {
    $proc.Refresh()
    $tActA = Get-Date
    $snapActA = Get-TreeSnapshot $proc.Id
    if (-not $proc.HasExited -and $proc.MainWindowHandle -ne [IntPtr]::Zero) {
        $hwnd = $proc.MainWindowHandle
        $lParam = [IntPtr]((400 -shl 16) -bor 640)
        $wParam = [IntPtr]((-120) -shl 16)
        [void][HelixSoakWin2]::PostMessageW($hwnd, 0x020A, $wParam, $lParam)
        Start-Sleep -Seconds 2
        [void][HelixSoakWin2]::PostMessageW($hwnd, 0x020A, [IntPtr]((120) -shl 16), $lParam)
        Start-Sleep -Seconds 3
    } else {
        Start-Sleep -Seconds 5
    }
    $tActB = Get-Date
    $snapActB = Get-TreeSnapshot $proc.Id
    $dtAct = ($tActB - $tActA).TotalSeconds
    $dCpuAct = [math]::Max(0.0, $snapActB.cpu_total - $snapActA.cpu_total)
    $actCpuNorm = if ($dtAct -gt 0) { (($dCpuAct / $dtAct) * 100.0) / [math]::Max(1, $logicalCpus) } else { 0.0 }

    $tIdleA = Get-Date
    $snapIdleA = $snapActB
    Start-Sleep -Seconds 55
    $tIdleB = Get-Date
    $proc.Refresh()
    $snapIdleB = Get-TreeSnapshot $proc.Id
    $dtIdle = ($tIdleB - $tIdleA).TotalSeconds
    $dCpuIdle = [math]::Max(0.0, $snapIdleB.cpu_total - $snapIdleA.cpu_total)
    $idleCpuNorm = if ($dtIdle -gt 0) { (($dCpuIdle / $dtIdle) * 100.0) / [math]::Max(1, $logicalCpus) } else { 0.0 }
    $deltaPriv = [math]::Round(($snapIdleB.private_b - $basePriv) / 1MB, 2)

    $s = [pscustomobject]@{
        minute         = $m
        alive          = (-not $proc.HasExited)
        exit_code      = $(if ($proc.HasExited) { [int]$proc.ExitCode } else { $null })
        pids           = $snapIdleB.pids
        act_cpu_pct    = [math]::Round($actCpuNorm, 2)
        idle_cpu_pct   = [math]::Round($idleCpuNorm, 2)
        private_mib    = [math]::Round($snapIdleB.private_b / 1MB, 2)
        ws_mib         = [math]::Round($snapIdleB.ws_b / 1MB, 2)
        delta_priv_mib = $deltaPriv
    }
    $samples += $s
    $line = ("{0,3}  {1,5}  {2,4}  {3,8:F2}  {4,9:F2}  {5,8:F1}  {6,6:F1}  {7,14:F2}" -f $m, $s.alive, $s.pids, $s.act_cpu_pct, $s.idle_cpu_pct, $s.private_mib, $s.ws_mib, $s.delta_priv_mib)
    $log.Add($line)
    Write-Host $line
}

$proc.Refresh()
$exitedEarly = $proc.HasExited
$earlyCode = if ($exitedEarly) { $proc.ExitCode } else { $null }
if (-not $exitedEarly -and $proc.MainWindowHandle -ne [IntPtr]::Zero) {
    [void][HelixSoakWin2]::PostMessageW($proc.MainWindowHandle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
}
$exited = $proc.WaitForExit(10000)
if (-not $exited) {
    try { taskkill /PID $proc.Id /T /F | Out-Null } catch {}
}
Start-Sleep -Seconds 2
$leftover = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue).Count
$log.Add("EXITED_EARLY=$exitedEarly EXIT_CODE=$earlyCode CLEAN_EXIT=$exited LEFTOVER_PROCESSES=$leftover")
Remove-Item -Recurse -Force $profileDir, $tmpOut -ErrorAction SilentlyContinue

$report = [pscustomobject]@{
    timestamp_utc      = (Get-Date).ToUniversalTime().ToString("o")
    binary             = $BinaryPath
    duration_minutes   = $DurationMinutes
    conhost_children   = $cmdCount
    logical_cpus       = $logicalCpus
    exited_early       = $exitedEarly
    early_exit_code    = $earlyCode
    clean_exit         = $exited
    leftover_processes = $leftover
    samples            = $samples
}
$report | ConvertTo-Json -Depth 5 | Set-Content -Path $jsonPath -Encoding UTF8
$log | Set-Content -Path $txtPath -Encoding UTF8
Write-Host "EXITED_EARLY=$exitedEarly EXIT_CODE=$earlyCode CLEAN_EXIT=$exited LEFTOVER_PROCESSES=$leftover CONHOST=$cmdCount"
