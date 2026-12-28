# Phase 16.5 - True 30-Minute (1,800s) Multi-Tab Endurance Soak Test
# Windows PowerShell 5.1 compatible (ASCII only, no && / ||, ProcessStartInfo).
#
# Checkpoints: t = 0, 5, 10, 15, 20, 25, 30 min (strictly 1,800s default).
# Per 5-min block:
#   1. Periodic interactions (wheel scroll, right-click open / Esc close,
#      F12 DevTools open / close, optional foreground Ctrl+Tab / Ctrl+T / Ctrl+W).
#   2. True idle window (zero messages sent) measuring idle_cpu% (target < 2%).
# Records per checkpoint:
#   minute, actual_sec, alive, exit_code, pids, act_cpu_pct, idle_cpu_pct,
#   idle_tail60_cpu_pct, private_mib, ws_mib, delta_priv_mib, handles,
#   gdi_objects, user_objects, interaction_log.
# SAFETY:
#   - Isolated temp --user-data-dir and temp CWD.
#   - Kills ONLY tracked PIDs spawned by this script.
#   - Verifies CONHOST=0, CLEAN_EXIT, LEFTOVER_PROCESSES=0, BOTTLES_LEAKED=0.

param(
    [Parameter(Mandatory = $true)]
    [string]$BinaryPath,
    [string]$OutJson = "docs\phase-16.5\data\soak_30min.json",
    [string]$OutTxt = "docs\phase-16.5\data\soak_30min.txt",
    [string]$ErrTxt = "docs\phase-16.5\data\soak_30min_stderr.txt",
    [int]$DurationMinutes = 30,
    [int]$SampleIntervalMinutes = 5,
    [switch]$IncludeLocalVideo,
    [switch]$DisableForegroundShortcuts
)

$ErrorActionPreference = "Stop"
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path

function Resolve-RepoPath {
    param([string]$PathValue)
    if ([string]::IsNullOrWhiteSpace($PathValue)) { return $PathValue }
    if ([System.IO.Path]::IsPathRooted($PathValue)) { return $PathValue }
    return (Join-Path $repoRoot $PathValue)
}

$BinaryPath = Resolve-RepoPath $BinaryPath
$jsonPath = Resolve-RepoPath $OutJson
$txtPath = Resolve-RepoPath $OutTxt
$errPath = Resolve-RepoPath $ErrTxt

if (-not (Test-Path $BinaryPath)) {
    throw "Missing binary: $BinaryPath"
}
if ($DurationMinutes -lt 1 -or $SampleIntervalMinutes -lt 1) {
    throw "DurationMinutes and SampleIntervalMinutes must be >= 1"
}

New-Item -ItemType Directory -Force -Path (Split-Path $jsonPath) | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path $txtPath) | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path $errPath) | Out-Null

if (-not ("HelixSoak30Win32" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HelixSoak30Win32 {
    [DllImport("user32.dll", SetLastError = true)]
    public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", SetLastError = true)]
    public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
    [DllImport("user32.dll")]
    public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")]
    public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]
    public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);

    public const uint WM_CLOSE = 0x0010;
    public const uint WM_KEYDOWN = 0x0100;
    public const uint WM_KEYUP = 0x0101;
    public const uint WM_RBUTTONDOWN = 0x0204;
    public const uint WM_RBUTTONUP = 0x0205;
    public const uint WM_MOUSEWHEEL = 0x020A;
    public const uint MK_RBUTTON = 0x0002;
    public const uint VK_ESCAPE = 0x1B;
    public const uint VK_F12 = 0x7B;
    public const byte VK_TAB = 0x09;
    public const byte VK_CONTROL = 0x11;
    public const byte VK_T = 0x54;
    public const byte VK_W = 0x57;
    public const uint KEYEVENTF_KEYUP = 0x0002;
    public const uint GR_GDIOBJECTS = 0;
    public const uint GR_USEROBJECTS = 1;
}
"@ -ErrorAction Stop
}

