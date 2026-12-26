# Phase 16 — Release Media/Memory Benchmark, Fair GUI-vs-GUI Brave A-J & 3x180s Soak Harness
# STRICT SOAK RULE: ALL three soak tests are strictly 180 seconds (T=0s, T=60s, T=120s, T=180s).
# SAFETY:
#   - NEVER touch, enumerate-kill, or close the user's personal Brave browser!
#   - Brave is ALWAYS launched with a fresh temp --user-data-dir and killed ONLY via tracked PID.
#   - Uses System.Diagnostics.ProcessStartInfo so exit codes are never $null.
#   - Cleans up only temp HTTP/profile dirs (NEVER touches repo bottles/).
#   - Windows PowerShell 5.1 compatible.
param(
    [int]$SoakSecs = 180,
    [switch]$UiSoaksOnly,
    [switch]$SkipMediaBench,
    [switch]$SkipMemBench,
    [switch]$SkipGuiComparison,
    [switch]$SkipBrave,
    [switch]$SkipIdleSoak,
    [switch]$SkipMediaSoak,
    [switch]$SkipMixedSoak
)

if ($SoakSecs -ne 180) {
    Write-Error "Phase 16 requires strictly 180-second soak tests (received SoakSecs=$SoakSecs)."
    exit 2
}

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$relDir = Join-Path $repo "crates\helix-servo-shell\target\release"
$helixExe = Join-Path $relDir "helix-servo.exe"
$mediaBenchExe = Join-Path $relDir "media_benchmark.exe"
$memBenchExe = Join-Path $relDir "memory_benchmark.exe"
$outDir = Join-Path $repo "docs\phase-16\data"
if ($UiSoaksOnly) {
    # Preserve the original Phase 16 evidence and run only the three 180s cases.
    $outDir = Join-Path $outDir "ui"
    $SkipMediaBench = $SkipMemBench = $SkipGuiComparison = $SkipBrave = $true
}
$memOutDir = Join-Path $outDir "mem_bench"
$shotDir = Join-Path $repo "docs\phase-16\screenshots"

New-Item -ItemType Directory -Force -Path $outDir | Out-Null
if (-not $SkipMemBench) { New-Item -ItemType Directory -Force -Path $memOutDir | Out-Null }
New-Item -ItemType Directory -Force -Path $shotDir | Out-Null

$requiredBinaries = @($helixExe, $mediaBenchExe)
if (-not $SkipMemBench) { $requiredBinaries += $memBenchExe }
foreach ($req in $requiredBinaries) {
    if (-not (Test-Path $req)) {
        Write-Error "Missing Release binary: $req"
        exit 1
    }
}

$script:SpawnedPids = New-Object System.Collections.Generic.List[int]
$httpDir = Join-Path $env:TEMP ("helix-p16-http-" + $PID)
if ($UiSoaksOnly) {
    $httpDir = Join-Path $env:TEMP ("helix-p16-ui-" + [Guid]::NewGuid().ToString("N"))
    New-Item -ItemType Directory -Path $httpDir -ErrorAction Stop | Out-Null
}
$httpProcs = New-Object System.Collections.Generic.List[System.Diagnostics.Process]