$bottlesDir = Join-Path $repoRoot "bottles"
function Get-BottlesFileCount {
    if (-not (Test-Path $bottlesDir)) { return 0 }
    return @(Get-ChildItem -Path $bottlesDir -Recurse -File -ErrorAction SilentlyContinue).Count
}

function Format-ProcessArg {
    param([string]$Value)
    if ($null -eq $Value -or $Value.Length -eq 0) { return '""' }
    if ($Value -notmatch '[\s"]') { return $Value }
    $escaped = $Value -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Join-ProcessArgs {
    param([string[]]$ArgList)
    if (-not $ArgList -or $ArgList.Count -eq 0) { return "" }
    return (($ArgList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
}

function Get-TreeSnapshot {
    param([int]$RootPid)
    $all = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId -ErrorAction SilentlyContinue)
    $childMap = @{}
    foreach ($p in $all) {
        $ppid = [int]$p.ParentProcessId
        if (-not $childMap.ContainsKey($ppid)) { $childMap[$ppid] = New-Object System.Collections.Generic.List[int] }
        [void]$childMap[$ppid].Add([int]$p.ProcessId)
    }
    $visited = New-Object System.Collections.Generic.HashSet[int]
    $q = New-Object System.Collections.Generic.Queue[int]
    [void]$visited.Add($RootPid)
    $q.Enqueue($RootPid)
    while ($q.Count -gt 0) {
        $cur = $q.Dequeue()
        if ($childMap.ContainsKey($cur)) {
            foreach ($cid in $childMap[$cur]) {
                if ($visited.Add($cid)) { $q.Enqueue($cid) }
            }
        }
    }
    $aliveCount = 0
    $priv = [int64]0
    $ws = [int64]0
    $cpuSec = 0.0
    $handles = [int64]0
    $gdi = [int64]0
    $usr = [int64]0
    foreach ($pidVal in $visited) {
        try {
            $gp = Get-Process -Id $pidVal -ErrorAction Stop
            $aliveCount++
            $priv += [int64]$gp.PrivateMemorySize64
            $ws += [int64]$gp.WorkingSet64
            $handles += [int64]$gp.HandleCount
            try { $cpuSec += [double]$gp.TotalProcessorTime.TotalSeconds } catch { }
            try {
                if ($gp.Handle -ne [IntPtr]::Zero) {
                    $gdi += [int64][HelixSoak30Win32]::GetGuiResources($gp.Handle, [HelixSoak30Win32]::GR_GDIOBJECTS)
                    $usr += [int64][HelixSoak30Win32]::GetGuiResources($gp.Handle, [HelixSoak30Win32]::GR_USEROBJECTS)
                }
            } catch { }
        } catch { }
    }
    return [pscustomobject]@{
        pids         = $aliveCount
        private_b    = $priv
        ws_b         = $ws
        cpu_total    = $cpuSec
        handles      = $handles
        gdi_objects  = $gdi
        user_objects = $usr
    }
}

function Send-CtrlComboSafe {
    param([IntPtr]$Hwnd, [byte]$VkKey)
    if ($Hwnd -eq [IntPtr]::Zero) { return $false }
    if ([HelixSoak30Win32]::GetForegroundWindow() -ne $Hwnd) {
        [void][HelixSoak30Win32]::SetForegroundWindow($Hwnd)
        Start-Sleep -Milliseconds 120
    }
    if ([HelixSoak30Win32]::GetForegroundWindow() -ne $Hwnd) {
        return $false
    }
    try {
        [HelixSoak30Win32]::keybd_event([HelixSoak30Win32]::VK_CONTROL, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 40
        [HelixSoak30Win32]::keybd_event($VkKey, 0, 0, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 60
        [HelixSoak30Win32]::keybd_event($VkKey, 0, [HelixSoak30Win32]::KEYEVENTF_KEYUP, [UIntPtr]::Zero)
        Start-Sleep -Milliseconds 40
    } finally {
        [HelixSoak30Win32]::keybd_event([HelixSoak30Win32]::VK_CONTROL, 0, [HelixSoak30Win32]::KEYEVENTF_KEYUP, [UIntPtr]::Zero)
    }
    return $true
}

function Invoke-SoakInteractionBlock {
    param(
        [System.Diagnostics.Process]$Proc,
        [bool]$AllowFg
    )
    $Proc.Refresh()
    if ($Proc.HasExited -or $Proc.MainWindowHandle -eq [IntPtr]::Zero) {
        return "skipped(no_hwnd_or_exited)"
    }
    $hwnd = $Proc.MainWindowHandle
    $notes = New-Object System.Collections.Generic.List[string]
    $lCenter = [IntPtr]((400 -shl 16) -bor 640)

    # 1. Wheel scroll down and up (no focus hijack).
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_MOUSEWHEEL, [IntPtr]((-240) -shl 16), $lCenter)
    Start-Sleep -Milliseconds 900
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_MOUSEWHEEL, [IntPtr]((240) -shl 16), $lCenter)
    Start-Sleep -Milliseconds 900
    [void]$notes.Add("wheel=ok")

    # 2. Right-click context menu open, then Esc close (no focus hijack).
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_RBUTTONDOWN, [IntPtr][HelixSoak30Win32]::MK_RBUTTON, $lCenter)
    Start-Sleep -Milliseconds 80
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_RBUTTONUP, [IntPtr]::Zero, $lCenter)
    Start-Sleep -Milliseconds 800
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_KEYDOWN, [IntPtr][HelixSoak30Win32]::VK_ESCAPE, [IntPtr]1)
    Start-Sleep -Milliseconds 40
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_KEYUP, [IntPtr][HelixSoak30Win32]::VK_ESCAPE, [IntPtr]0xC0000001)
    Start-Sleep -Milliseconds 700
    [void]$notes.Add("rclick_esc=ok")

    # 3. F12 DevTools open, wait 3s, F12 close (no focus hijack).
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_KEYDOWN, [IntPtr][HelixSoak30Win32]::VK_F12, [IntPtr]1)
    Start-Sleep -Milliseconds 40
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_KEYUP, [IntPtr][HelixSoak30Win32]::VK_F12, [IntPtr]0xC0000001)
    Start-Sleep -Seconds 3
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_KEYDOWN, [IntPtr][HelixSoak30Win32]::VK_F12, [IntPtr]1)
    Start-Sleep -Milliseconds 40
    [void][HelixSoak30Win32]::PostMessageW($hwnd, [HelixSoak30Win32]::WM_KEYUP, [IntPtr][HelixSoak30Win32]::VK_F12, [IntPtr]0xC0000001)
    Start-Sleep -Seconds 1
    [void]$notes.Add("f12_toggle=ok")

    # 4. Tab switch (Ctrl+Tab), new tab (Ctrl+T), close tab (Ctrl+W) via foreground SendInput when enabled.
    if ($AllowFg) {
        $swOk = Send-CtrlComboSafe -Hwnd $hwnd -VkKey ([HelixSoak30Win32]::VK_TAB)
        Start-Sleep -Milliseconds 1200
        $ntOk = Send-CtrlComboSafe -Hwnd $hwnd -VkKey ([HelixSoak30Win32]::VK_T)
        Start-Sleep -Milliseconds 1500
        $clOk = if ($ntOk) { Send-CtrlComboSafe -Hwnd $hwnd -VkKey ([HelixSoak30Win32]::VK_W) } else { $false }
        Start-Sleep -Milliseconds 800
        [void]$notes.Add("ctrl_tab=$swOk,ctrl_t=$ntOk,ctrl_w=$clOk")
    } else {
        [void]$notes.Add("ctrl_shortcuts=disabled")
    }

    return ($notes -join ";")
}

$bottlesBefore = Get-BottlesFileCount
$workDir = Join-Path $env:TEMP ("helix-p165-soak30m-" + [Guid]::NewGuid().ToString("N").Substring(0, 8))
$profileDir = Join-Path $workDir "profile"
$httpDir = Join-Path $workDir "http"
New-Item -ItemType Directory -Force -Path $profileDir | Out-Null
$httpProc = $null
$proc = $null
$outTask = $null
$errTask = $null

$urls = @(
    "https://en.wikipedia.org/wiki/Rust_(programming_language)",
    "https://developer.mozilla.org/",
    "https://github.com/",
    "https://www.google.com/",
    "https://www.bbc.com/news"
)

try {
    if ($IncludeLocalVideo) {
        $mediaBenchExe = Join-Path (Split-Path $BinaryPath -Parent) "media_benchmark.exe"
        if (Test-Path $mediaBenchExe) {
            New-Item -ItemType Directory -Force -Path $httpDir | Out-Null
            $mp4Path = Join-Path $httpDir "loop_480p.mp4"
            $prevEap = $ErrorActionPreference
            $ErrorActionPreference = "Continue"
            $gen = & $mediaBenchExe $BinaryPath --save-mp4 $mp4Path 854 480 3 2>$null
            $genExit = $LASTEXITCODE
            $ErrorActionPreference = $prevEap
            if ($genExit -eq 0 -and (Test-Path $mp4Path)) {
                $htmlPath = Join-Path $httpDir "video.html"
                $html = "<!doctype html><html><head><meta charset='utf-8'><title>Helix Soak Video</title><style>body{margin:0;background:#111}video{width:100vw;height:100vh;object-fit:contain;display:block}</style></head><body><video src='/loop_480p.mp4' autoplay muted loop playsinline></video></body></html>"
                [System.IO.File]::WriteAllText($htmlPath, $html, [System.Text.Encoding]::UTF8)
                $port = 18650
                $hPsi = New-Object System.Diagnostics.ProcessStartInfo
                $hPsi.FileName = "python.exe"
                $hPsi.Arguments = "-m http.server $port --bind 127.0.0.1 --directory `"$httpDir`""
                $hPsi.UseShellExecute = $false
                $hPsi.CreateNoWindow = $true
                $httpProc = New-Object System.Diagnostics.Process
                $httpProc.StartInfo = $hPsi
                [void]$httpProc.Start()
                Start-Sleep -Milliseconds 800
                $urls += "http://127.0.0.1:$port/video.html"
            }
        }
    }

    $argList = @("-M", "--private", "--user-data-dir", $profileDir, "--width", "1280", "--height", "800") + $urls
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $BinaryPath
    $psi.Arguments = Join-ProcessArgs -ArgList $argList
    $psi.WorkingDirectory = $workDir
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $false
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $psi.StandardOutputEncoding = [System.Text.Encoding]::UTF8
    $psi.StandardErrorEncoding = [System.Text.Encoding]::UTF8

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    [void]$proc.Start()
    $outTask = $proc.StandardOutput.ReadToEndAsync()
    $errTask = $proc.StandardError.ReadToEndAsync()

    # Initial warmup so all tabs start loading and GUI HWND settles.
    Start-Sleep -Seconds 10
    $proc.Refresh()

    $conhosts = @(Get-CimInstance Win32_Process -Filter "Name='conhost.exe'" -ErrorAction SilentlyContinue |
        Where-Object { [int]$_.ParentProcessId -eq $proc.Id })
    $cmdCount = $conhosts.Count

    $logicalCpus = [Environment]::ProcessorCount
    $startTime = Get-Date
    $baseSnap = Get-TreeSnapshot -RootPid $proc.Id
    $basePriv = $baseSnap.private_b
    $allowFg = (-not [bool]$DisableForegroundShortcuts)

    $log = New-Object System.Collections.Generic.List[string]
    $samples = @()
    $timestampUtc = $startTime.ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    $log.Add("=== PHASE 16.5 - 30-MINUTE ENDURANCE SOAK ($DurationMinutes min, step $SampleIntervalMinutes min) ===")
    $log.Add("TIMESTAMP_UTC=$timestampUtc")
    $log.Add("BINARY=$BinaryPath")
    $log.Add("URLS=$($urls -join ' | ')")
    $log.Add("CONHOST_CHILDREN_OF_GUI=$cmdCount")
    $log.Add("LOGICAL_CPUS=$logicalCpus")
    $log.Add("ALLOW_FOREGROUND_SHORTCUTS=$allowFg")
    $header = "min  sec    alive  pids  act_cpu%  idle_cpu%  tail60%  priv_MiB  ws_MiB  delta_MiB  handles  gdi   usr   interactions"
    $log.Add($header)
    Write-Host $header

    $s0 = [pscustomobject]@{
        minute              = 0
        actual_sec          = 0.0
        alive               = (-not $proc.HasExited)
        exit_code           = $(if ($proc.HasExited) { [int]$proc.ExitCode } else { $null })
        pids                = $baseSnap.pids
        act_cpu_pct         = 0.0
        idle_cpu_pct        = 0.0
        idle_tail60_cpu_pct = 0.0
        private_mib         = [math]::Round($baseSnap.private_b / 1MB, 2)
        ws_mib              = [math]::Round($baseSnap.ws_b / 1MB, 2)
        delta_priv_mib      = 0.0
        handles             = $baseSnap.handles
        gdi_objects         = $baseSnap.gdi_objects
        user_objects        = $baseSnap.user_objects
        interactions        = "warmup_complete"
    }
    $samples += $s0
    $line0 = ("{0,3}  {1,5:F0}  {2,5}  {3,4}  {4,8:F2}  {5,9:F2}  {6,7:F2}  {7,8:F1}  {8,6:F1}  {9,9:F2}  {10,7}  {11,4}  {12,4}  {13}" -f 0, 0, $s0.alive, $s0.pids, 0.0, 0.0, 0.0, $s0.private_mib, $s0.ws_mib, 0.0, $s0.handles, $s0.gdi_objects, $s0.user_objects, $s0.interactions)
    $log.Add($line0)
    Write-Host $line0

    $blockSec = $SampleIntervalMinutes * 60
    $totalBlocks = [int][math]::Ceiling($DurationMinutes / [double]$SampleIntervalMinutes)
    $exitedEarly = $false
    $earlyCode = $null

    for ($b = 1; $b -le $totalBlocks; $b++) {
        $targetMin = [math]::Min($b * $SampleIntervalMinutes, $DurationMinutes)
        $targetElapsedSec = $targetMin * 60

        $proc.Refresh()
        if ($proc.HasExited) {
            $exitedEarly = $true
            $earlyCode = [int]$proc.ExitCode
            $actualSec = [math]::Round(((Get-Date) - $startTime).TotalSeconds, 1)
            $sDead = [pscustomobject]@{
                minute              = $targetMin
                actual_sec          = $actualSec
                alive               = $false
                exit_code           = $earlyCode
                pids                = 0
                act_cpu_pct         = 0.0
                idle_cpu_pct        = 0.0
                idle_tail60_cpu_pct = 0.0
                private_mib         = 0.0
                ws_mib              = 0.0
                delta_priv_mib      = 0.0
                handles             = 0
                gdi_objects         = 0
                user_objects        = 0
                interactions        = "exited_early"
            }
            $samples += $sDead
            $lineDead = ("{0,3}  {1,5:F0}  {2,5}  {3,4}  {4,8:F2}  {5,9:F2}  {6,7:F2}  {7,8:F1}  {8,6:F1}  {9,9:F2}  {10,7}  {11,4}  {12,4}  {13}" -f $targetMin, $actualSec, $false, 0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0, 0, 0, "exited_early($earlyCode)")
            $log.Add($lineDead)
            Write-Host $lineDead
            break
        }

        # Active interaction window.
        $tActA = Get-Date
        $snapActA = Get-TreeSnapshot -RootPid $proc.Id
        $interactNote = Invoke-SoakInteractionBlock -Proc $proc -AllowFg $allowFg
        $tActB = Get-Date
        $snapActB = Get-TreeSnapshot -RootPid $proc.Id
        $dtAct = ($tActB - $tActA).TotalSeconds
        $dCpuAct = [math]::Max(0.0, $snapActB.cpu_total - $snapActA.cpu_total)
        $actCpuNorm = if ($dtAct -gt 0.05) { (($dCpuAct / $dtAct) * 100.0) / [math]::Max(1, $logicalCpus) } else { 0.0 }

        # True idle window until target checkpoint time, sampling tail 60s separately.
        $tIdleA = Get-Date
        $snapIdleA = $snapActB
        $tTailA = $null
        $snapTailA = $null
        $tailWindowSec = [math]::Min(60, [math]::Max(10, [int]($blockSec / 4)))

        while (-not $proc.HasExited) {
            $now = Get-Date
            $elapsed = ($now - $startTime).TotalSeconds
            $remain = $targetElapsedSec - $elapsed
            if ($null -eq $tTailA -and $remain -le $tailWindowSec) {
                $tTailA = $now
                $snapTailA = Get-TreeSnapshot -RootPid $proc.Id
            }
            if ($remain -le 0.25) {
                break
            }
            $sleepMs = [int][math]::Min(2000, [math]::Max(200, ($remain * 1000)))
            Start-Sleep -Milliseconds $sleepMs
            $proc.Refresh()
        }

        $tIdleB = Get-Date
        $proc.Refresh()
        $snapIdleB = Get-TreeSnapshot -RootPid $proc.Id
        $actualSec = [math]::Round(($tIdleB - $startTime).TotalSeconds, 1)

        $dtIdle = ($tIdleB - $tIdleA).TotalSeconds
        $dCpuIdle = [math]::Max(0.0, $snapIdleB.cpu_total - $snapIdleA.cpu_total)
        $idleCpuNorm = if ($dtIdle -gt 0.05) { (($dCpuIdle / $dtIdle) * 100.0) / [math]::Max(1, $logicalCpus) } else { 0.0 }

        $tailCpuNorm = $idleCpuNorm
        if ($null -ne $tTailA -and $null -ne $snapTailA) {
            $dtTail = ($tIdleB - $tTailA).TotalSeconds
            $dCpuTail = [math]::Max(0.0, $snapIdleB.cpu_total - $snapTailA.cpu_total)
            if ($dtTail -gt 0.05) {
                $tailCpuNorm = (($dCpuTail / $dtTail) * 100.0) / [math]::Max(1, $logicalCpus)
            }
        }

        $deltaPriv = [math]::Round(($snapIdleB.private_b - $basePriv) / 1MB, 2)
        $isAlive = (-not $proc.HasExited)
        $exitNow = if ($isAlive) { $null } else { [int]$proc.ExitCode }

        $s = [pscustomobject]@{
            minute              = $targetMin
            actual_sec          = $actualSec
            alive               = $isAlive
            exit_code           = $exitNow
            pids                = $snapIdleB.pids
            act_cpu_pct         = [math]::Round($actCpuNorm, 2)
            idle_cpu_pct        = [math]::Round($idleCpuNorm, 2)
            idle_tail60_cpu_pct = [math]::Round($tailCpuNorm, 2)
            private_mib         = [math]::Round($snapIdleB.private_b / 1MB, 2)
            ws_mib              = [math]::Round($snapIdleB.ws_b / 1MB, 2)
            delta_priv_mib      = $deltaPriv
            handles             = $snapIdleB.handles
            gdi_objects         = $snapIdleB.gdi_objects
            user_objects        = $snapIdleB.user_objects
            interactions        = $interactNote
        }
        $samples += $s
        $line = ("{0,3}  {1,5:F0}  {2,5}  {3,4}  {4,8:F2}  {5,9:F2}  {6,7:F2}  {7,8:F1}  {8,6:F1}  {9,9:F2}  {10,7}  {11,4}  {12,4}  {13}" -f $targetMin, $actualSec, $s.alive, $s.pids, $s.act_cpu_pct, $s.idle_cpu_pct, $s.idle_tail60_cpu_pct, $s.private_mib, $s.ws_mib, $s.delta_priv_mib, $s.handles, $s.gdi_objects, $s.user_objects, $s.interactions)
        $log.Add($line)
        Write-Host $line

        if (-not $isAlive) {
            $exitedEarly = $true
            $earlyCode = $exitNow
            break
        }
    }

    $proc.Refresh()
    if (-not $proc.HasExited) {
        $exitedEarly = $false
        $earlyCode = $null
        if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
            [void][HelixSoak30Win32]::PostMessageW($proc.MainWindowHandle, [HelixSoak30Win32]::WM_CLOSE, [IntPtr]::Zero, [IntPtr]::Zero)
        }
    } else {
        $exitedEarly = $true
        $earlyCode = [int]$proc.ExitCode
    }
    $cleanExit = $proc.WaitForExit(10000)
    if (-not $cleanExit) {
        try { & taskkill.exe /PID $proc.Id /T /F 2>$null | Out-Null } catch { }
        $null = $proc.WaitForExit(3000)
    }
    $finalExitCode = if ($proc.HasExited) { [int]$proc.ExitCode } else { -1 }

    $stdErrText = ""
    if ($null -ne $errTask -and $errTask.Wait(3000)) { $stdErrText = $errTask.Result }
    if ($null -ne $outTask) { [void]$outTask.Wait(2000) }
    [System.IO.File]::WriteAllText($errPath, $stdErrText, [System.Text.Encoding]::UTF8)

    Start-Sleep -Seconds 2
    $leftover = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue).Count
    $bottlesAfter = Get-BottlesFileCount
    $bottlesLeaked = [math]::Max(0, $bottlesAfter - $bottlesBefore)

    $log.Add("EXITED_EARLY=$exitedEarly EXIT_CODE=$finalExitCode EARLY_EXIT_CODE=$earlyCode CLEAN_EXIT=$cleanExit LEFTOVER_PROCESSES=$leftover CONHOST=$cmdCount BOTTLES_LEAKED=$bottlesLeaked")

    $report = [ordered]@{
        timestamp_utc        = $timestampUtc
        binary               = $BinaryPath
        duration_minutes     = $DurationMinutes
        sample_interval_min  = $SampleIntervalMinutes
        urls                 = $urls
        include_local_video  = [bool]$IncludeLocalVideo
        allow_fg_shortcuts   = $allowFg
        conhost_children     = $cmdCount
        logical_cpus         = $logicalCpus
        exited_early         = $exitedEarly
        early_exit_code      = $earlyCode
        final_exit_code      = $finalExitCode
        clean_exit           = $cleanExit
        leftover_processes   = $leftover
        bottles_before       = $bottlesBefore
        bottles_after        = $bottlesAfter
        bottles_leaked       = $bottlesLeaked
        samples              = $samples
    }
    $report | ConvertTo-Json -Depth 6 | Set-Content -Path $jsonPath -Encoding UTF8
    $log | Set-Content -Path $txtPath -Encoding UTF8
    Write-Host "EXITED_EARLY=$exitedEarly EXIT_CODE=$finalExitCode CLEAN_EXIT=$cleanExit LEFTOVER_PROCESSES=$leftover CONHOST=$cmdCount BOTTLES_LEAKED=$bottlesLeaked"
} finally {
    if ($null -ne $proc -and -not $proc.HasExited) {
        try { & taskkill.exe /PID $proc.Id /T /F 2>$null | Out-Null } catch { }
    }
    if ($null -ne $httpProc -and -not $httpProc.HasExited) {
        try { & taskkill.exe /PID $httpProc.Id /T /F 2>$null | Out-Null } catch { }
    }
    if ($null -ne $proc) { $proc.Dispose() }
    if ($null -ne $httpProc) { $httpProc.Dispose() }
    Start-Sleep -Milliseconds 300
    Remove-Item -Recurse -Force $workDir -ErrorAction SilentlyContinue
}