# Add safe Win32 PostMessage helper strictly for posting messages to our OWN spawned HWND.
if (-not ("HelixWin32Post" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HelixWin32Post {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PostMessage(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll")]
    public static extern int GetSystemMetrics(int metric);
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool SetWindowPos(IntPtr hwnd, IntPtr after, int x, int y, int w, int h, uint flags);
}
"@ -ErrorAction SilentlyContinue
}

function Format-ProcessArg([string]$arg) {
    if ($null -eq $arg -or $arg.Length -eq 0) {
        return '""'
    }
    if ($arg -notmatch '[\s"]') {
        return $arg
    }
    $escaped = $arg -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Join-ProcessArgs([string[]]$argList) {
    if (-not $argList -or $argList.Count -eq 0) {
        return ""
    }
    return (($argList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
}

function Register-SpawnedPid([int]$procId) {
    if ($procId -gt 0 -and -not $script:SpawnedPids.Contains($procId)) {
        $script:SpawnedPids.Add($procId)
    }
}

function Stop-SpawnedPidTree([int]$procId) {
    if ($procId -le 0) { return }
    & taskkill.exe /PID $procId /T /F 2>$null | Out-Null
}

function Start-TrackedProcess {
    param(
        [string]$FilePath,
        [string[]]$ArgList,
        [switch]$CaptureStdio,
        [switch]$CreateNoWindow
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    if ($UiSoaksOnly) { $psi.WorkingDirectory = $httpDir }
    $psi.Arguments = Join-ProcessArgs $ArgList
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = [bool]$CreateNoWindow
    $psi.RedirectStandardOutput = [bool]$CaptureStdio
    $psi.RedirectStandardError = [bool]$CaptureStdio

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $started = $proc.Start()
    if (-not $started) {
        throw "Failed to start process: $FilePath $($psi.Arguments)"
    }
    Register-SpawnedPid $proc.Id

    $outTask = $null
    $errTask = $null
    if ($CaptureStdio) {
        $outTask = $proc.StandardOutput.ReadToEndAsync()
        $errTask = $proc.StandardError.ReadToEndAsync()
    }
    return [pscustomobject]@{
        Proc    = $proc
        Id      = [int]$proc.Id
        OutTask = $outTask
        ErrTask = $errTask
    }
}

function Complete-TrackedCapture($handle, [int]$timeoutMs) {
    $timedOut = $false
    if (-not $handle.Proc.WaitForExit($timeoutMs)) {
        $timedOut = $true
        Stop-SpawnedPidTree $handle.Id
        $null = $handle.Proc.WaitForExit(5000)
    }
    $exitCode = -1
    try {
        if ($handle.Proc.HasExited) {
            $exitCode = [int]$handle.Proc.ExitCode
        }
    } catch {
        $exitCode = -1
    }
    $stdOut = ""
    $stdErr = ""
    if ($handle.OutTask) {
        if ($handle.OutTask.Wait(5000)) { $stdOut = $handle.OutTask.Result }
    }
    if ($handle.ErrTask) {
        if ($handle.ErrTask.Wait(5000)) { $stdErr = $handle.ErrTask.Result }
    }
    return [pscustomobject]@{
        ExitCode = $exitCode
        TimedOut = $timedOut
        StdOut   = $stdOut
        StdErr   = $stdErr
    }
}

function Invoke-ExternalCaptured([string]$filePath, [string[]]$argList, [int]$timeoutSec = 300) {
    $handle = Start-TrackedProcess -FilePath $filePath -ArgList $argList -CaptureStdio -CreateNoWindow
    return Complete-TrackedCapture $handle ($timeoutSec * 1000)
}

function Get-GpuMemoryForPids([int[]]$targetPids) {
    if (-not $targetPids -or $targetPids.Count -eq 0) {
        return [pscustomobject]@{ Queried = $false; DedMB = $null; ShrMB = $null }
    }
    try {
        $rows = @(Get-CimInstance -ClassName "Win32_PerfFormattedData_GPUPerformanceCounters_GPUPROCESSMEMORY" -ErrorAction Stop)
        if ($rows.Count -eq 0) {
            return [pscustomobject]@{ Queried = $false; DedMB = $null; ShrMB = $null }
        }
        $pidSet = New-Object System.Collections.Generic.HashSet[int]
        foreach ($tp in $targetPids) { $null = $pidSet.Add([int]$tp) }
        $dedSum = [double]0
        $shrSum = [double]0
        $matched = 0
        foreach ($r in $rows) {
            if ($r.Name -match 'pid_(\d+)_') {
                $rpid = [int]$Matches[1]
                if ($pidSet.Contains($rpid)) {
                    $dedSum += [double]$r.DedicatedUsage
                    $shrSum += [double]$r.SharedUsage
                    $matched++
                }
            }
        }
        if ($matched -eq 0) {
            return [pscustomobject]@{ Queried = $false; DedMB = $null; ShrMB = $null }
        }
        return [pscustomobject]@{
            Queried = $true
            DedMB   = [math]::Round($dedSum / 1MB, 2)
            ShrMB   = [math]::Round($shrSum / 1MB, 2)
        }
    } catch {
        return [pscustomobject]@{ Queried = $false; DedMB = $null; ShrMB = $null }
    }
}

function Get-PrivateWsByPid([int[]]$targetPids) {
    $map = @{}
    if (-not $targetPids -or $targetPids.Count -eq 0) {
        return $map
    }
    try {
        $rows = @(Get-CimInstance -ClassName "Win32_PerfRawData_PerfProc_Process" -ErrorAction Stop |
            Select-Object IDProcess, WorkingSetPrivate)
        $pidSet = New-Object System.Collections.Generic.HashSet[int]
        foreach ($tp in $targetPids) { $null = $pidSet.Add([int]$tp) }
        foreach ($r in $rows) {
            $rpid = [int]$r.IDProcess
            if ($pidSet.Contains($rpid)) {
                $map[$rpid] = [uint64]$r.WorkingSetPrivate
            }
        }
    } catch {
        # Leave map empty -> honestly report N/A
    }
    return $map
}

function Get-ProcessRole([int]$procId, [int]$rootPid, [string]$cmdLine) {
    if ($procId -eq $rootPid) { return 'browser' }
    if (-not $cmdLine) { return 'other' }
    if ($cmdLine -match '--media-process') { return 'media' }
    if ($cmdLine -match '--content-process') { return 'renderer' }
    if ($cmdLine -match '--type=renderer') { return 'renderer' }
    if ($cmdLine -match '--type=gpu|--gpu-process') { return 'gpu' }
    if ($cmdLine -match '--type=utility') { return 'utility' }
    if ($cmdLine -match '--type=') { return 'child' }
    return 'other'
}

function Get-FullTreeSnapshot([int]$rootPid, [hashtable]$prevCpuMap, [double]$elapsedDeltaSec) {
    $all = Get-CimInstance Win32_Process -ErrorAction SilentlyContinue |
        Select-Object ProcessId, ParentProcessId, Name, CommandLine, PrivatePageCount, WorkingSetSize, ThreadCount, HandleCount, UserModeTime, KernelModeTime
    $childMap = @{}
    foreach ($p in $all) {
        $ppid = [int]$p.ParentProcessId
        if (-not $childMap.ContainsKey($ppid)) { $childMap[$ppid] = @() }
        $childMap[$ppid] += [int]$p.ProcessId
    }
    $q = New-Object System.Collections.Queue
    $seen = New-Object System.Collections.Generic.HashSet[int]
    $q.Enqueue($rootPid)
    $null = $seen.Add($rootPid)
    while ($q.Count -gt 0) {
        $cur = [int]$q.Dequeue()
        if ($childMap.ContainsKey($cur)) {
            foreach ($c in $childMap[$cur]) {
                if ($seen.Add([int]$c)) { $q.Enqueue([int]$c) }
            }
        }
    }
    $procs = @($all | Where-Object { $seen.Contains([int]$_.ProcessId) })
    if ($procs.Count -eq 0) {
        return [pscustomobject]@{
            Line      = "procs=0 priv=0.00MB ws=0.00MB ws_priv=N/A cpu=N/A gpu=N/A threads=0 handles=0 []"
            PrivMB    = 0.0
            WsMB      = 0.0
            WsPrivMB  = $null
            CpuPct    = $null
            GpuDedMB  = $null
            GpuShrMB  = $null
            ProcCount = 0
            Threads   = 0
            Handles   = 0
            CpuMap    = @{}
        }
    }
    $pidArr = @($procs | ForEach-Object { [int]$_.ProcessId })
    $pwsMap = Get-PrivateWsByPid $pidArr
    $gpu = Get-GpuMemoryForPids $pidArr

    $privSum = [double]0
    $wsSum = [double]0
    $wsPrivSum = [double]0
    $wsPrivMatched = 0
    $thrSum = 0
    $hndSum = 0
    $newCpuMap = @{}
    $cpuDelta100ns = [double]0
    $hasCpuDelta = $false
    $details = New-Object System.Collections.Generic.List[string]
    $roleTotals = @{}

    foreach ($p in $procs) {
        $pidInt = [int]$p.ProcessId
        $role = Get-ProcessRole $pidInt $rootPid $p.CommandLine
        $priv = [double]$p.PrivatePageCount
        $ws = [double]$p.WorkingSetSize
        $cpu100 = [double]$p.UserModeTime + [double]$p.KernelModeTime
        $newCpuMap[$pidInt] = $cpu100
        if ($prevCpuMap -and $prevCpuMap.ContainsKey($pidInt)) {
            $d = $cpu100 - [double]$prevCpuMap[$pidInt]
            if ($d -ge 0) {
                $cpuDelta100ns += $d
                $hasCpuDelta = $true
            }
        }
        $privSum += $priv
        $wsSum += $ws
        $thrSum += [int]$p.ThreadCount
        $hndSum += [int]$p.HandleCount
        if (-not $roleTotals.ContainsKey($role)) {
            $roleTotals[$role] = [pscustomobject]@{ Count = 0; Priv = 0.0; Ws = 0.0 }
        }
        $roleTotals[$role].Count++
        $roleTotals[$role].Priv += $priv
        $roleTotals[$role].Ws += $ws

        $pwsTxt = "N/A"
        if ($pwsMap.ContainsKey($pidInt)) {
            $pwsVal = [double]$pwsMap[$pidInt]
            $wsPrivSum += $pwsVal
            $wsPrivMatched++
            $pwsTxt = "$([math]::Round($pwsVal / 1MB, 1))MB"
        }
        $details.Add("${role}(pid=${pidInt}):priv=$([math]::Round($priv / 1MB, 1))MB,ws=$([math]::Round($ws / 1MB, 1))MB,ws_priv=$pwsTxt")
    }

    $privMB = [math]::Round($privSum / 1MB, 2)
    $wsMB = [math]::Round($wsSum / 1MB, 2)
    $wsPrivMB = if ($wsPrivMatched -gt 0) { [math]::Round($wsPrivSum / 1MB, 2) } else { $null }
    $wsPrivStr = if ($null -ne $wsPrivMB) { "${wsPrivMB}MB" } else { "N/A" }

    $cpuPct = $null
    $cpuStr = "N/A"
    if ($hasCpuDelta -and $elapsedDeltaSec -gt 0.05) {
        $cpuPct = [math]::Round((($cpuDelta100ns / 10000000.0) / $elapsedDeltaSec) * 100.0, 1)
        $cpuStr = "${cpuPct}%"
    }
    $gpuStr = if ($gpu.Queried) { "ded=$($gpu.DedMB)MB,shr=$($gpu.ShrMB)MB" } else { "N/A" }
    $roleStr = (($roleTotals.Keys | Sort-Object) | ForEach-Object {
        $rt = $roleTotals[$_]
        "${_}(n=$($rt.Count)):priv=$([math]::Round($rt.Priv / 1MB, 1))MB,ws=$([math]::Round($rt.Ws / 1MB, 1))MB"
    }) -join ', '
    $line = "procs=$($procs.Count) priv=${privMB}MB ws=${wsMB}MB ws_priv=$wsPrivStr cpu=$cpuStr gpu=$gpuStr threads=$thrSum handles=$hndSum roles={$roleStr} [$($details -join '; ')]"

    return [pscustomobject]@{
        Line      = $line
        PrivMB    = $privMB
        WsMB      = $wsMB
        WsPrivMB  = $wsPrivMB
        CpuPct    = $cpuPct
        GpuDedMB  = $gpu.DedMB
        GpuShrMB  = $gpu.ShrMB
        ProcCount = $procs.Count
        Threads   = $thrSum
        Handles   = $hndSum
        CpuMap    = $newCpuMap
    }
}

function Run-HelixGuiCase([string]$label, [string[]]$argsList, [int]$sampleAfterSec, [int]$waitTimeoutSec, [System.Text.StringBuilder]$treeSb, [System.Text.StringBuilder]$statsSb) {
    $handle = $null
    try {
        $handle = Start-TrackedProcess -FilePath $helixExe -ArgList $argsList -CaptureStdio
        Start-Sleep -Seconds $sampleAfterSec
        $snap0 = Get-FullTreeSnapshot $handle.Id $null 0.0
        Start-Sleep -Seconds 1
        $snap = Get-FullTreeSnapshot $handle.Id $snap0.CpuMap 1.0
        [void]$treeSb.AppendLine("${label}: $($snap.Line)")
        $res = Complete-TrackedCapture $handle ($waitTimeoutSec * 1000)
        [void]$statsSb.AppendLine("--- $label (exit=$($res.ExitCode), timed_out=$($res.TimedOut)) ---")
        if ($res.StdOut) { [void]$statsSb.AppendLine($res.StdOut.TrimEnd()) }
        if ($res.StdErr) { [void]$statsSb.AppendLine("[stderr] $($res.StdErr.TrimEnd())") }
        return $res
    } finally {
        if ($handle -and -not $handle.Proc.HasExited) {
            Stop-SpawnedPidTree $handle.Id
        }
    }
}

function Run-BraveGuiCase([string]$braveExe, [string]$label, [string[]]$urls, [int]$sampleAfterSec, [System.Text.StringBuilder]$treeSb) {
    $prof = Join-Path $env:TEMP ("helix-p16-brave-" + $label.ToLower() + "-" + $PID)
    if (Test-Path $prof) { Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue }
    New-Item -ItemType Directory -Force -Path $prof | Out-Null
    $handle = $null
    try {
        $bargs = @(
            "--user-data-dir=$prof",
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-extensions",
            "--disable-sync",
            "--disable-background-networking",
            "--autoplay-policy=no-user-gesture-required",
            "--window-size=1280,760"
        ) + $urls
        $handle = Start-TrackedProcess -FilePath $braveExe -ArgList $bargs
        Start-Sleep -Seconds $sampleAfterSec
        $snap0 = Get-FullTreeSnapshot $handle.Id $null 0.0
        Start-Sleep -Seconds 1
        $snap = Get-FullTreeSnapshot $handle.Id $snap0.CpuMap 1.0
        [void]$treeSb.AppendLine("${label}: $($snap.Line)")
        return $snap
    } finally {
        if ($handle -and -not $handle.Proc.HasExited) {
            Stop-SpawnedPidTree $handle.Id
        }
        Start-Sleep -Seconds 2
        Remove-Item -Recurse -Force $prof -ErrorAction SilentlyContinue
    }
}

function Format-SoakSeriesSummary([string]$title, [object[]]$records) {
    $sb = New-Object System.Text.StringBuilder
    if (-not $records -or $records.Count -eq 0) {
        [void]$sb.AppendLine("SOAK_SUMMARY ${title}: no_samples")
        return $sb.ToString()
    }
    $first = $records[0]
    $last = $records[$records.Count - 1]
    $peakPriv = ($records | Measure-Object -Property PrivMB -Maximum).Maximum
    $peakWs = ($records | Measure-Object -Property WsMB -Maximum).Maximum
    $peakThr = ($records | Measure-Object -Property Threads -Maximum).Maximum
    $peakHnd = ($records | Measure-Object -Property Handles -Maximum).Maximum
    $peakProcs = ($records | Measure-Object -Property ProcCount -Maximum).Maximum
    $deltaPriv = [math]::Round($last.PrivMB - $first.PrivMB, 2)
    $deltaWs = [math]::Round($last.WsMB - $first.WsMB, 2)
    $mins = [math]::Max(($last.ElapsedSec - $first.ElapsedSec) / 60.0, 0.001)
    $slopePriv = [math]::Round($deltaPriv / $mins, 2)
    $pwsVals = @($records | Where-Object { $null -ne $_.WsPrivMB } | ForEach-Object { $_.WsPrivMB })
    $peakWsPrivStr = if ($pwsVals.Count -gt 0) { "$(($pwsVals | Measure-Object -Maximum).Maximum)MB" } else { "N/A" }
    $gpuVals = @($records | Where-Object { $null -ne $_.GpuDedMB } | ForEach-Object { $_.GpuDedMB })
    $peakGpuStr = if ($gpuVals.Count -gt 0) { "$(($gpuVals | Measure-Object -Maximum).Maximum)MB" } else { "N/A" }
    [void]$sb.AppendLine("SOAK_SUMMARY ${title}: samples=$($records.Count) priv=$($first.PrivMB)->$($last.PrivMB)MB (peak=${peakPriv}MB delta=${deltaPriv}MB slope=${slopePriv}MB/min) ws=$($first.WsMB)->$($last.WsMB)MB (peak=${peakWs}MB delta=${deltaWs}MB) peak_ws_priv=$peakWsPrivStr peak_gpu_ded=$peakGpuStr peak_procs=$peakProcs peak_threads=$peakThr peak_handles=$peakHnd")
    return $sb.ToString()
}

function Run-HelixSoak180s {
    param(
        [string]$Title,
        [string[]]$Urls,
        [string]$OutPath,
        [switch]$MixedInteractions
    )
    $checkpoints = @(0, 60, 120, 180)
    $autoCloseMs = ($SoakSecs + 10) * 1000
    $argsList = @()
    foreach ($u in $Urls) { $argsList += @("--tab", $u) }
    $argsList += @("-M", "--private", "--width", "1280", "--height", "760", "--auto-close-ms", "$autoCloseMs")
    if ($UiSoaksOnly) { $argsList += @("--user-data-dir", (Join-Path $httpDir "profile-$Title")) }

    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine("=== PHASE 16 SOAK: $Title (strict ${SoakSecs}s, checkpoints T=0/60/120/180s) ===")
    [void]$sb.AppendLine("Timestamp: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')")
    [void]$sb.AppendLine("Tabs: $($Urls -join ' | ')")
    [void]$sb.AppendLine("MixedInteractions: $([bool]$MixedInteractions)")

    $handle = $null
    $records = New-Object System.Collections.Generic.List[object]
    $postedMsgs = 0
    $hwndFound = $false
    try {
        $handle = Start-TrackedProcess -FilePath $helixExe -ArgList $argsList -CaptureStdio
        # Keep the test HWND away from user input, retaining the original 4 s warm-up.
        $warmup = [System.Diagnostics.Stopwatch]::StartNew()
        if ($UiSoaksOnly) {
            while ($warmup.Elapsed.TotalSeconds -lt 4 -and -not $handle.Proc.HasExited) {
                $handle.Proc.Refresh()
                $hwnd = $handle.Proc.MainWindowHandle
                if ($hwnd -ne [IntPtr]::Zero) {
                    $positioned = [HelixWin32Post]::SetWindowPos($hwnd, [IntPtr]::Zero,
                        ([HelixWin32Post]::GetSystemMetrics(0) - 2), ([HelixWin32Post]::GetSystemMetrics(1) - 2), 0, 0, 0x15)
                    [void]$sb.AppendLine("QA_WINDOW_POSITIONED=$positioned")
                    break
                }
                Start-Sleep -Milliseconds 50
            }
        }
        Start-Sleep -Milliseconds ([Math]::Max(0, 4000 - [int]$warmup.ElapsedMilliseconds))
        $sw = [System.Diagnostics.Stopwatch]::StartNew()
        $prevCpu = $null
        $prevSec = 0.0
        $nextCpIdx = 0
        $nextInteractSec = 15

        while ($nextCpIdx -lt $checkpoints.Count -and -not $handle.Proc.HasExited) {
            $el = $sw.Elapsed.TotalSeconds
            $target = [double]$checkpoints[$nextCpIdx]
            if ($el -ge $target) {
                $dt = if ($null -eq $prevCpu) { 0.0 } else { [math]::Max($el - $prevSec, 0.1) }
                $snap = Get-FullTreeSnapshot $handle.Id $prevCpu $dt
                $prevCpu = $snap.CpuMap
                $prevSec = $el
                $records.Add([pscustomobject]@{
                    ElapsedSec = $target
                    PrivMB     = $snap.PrivMB
                    WsMB       = $snap.WsMB
                    WsPrivMB   = $snap.WsPrivMB
                    GpuDedMB   = $snap.GpuDedMB
                    ProcCount  = $snap.ProcCount
                    Threads    = $snap.Threads
                    Handles    = $snap.Handles
                })
                [void]$sb.AppendLine("T=${target}s (actual=$([math]::Round($el,1))s): $($snap.Line)")
                $nextCpIdx++
            }
            if ($MixedInteractions -and $el -ge $nextInteractSec -and $el -lt $SoakSecs) {
                try {
                    $gp = Get-Process -Id $handle.Id -ErrorAction SilentlyContinue
                    if ($gp -and $gp.MainWindowHandle -ne [IntPtr]::Zero) {
                        $hwndFound = $true
                        # PostMessage strictly to our own spawned HWND (never steals global focus!)
                        # WM_KEYDOWN/WM_KEYUP VK_TAB (0x09) + WM_MOUSEWHEEL (0x020A) scroll pulse
                        $wmKeyDown = [uint32]0x0100
                        $wmKeyUp = [uint32]0x0101
                        $wmMouseWheel = [uint32]0x020A
                        $vkTab = [IntPtr]0x09
                        $wheelDelta = if (($postedMsgs % 2) -eq 0) { [IntPtr](-120 -shl 16) } else { [IntPtr](120 -shl 16) }
                        $null = [HelixWin32Post]::PostMessage($gp.MainWindowHandle, $wmKeyDown, $vkTab, [IntPtr]::Zero)
                        $null = [HelixWin32Post]::PostMessage($gp.MainWindowHandle, $wmKeyUp, $vkTab, [IntPtr]::Zero)
                        $null = [HelixWin32Post]::PostMessage($gp.MainWindowHandle, $wmMouseWheel, $wheelDelta, [IntPtr]::Zero)
                        $postedMsgs += 3
                    }
                } catch {
                    # Non-fatal; record honestly below
                }
                $nextInteractSec += 15
            }
            Start-Sleep -Milliseconds 500
        }

        if ($MixedInteractions) {
            [void]$sb.AppendLine("MIXED_INTERACTIONS: hwnd_found=$hwndFound posted_messages=$postedMsgs (PostMessage to own HWND only; zero focus hijack)")
        }
        $res = Complete-TrackedCapture $handle 15000
        [void]$sb.AppendLine("EXIT_CODE=$($res.ExitCode) TIMED_OUT=$($res.TimedOut)")
        if ($res.StdOut) { [void]$sb.AppendLine("--- HELIX STDOUT ---`r`n$($res.StdOut.TrimEnd())") }
        [void]$sb.Append((Format-SoakSeriesSummary $Title $records.ToArray()))
    } finally {
        if ($handle -and -not $handle.Proc.HasExited) {
            Stop-SpawnedPidTree $handle.Id
        }
    }
    $sb.ToString() | Set-Content -Path $OutPath -Encoding UTF8
    Write-Host $sb.ToString()
}

try {
    # Section 0: Live WMF codec probe
    Write-Host "=== 0. LIVE WMF CODEC PROBE (--probe-media) ==="
    $probeRes = Invoke-ExternalCaptured $helixExe @("--probe-media") 30
    $probeText = "EXIT_CODE=$($probeRes.ExitCode)`r`n$($probeRes.StdOut)"
    if ($probeRes.StdErr) { $probeText += "`r`n[stderr]`r`n$($probeRes.StdErr)" }
    $probeText | Set-Content -Path (Join-Path $outDir "media_probe_release.txt") -Encoding UTF8
    Write-Host $probeText

    # Section 1: Standard Release media_benchmark.exe
    if (-not $SkipMediaBench) {
        Write-Host "=== 1. STANDARD RELEASE MEDIA BENCHMARK ==="
        $stdRes = Invoke-ExternalCaptured $mediaBenchExe @($helixExe) 180
        $stdText = "EXIT_CODE=$($stdRes.ExitCode)`r`n$($stdRes.StdOut)"
        if ($stdRes.StdErr) { $stdText += "`r`n[stderr]`r`n$($stdRes.StdErr)" }
        $stdText | Set-Content -Path (Join-Path $outDir "media_benchmark_release.txt") -Encoding UTF8
        Write-Host $stdText
    }

    # Generate reusable synthetic H.264+AAC MP4 fixtures ONCE (480p 3s and 1080p 5s)
    New-Item -ItemType Directory -Force -Path $httpDir | Out-Null
    $mp4_480  = Join-Path $httpDir "sample_480p.mp4"
    $mp4_1080 = Join-Path $httpDir "sample_1080p.mp4"
    Write-Host "=== GENERATING REUSABLE SYNTHETIC MP4 FIXTURES (ONCE) ==="
    if (-not $UiSoaksOnly -or -not $SkipMixedSoak) {
        $g480 = Invoke-ExternalCaptured $mediaBenchExe @($helixExe, "--save-mp4", $mp4_480, "854", "480", "3") 60
        Write-Host "480p fixture exit=$($g480.ExitCode): $($g480.StdOut.Trim())"
        if ($UiSoaksOnly -and $g480.ExitCode -ne 0) { throw "480p fixture failed" }
    }
    if (-not $UiSoaksOnly -or -not $SkipMediaSoak) {
        $g1080 = Invoke-ExternalCaptured $mediaBenchExe @($helixExe, "--save-mp4", $mp4_1080, "1920", "1080", "5") 180
        Write-Host "1080p fixture exit=$($g1080.ExitCode): $($g1080.StdOut.Trim())"
        if ($UiSoaksOnly -and $g1080.ExitCode -ne 0) { throw "1080p fixture failed" }
    }

    # Section 2: Multi-process memory_benchmark.exe (A-L)
    if (-not $SkipMemBench) {
        Write-Host "=== 2. MULTI-PROCESS MEMORY BENCHMARK (SCENARIOS A-L) ==="
        $memPrefix = Join-Path $memOutDir "mem_bench_release"
        $memRes = Invoke-ExternalCaptured $memBenchExe @("--exe", $helixExe, "--out-prefix", $memPrefix, "--tag", "phase16-release", "--quick", "--video-mp4", $mp4_480) 360
        $memText = "EXIT_CODE=$($memRes.ExitCode)`r`n$($memRes.StdOut)"
        if ($memRes.StdErr) { $memText += "`r`n[stderr]`r`n$($memRes.StdErr)" }
        $memText | Set-Content -Path (Join-Path $memOutDir "mem_bench_stdout.txt") -Encoding UTF8
        Write-Host $memText
    }

    # Build shared local HTML fixtures
    foreach ($spec in @(@("480p", "sample_480p.mp4"), @("1080p", "sample_1080p.mp4"))) {
        $lbl = $spec[0]; $fn = $spec[1]
        $html = "<!doctype html><html><head><meta charset='utf-8'><title>Helix P16 Bench ${lbl}</title><style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:contain;display:block}</style></head><body><video src='/${fn}' autoplay muted loop playsinline></video></body></html>"
        Set-Content -Path (Join-Path $httpDir "page_${lbl}.html") -Value $html -Encoding UTF8
    }
    for ($s = 1; $s -le 5; $s++) {
        $hsb = New-Object System.Text.StringBuilder
        [void]$hsb.Append("<!doctype html><html><head><meta charset='utf-8'><title>Local Ordinary Site $s</title>")
        [void]$hsb.Append("<style>body{font-family:system-ui,sans-serif;max-width:820px;margin:2rem auto;line-height:1.6;color:#222}header{border-bottom:2px solid #0a5;padding-bottom:.5rem}article{margin:1rem 0;padding:1rem;background:#f4f6f8;border-radius:6px}</style></head>")
        [void]$hsb.Append("<body><header><h1>Ordinary Local Site #$s</h1><nav>Home · Docs · About</nav></header><main>")
        for ($art = 1; $art -le 8; $art++) {
            [void]$hsb.Append("<article><h2>Section $s.$art</h2><p>Deterministic local article simulating ordinary layout, typography, CSS borders, and reading flow without network variance.</p></article>")
        }
        [void]$hsb.Append("</main></body></html>")
        Set-Content -Path (Join-Path $httpDir "site_${s}.html") -Value $hsb.ToString() -Encoding UTF8
    }
    $jsHeavyHtml = @"
<!doctype html><html><head><meta charset="utf-8"><title>Helix P16 JS-Heavy Bench</title></head>
<body><h1>JS-Heavy Workload</h1><div id="out">running</div><script>
const chunks = [];
for (let i = 0; i < 32; i++) {
  const arr = new Uint8Array(512 * 1024);
  for (let j = 0; j < arr.length; j += 4096) arr[j] = (i + j) & 255;
  chunks.push(arr);
}
const frag = document.createDocumentFragment();
for (let i = 0; i < 600; i++) {
  const el = document.createElement('span');
  el.textContent = 'n' + i + ' ';
  frag.appendChild(el);
}
document.body.appendChild(frag);
let sum = 0;
for (let i = 0; i < chunks.length; i++) sum += chunks[i][0];
document.getElementById('out').textContent = 'done:' + sum + ':mb=' + (chunks.length * 0.5);
</script></body></html>
"@
    Set-Content -Path (Join-Path $httpDir "js_heavy.html") -Value $jsHeavyHtml -Encoding UTF8

    # Start 3 local HTTP servers so Scenario I & Soaks can exercise 5 distinct (scheme, host, port) origins.
    $ports = @(18615, 18616, 18617)
    foreach ($pt in $ports) {
        $hp = Start-TrackedProcess -FilePath "python.exe" -ArgList @("-m", "http.server", "$pt", "--bind", "127.0.0.1", "--directory", $httpDir) -CreateNoWindow
        $httpProcs.Add($hp.Proc)
    }
    Start-Sleep -Milliseconds 1000

    $p1 = $ports[0]; $p2 = $ports[1]; $p3 = $ports[2]
    $url480  = "http://127.0.0.1:$p1/page_480p.html"
    $url1080 = "http://127.0.0.1:$p1/page_1080p.html"
    $urlJs   = "http://127.0.0.1:$p1/js_heavy.html"
    $siteUrls = 1..5 | ForEach-Object { "http://127.0.0.1:$p1/site_${_}.html" }
    $multiOriginUrls = @(
        "http://127.0.0.1:$p1/site_1.html",
        "http://localhost:$p1/site_2.html",
        "http://127.0.0.1:$p2/site_3.html",
        "http://localhost:$p2/site_4.html",
        "http://127.0.0.1:$p3/site_5.html"
    )
    $shot1080 = Join-Path $shotDir "gui_p16_1080p.png"

    # Section 3: Fair GUI-vs-GUI comparison A-J
    if (-not $SkipGuiComparison) {
        $treeSb  = New-Object System.Text.StringBuilder
        $statsSb = New-Object System.Text.StringBuilder
        [void]$treeSb.AppendLine("=== PHASE 16 FAIR GUI-VS-GUI COMPARISON A-J (1280x760 native GPU window, no --headless) ===")
        [void]$treeSb.AppendLine("Timestamp: $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')")
        [void]$treeSb.AppendLine("Metrics: Private Bytes, Working Set Total, Private Working Set (or N/A), CPU%, GPU Ded/Shr (or N/A), Threads, Handles, Role Breakdown")
        [void]$statsSb.AppendLine("=== PHASE 16 RELEASE NATIVE GPU GUI STATS ===")

        Write-Host "=== 3. HELIX NATIVE GPU GUI SCENARIOS A-J (1280x760) ==="
        $t1 = @("--tab", "about:blank")
        $t5 = @(); for ($i = 0; $i -lt 5; $i++) { $t5 += @("--tab", "about:blank") }
        $t10 = @(); for ($i = 0; $i -lt 10; $i++) { $t10 += @("--tab", "about:blank") }
        $tSites5 = @(); foreach ($u in $siteUrls) { $tSites5 += @("--tab", $u) }
        $tMulti5 = @(); foreach ($u in $multiOriginUrls) { $tMulti5 += @("--tab", $u) }

        $null = Run-HelixGuiCase "HELIX_A_EMPTY_BROWSER"      ($t1 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "10000")) 4 20 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_B_5_BLANK_TABS"       ($t5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "7500")) 5 16 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_C_10_BLANK_TABS"      ($t10 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "8500")) 6 18 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_D_5_LOCAL_SITES"      ($tSites5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "9500")) 6 20 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_E_JS_HEAVY"           @("--tab", $urlJs, "-M", "--width", "1280", "--height", "760", "--auto-close-ms", "9500") 6 20 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_F_1080P_VIDEO"        @("--tab", $url1080, "-M", "--width", "1280", "--height", "760", "--screenshot", $shot1080, "--auto-close-ms", "12000") 7 22 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_G_10_TABS_PLUS_VIDEO" ($t10 + @("--tab", $url480, "-M", "--width", "1280", "--height", "760", "--auto-close-ms", "12000")) 7 22 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_H_BACKGROUND_IDLE"    ($tSites5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "25000")) 20 35 $treeSb $statsSb
        $null = Run-HelixGuiCase "HELIX_I_MULTI_ORIGIN"       ($tMulti5 + @("-M", "--width", "1280", "--height", "760", "--auto-close-ms", "9500")) 6 20 $treeSb $statsSb

        $jRes = Run-HelixGuiCase "HELIX_J_CLOSE_TABS_CLEANUP" ($tSites5 + @("-M", "--width", "1280", "--height", "760", "--lifecycle-test", "--auto-close-ms", "45000")) 6 70 $treeSb $statsSb
        if ($jRes -and $jRes.StdOut) {
            $lcLines = @($jRes.StdOut -split "`r?`n" | Where-Object { $_ -like "LIFECYCLE_JSON=*" })
            foreach ($lcl in $lcLines) { [void]$treeSb.AppendLine("HELIX_J_LIFECYCLE: $lcl") }
        }

        if (-not $SkipBrave) {
            $braveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe"
            if (Test-Path $braveExe) {
                Write-Host "=== 3B. BRAVE STABLE FAIR GUI-VS-GUI COMPARISON A-J (TEMP PROFILE ONLY) ==="
                $bVer = (Get-Item $braveExe).VersionInfo.ProductVersion
                [void]$treeSb.AppendLine("BRAVE_VERSION=$bVer")
                $null = Run-BraveGuiCase $braveExe "BRAVE_A_EMPTY_BROWSER"      @("about:blank") 6 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_B_5_BLANK_TABS"       @("about:blank","about:blank","about:blank","about:blank","about:blank") 7 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_C_10_BLANK_TABS"      @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank") 8 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_D_5_LOCAL_SITES"      $siteUrls 7 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_E_JS_HEAVY"           @($urlJs) 7 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_F_1080P_VIDEO"        @($url1080) 7 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_G_10_TABS_PLUS_VIDEO" (@("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank") + @($url480)) 8 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_H_BACKGROUND_IDLE"    $siteUrls 20 $treeSb
                $null = Run-BraveGuiCase $braveExe "BRAVE_I_MULTI_ORIGIN"       $multiOriginUrls 7 $treeSb
                $jBrave = Run-BraveGuiCase $braveExe "BRAVE_J_BEFORE_CLOSE_5_SITES" $siteUrls 7 $treeSb
                [void]$treeSb.AppendLine("BRAVE_J_CLOSE_TABS_CLEANUP: before_priv=$($jBrave.PrivMB)MB before_ws=$($jBrave.WsMB)MB after_close_delta=N/A (automated tab-close without global focus hijack unavailable via Brave CLI; compare against BRAVE_A_EMPTY_BROWSER baseline)")
            } else {
                [void]$treeSb.AppendLine("BRAVE_STATUS=NOT_INSTALLED")
            }
        }

        $left = @(Get-Process -Name "helix-servo", "media_benchmark", "memory_benchmark" -ErrorAction SilentlyContinue).Count
        [void]$treeSb.AppendLine("LEFTOVER_HELIX=$left")
        $treeSb.ToString()  | Set-Content -Path (Join-Path $outDir "gui_vs_brave_p16.txt") -Encoding UTF8
        $statsSb.ToString() | Set-Content -Path (Join-Path $outDir "release_gpu_gui_p16.txt") -Encoding UTF8
        Write-Host $treeSb.ToString()
    }

    # Section 4: ALL THREE STRICTLY 180-SECOND SOAK TESTS (T=0/60/120/180s)
    if (-not $SkipIdleSoak) {
        Write-Host "=== 4.1 BROWSER IDLE SOAK (STRICT 180s, MULTI-ORIGIN) ==="
        Run-HelixSoak180s -Title "BROWSER_IDLE_MULTI_ORIGIN_180S" -Urls $multiOriginUrls -OutPath (Join-Path $outDir "soak_idle_180s.txt")
    }

    if (-not $SkipMediaSoak) {
        Write-Host "=== 4.2 MEDIA PLAYBACK SOAK (STRICT 180s, REAL 1080P VIDEO) ==="
        $mediaSoakArgs = @($helixExe, "--seek-loop-secs", "$SoakSecs", "--soak-res", "1080p")
        if (Test-Path $mp4_1080) {
            $mediaSoakArgs += @("--soak-mp4", $mp4_1080)
        }
        $msRes = Invoke-ExternalCaptured $mediaBenchExe $mediaSoakArgs ($SoakSecs + 90)
        $msText = "EXIT_CODE=$($msRes.ExitCode) TIMED_OUT=$($msRes.TimedOut)`r`n$($msRes.StdOut)"
        if ($msRes.StdErr) { $msText += "`r`n[stderr]`r`n$($msRes.StdErr)" }
        $msText | Set-Content -Path (Join-Path $outDir "soak_media_1080p_180s.txt") -Encoding UTF8
        Write-Host $msText
    }

    if (-not $SkipMixedSoak) {
        Write-Host "=== 4.3 MIXED WORKLOAD SOAK (STRICT 180s, MULTI-ORIGIN + VIDEO + INTERACTIONS) ==="
        $mixedUrls = $multiOriginUrls + @($url480)
        Run-HelixSoak180s -Title "MIXED_WORKLOAD_MULTI_ORIGIN_VIDEO_180S" -Urls $mixedUrls -OutPath (Join-Path $outDir "soak_mixed_180s.txt") -MixedInteractions
    }

    $finalLeft = @(Get-Process -Name "helix-servo", "media_benchmark", "memory_benchmark" -ErrorAction SilentlyContinue).Count
    Write-Host "LEFTOVER_HELIX=$finalLeft"
} finally {
    foreach ($hp in $httpProcs) {
        if ($hp -and -not $hp.HasExited) {
            Stop-SpawnedPidTree $hp.Id
        }
    }
    # The soak runners already wait on their own process handles. Avoid PID reuse.
    if (-not $UiSoaksOnly) {
        foreach ($sp in $script:SpawnedPids) {
            $p = Get-Process -Id $sp -ErrorAction SilentlyContinue
            if ($p -and -not $p.HasExited) {
                Stop-SpawnedPidTree $sp
            }
        }
    }
    $tempParent = [IO.Path]::GetFullPath($env:TEMP).TrimEnd('\')
    $absoluteHttp = [IO.Path]::GetFullPath($httpDir)
    if ([IO.Path]::GetDirectoryName($absoluteHttp) -eq $tempParent -and
        [IO.Path]::GetFileName($absoluteHttp) -match '^helix-p16-(http-[0-9]+|ui-[a-f0-9]{32})$') {
        Remove-Item -LiteralPath $absoluteHttp -Recurse -Force -ErrorAction SilentlyContinue
    }
}
