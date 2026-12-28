# Phase 16.5 - Full Fair Brave Stable vs Helix Benchmark (Scenarios A through M)
# Windows PowerShell 5.1 compatible (ASCII only, no && / ||, ProcessStartInfo).
#
# STRICT SAFETY & HONESTY RULES:
#   - Separate fresh temp --user-data-dir for Helix (--private) and Brave Stable.
#   - NEVER touch, kill, or close the user's personal Brave browser.
#   - Tracks and kills ONLY PIDs spawned by this script; verifies LEFTOVER_HELIX=0.
#   - Checks repo bottles/ count before/after (BOTTLES_LEAKED=0).
#   - Scenario L (devtools_open): Helix F12 via PostMessageW vs Brave --auto-open-devtools-for-tabs.
#   - Scenario M (vietnamese_ime): Synthetic Vietnamese Unicode WM_CHAR input to own HWND
#     (honestly labeled SYNTHETIC_WM_CHAR_UNICODE, NOT real interactive TSF/Telex/VNI preedit).

param(
    [string]$ExePath = "crates\helix-servo-shell\target\release\helix-servo.exe",
    [string]$BravePath = "",
    [string]$OutDir = "docs\phase-16.5\data",
    [string]$Video720Path = "docs\phase-16\data\sample_720p.mp4",
    [string]$Video1080Path = "docs\phase-16\data\sample_1080p.mp4",
    [switch]$SkipBrave,
    [string[]]$OnlyScenarios = @()
)

$ErrorActionPreference = "Continue"
$repoRoot = Split-Path -Parent $PSScriptRoot

function Resolve-RepoPath {
    param([string]$PathValue)
    if ([string]::IsNullOrWhiteSpace($PathValue)) { return $PathValue }
    if ([System.IO.Path]::IsPathRooted($PathValue)) { return $PathValue }
    return (Join-Path $repoRoot $PathValue)
}

$ExePath = Resolve-RepoPath $ExePath
$OutDir = Resolve-RepoPath $OutDir
$Video720Path = Resolve-RepoPath $Video720Path
$Video1080Path = Resolve-RepoPath $Video1080Path
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

# Auto-detect Brave Stable if not explicitly passed.
if ([string]::IsNullOrWhiteSpace($BravePath) -or -not (Test-Path $BravePath)) {
    $candidates = @(
        "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
        "C:\Program Files (x86)\BraveSoftware\Brave-Browser\Application\brave.exe",
        (Join-Path $env:LOCALAPPDATA "BraveSoftware\Brave-Browser\Application\brave.exe")
    )
    foreach ($c in $candidates) {
        if (Test-Path $c) {
            $BravePath = $c
            break
        }
    }
}

if (-not ("HelixBenchWin32" -as [type])) {
    Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class HelixBenchWin32 {
    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    public static extern bool PostMessageW(IntPtr hWnd, uint Msg, IntPtr wParam, IntPtr lParam);
    [DllImport("user32.dll", SetLastError = true)]
    public static extern uint GetGuiResources(IntPtr hProcess, uint uiFlags);
    [DllImport("user32.dll")]
    public static extern IntPtr GetWindow(IntPtr hWnd, uint uCmd);
    public const uint WM_KEYDOWN = 0x0100;
    public const uint WM_KEYUP = 0x0101;
    public const uint WM_CHAR = 0x0102;
    public const uint WM_MOUSEWHEEL = 0x020A;
    public const uint VK_F12 = 0x7B;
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

$bottlesBefore = Get-BottlesFileCount
$logicalCpus = [Environment]::ProcessorCount
$script:SpawnedPids = New-Object System.Collections.Generic.List[int]
$script:TempDirsToClean = New-Object System.Collections.Generic.List[string]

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

function Register-SpawnedPid {
    param([int]$ProcId)
    if ($ProcId -gt 0 -and -not $script:SpawnedPids.Contains($ProcId)) {
        [void]$script:SpawnedPids.Add($ProcId)
    }
}

function Stop-SpawnedPidTree {
    param([int]$ProcId)
    if ($ProcId -le 0) { return }
    & taskkill.exe /PID $ProcId /T /F 2>$null | Out-Null
}

function New-TempDir {
    param([string]$Prefix)
    $id = [System.Guid]::NewGuid().ToString("N").Substring(0, 8)
    $dir = Join-Path $env:TEMP "${Prefix}_${id}"
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
    [void]$script:TempDirsToClean.Add($dir)
    return $dir
}

function Remove-TempDirsSafe {
    foreach ($d in $script:TempDirsToClean) {
        if ($d -and (Test-Path $d)) {
            Remove-Item -Path $d -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

function Get-DescendantProcessIds {
    param([int]$RootPid)
    $result = New-Object System.Collections.Generic.List[int]
    if ($RootPid -le 0) { return $result }
    try {
        $all = @(Get-CimInstance -ClassName Win32_Process -Property ProcessId, ParentProcessId -ErrorAction SilentlyContinue)
        $queue = New-Object System.Collections.Generic.Queue[int]
        $seen = New-Object System.Collections.Generic.HashSet[int]
        $queue.Enqueue($RootPid)
        [void]$seen.Add($RootPid)
        while ($queue.Count -gt 0) {
            $cur = $queue.Dequeue()
            [void]$result.Add($cur)
            foreach ($p in $all) {
                $ppid = [int]$p.ParentProcessId
                $cid = [int]$p.ProcessId
                if ($ppid -eq $cur -and -not $seen.Contains($cid)) {
                    [void]$seen.Add($cid)
                    $queue.Enqueue($cid)
                }
            }
        }
    } catch {
        [void]$result.Add($RootPid)
    }
    return $result
}

function Sample-ProcessTreeMetrics {
    param([int]$RootPid)
    $pids = Get-DescendantProcessIds -RootPid $RootPid
    $procCount = 0
    $privateBytes = [int64]0
    $workingSetBytes = [int64]0
    $cpuSeconds = [double]0.0
    $handles = [int64]0
    $gdiObjects = [int64]0
    $userObjects = [int64]0
    $livePids = New-Object System.Collections.Generic.List[int]

    foreach ($id in $pids) {
        try {
            $pr = Get-Process -Id $id -ErrorAction Stop
            $procCount++
            $privateBytes += [int64]$pr.PrivateMemorySize64
            $workingSetBytes += [int64]$pr.WorkingSet64
            $handles += [int64]$pr.HandleCount
            try { $cpuSeconds += [double]$pr.TotalProcessorTime.TotalSeconds } catch { }
            try {
                if ($pr.Handle -ne [IntPtr]::Zero) {
                    $gdiObjects += [int64][HelixBenchWin32]::GetGuiResources($pr.Handle, [HelixBenchWin32]::GR_GDIOBJECTS)
                    $userObjects += [int64][HelixBenchWin32]::GetGuiResources($pr.Handle, [HelixBenchWin32]::GR_USEROBJECTS)
                }
            } catch { }
            [void]$livePids.Add($id)
        } catch {
            # Process exited between snapshot and query.
        }
    }

    $gpuPct = $null
    if ($livePids.Count -gt 0) {
        try {
            $patternList = @($livePids | ForEach-Object { "pid_${_}_" })
            $counters = Get-Counter -Counter "\GPU Engine(*)\Utilization Percentage" -ErrorAction Stop
            $sum = [double]0.0
            $matched = $false
            foreach ($sample in $counters.CounterSamples) {
                foreach ($pat in $patternList) {
                    if ($sample.InstanceName -like "*$pat*") {
                        $sum += [double]$sample.CookedValue
                        $matched = $true
                        break
                    }
                }
            }
            if ($matched) { $gpuPct = [math]::Round($sum, 2) }
        } catch {
            $gpuPct = $null
        }
    }

    return [ordered]@{
        process_count     = $procCount
        private_bytes     = $privateBytes
        working_set_bytes = $workingSetBytes
        cpu_seconds       = [math]::Round($cpuSeconds, 4)
        handles           = $handles
        gdi_objects       = $gdiObjects
        user_objects      = $userObjects
        gpu_pct           = $gpuPct
    }
}

function Send-ScrollPulse {
    param([IntPtr]$Hwnd, [int]$Pulses = 4)
    if ($Hwnd -eq [IntPtr]::Zero) { return 0 }
    $lParam = [IntPtr]((400 -shl 16) -bor 640)
    $sent = 0
    for ($i = 0; $i -lt $Pulses; $i++) {
        $delta = if (($i % 2) -eq 0) { -120 } else { 120 }
        $wParam = [IntPtr]($delta -shl 16)
        if ([HelixBenchWin32]::PostMessageW($Hwnd, [HelixBenchWin32]::WM_MOUSEWHEEL, $wParam, $lParam)) {
            $sent++
        }
        Start-Sleep -Milliseconds 120
    }
    return $sent
}

function Send-SyntheticUnicodeText {
    param([IntPtr]$Hwnd, [string]$Text)
    if ($Hwnd -eq [IntPtr]::Zero -or [string]::IsNullOrEmpty($Text)) { return 0 }
    $sent = 0
    foreach ($ch in $Text.ToCharArray()) {
        $code = [int][char]$ch
        if ([HelixBenchWin32]::PostMessageW($Hwnd, [HelixBenchWin32]::WM_CHAR, [IntPtr]$code, [IntPtr]1)) {
            $sent++
        }
        Start-Sleep -Milliseconds 25
    }
    return $sent
}

function Send-KeyTap {
    param([IntPtr]$Hwnd, [uint32]$VkCode)
    if ($Hwnd -eq [IntPtr]::Zero) { return $false }
    $okDown = [HelixBenchWin32]::PostMessageW($Hwnd, [HelixBenchWin32]::WM_KEYDOWN, [IntPtr]$VkCode, [IntPtr]1)
    Start-Sleep -Milliseconds 40
    $okUp = [HelixBenchWin32]::PostMessageW($Hwnd, [HelixBenchWin32]::WM_KEYUP, [IntPtr]$VkCode, [IntPtr]0xC0000001)
    return ($okDown -and $okUp)
}

function Run-BenchSampleWindow {
    param(
        [string]$BrowserName,
        [string]$BinaryPath,
        [string[]]$ArgList,
        [string]$WorkingDir,
        [int]$WarmupMs,
        [int]$MeasureMs,
        [string]$ActionKind = "none",
        [string]$VietnameseText = ""
    )

    if (-not (Test-Path $BinaryPath)) {
        return [ordered]@{
            browser           = $BrowserName
            status            = "NOT_TESTED"
            reason            = "missing_binary"
            process_count     = $null
            private_bytes_t0  = $null
            private_bytes_end = $null
            memory_growth_b   = $null
            working_set_end_b = $null
            cpu_pct_total     = $null
            cpu_pct_norm      = $null
            gpu_pct           = $null
            handles           = $null
            gdi_objects       = $null
            user_objects      = $null
            action_note       = "N/A"
            exit_code         = $null
        }
    }

    $proc = $null
    $m0 = $null
    $m1 = $null
    $wallSec = [double]0.0
    $exitCode = -1
    $actionNote = "none"
    $outTask = $null
    $errTask = $null
    try {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $BinaryPath
        $psi.Arguments = Join-ProcessArgs -ArgList $ArgList
        $psi.WorkingDirectory = $WorkingDir
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $false
        if ($BrowserName -eq "Helix") {
            $psi.RedirectStandardOutput = $true
            $psi.RedirectStandardError = $true
        }

        $proc = New-Object System.Diagnostics.Process
        $proc.StartInfo = $psi
        [void]$proc.Start()
        Register-SpawnedPid -ProcId ([int]$proc.Id)
        if ($BrowserName -eq "Helix") {
            $outTask = $proc.StandardOutput.ReadToEndAsync()
            $errTask = $proc.StandardError.ReadToEndAsync()
        }

        Start-Sleep -Milliseconds ([math]::Min(2000, $WarmupMs))
        if ($proc.HasExited) {
            $exitCode = [int]$proc.ExitCode
            return [ordered]@{
                browser           = $BrowserName
                status            = "FAIL"
                reason            = "exited_during_warmup_$exitCode"
                process_count     = 0
                private_bytes_t0  = $null
                private_bytes_end = $null
                memory_growth_b   = $null
                working_set_end_b = $null
                cpu_pct_total     = $null
                cpu_pct_norm      = $null
                gpu_pct           = $null
                handles           = 0
                gdi_objects       = 0
                user_objects      = 0
                action_note       = "exited_early"
                exit_code         = $exitCode
            }
        }

        $proc.Refresh()
        $hwnd = $proc.MainWindowHandle

        # Perform scenario-specific pre-measure action (e.g., open DevTools on Helix via F12).
        if ($ActionKind -eq "devtools_helix") {
            if ($hwnd -ne [IntPtr]::Zero) {
                $ok = Send-KeyTap -Hwnd $hwnd -VkCode ([HelixBenchWin32]::VK_F12)
                $actionNote = "f12_postmessage_ok=$ok"
            } else {
                $actionNote = "f12_postmessage_ok=false(no_hwnd)"
            }
        } elseif ($ActionKind -eq "devtools_brave") {
            $actionNote = "brave_flag=--auto-open-devtools-for-tabs"
        }

        $remainWarmup = $WarmupMs - [math]::Min(2000, $WarmupMs)
        if ($remainWarmup -gt 0) {
            Start-Sleep -Milliseconds $remainWarmup
        }

        $m0 = Sample-ProcessTreeMetrics -RootPid ([int]$proc.Id)
        $sw = [System.Diagnostics.Stopwatch]::StartNew()

        if ($ActionKind -eq "scroll") {
            $proc.Refresh()
            $pulses = Send-ScrollPulse -Hwnd $proc.MainWindowHandle -Pulses 6
            $actionNote = "wheel_pulses=$pulses"
            $leftMs = [math]::Max(0, $MeasureMs - [int]$sw.ElapsedMilliseconds)
            if ($leftMs -gt 0) { Start-Sleep -Milliseconds $leftMs }
        } elseif ($ActionKind -eq "ime_unicode") {
            $proc.Refresh()
            $charsSent = Send-SyntheticUnicodeText -Hwnd $proc.MainWindowHandle -Text $VietnameseText
            $actionNote = "SYNTHETIC_WM_CHAR_UNICODE(chars_posted=$charsSent;not_real_TSF_preedit)"
            $leftMs = [math]::Max(0, $MeasureMs - [int]$sw.ElapsedMilliseconds)
            if ($leftMs -gt 0) { Start-Sleep -Milliseconds $leftMs }
        } else {
            Start-Sleep -Milliseconds $MeasureMs
        }

        $sw.Stop()
        $wallSec = [double]$sw.Elapsed.TotalSeconds
        $m1 = Sample-ProcessTreeMetrics -RootPid ([int]$proc.Id)

        Stop-SpawnedPidTree -ProcId ([int]$proc.Id)
        $null = $proc.WaitForExit(3000)
        if ($proc.HasExited) { $exitCode = [int]$proc.ExitCode }
        if ($null -ne $outTask) { [void]$outTask.Wait(1000) }
        if ($null -ne $errTask) { [void]$errTask.Wait(1000) }
    } catch {
        return [ordered]@{
            browser           = $BrowserName
            status            = "FAIL"
            reason            = "exception: $_"
            process_count     = $null
            private_bytes_t0  = $null
            private_bytes_end = $null
            memory_growth_b   = $null
            working_set_end_b = $null
            cpu_pct_total     = $null
            cpu_pct_norm      = $null
            gpu_pct           = $null
            handles           = $null
            gdi_objects       = $null
            user_objects      = $null
            action_note       = "error"
            exit_code         = -2
        }
    } finally {
        if ($null -ne $proc) { $proc.Dispose() }
    }

    $cpuPctTotal = $null
    $cpuPctNorm = $null
    if ($wallSec -gt 0.0 -and $null -ne $m0 -and $null -ne $m1) {
        $dCpu = [double]$m1.cpu_seconds - [double]$m0.cpu_seconds
        if ($dCpu -lt 0) { $dCpu = 0.0 }
        $cpuPctTotal = [math]::Round(($dCpu / $wallSec) * 100.0, 2)
        $cpuPctNorm = [math]::Round((($dCpu / $wallSec) * 100.0) / [math]::Max(1, $logicalCpus), 2)
    }

    return [ordered]@{
        browser           = $BrowserName
        status            = "MEASURED"
        reason            = "ok"
        process_count     = [int]$m1.process_count
        private_bytes_t0  = [int64]$m0.private_bytes
        private_bytes_end = [int64]$m1.private_bytes
        memory_growth_b   = [int64]([int64]$m1.private_bytes - [int64]$m0.private_bytes)
        working_set_end_b = [int64]$m1.working_set_bytes
        cpu_pct_total     = $cpuPctTotal
        cpu_pct_norm      = $cpuPctNorm
        gpu_pct           = $m1.gpu_pct
        handles           = [int64]$m1.handles
        gdi_objects       = [int64]$m1.gdi_objects
        user_objects      = [int64]$m1.user_objects
        action_note       = $actionNote
        exit_code         = $exitCode
    }
}

$timestampUtc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
$benchResults = @()

try {
    $realSites5 = @(
        "https://en.wikipedia.org/wiki/Rust_(programming_language)",
        "https://www.bbc.com/news",
        "https://developer.mozilla.org/en-US/",
        "https://github.com/",
        "https://www.microsoft.com/"
    )
    $realSites10 = $realSites5 + @(
        "https://www.google.com/",
        "https://discord.com/",
        "https://www.reddit.com/",
        "https://www.amazon.com/",
        "https://doc.rust-lang.org/book/"
    )

    # Deterministic local HTML fixtures for F (JS-heavy), G (long scroll), L (DevTools), M (Vietnamese IME).
    $fixtureDir = New-TempDir -Prefix "hx165_fixtures"
    $jsHeavyPath = Join-Path $fixtureDir "js_heavy.html"
    $longScrollPath = Join-Path $fixtureDir "long_scroll.html"
    $imePath = Join-Path $fixtureDir "ime_vi.html"

    [System.IO.File]::WriteAllText($jsHeavyPath, "<!doctype html><html><head><meta charset='utf-8'><title>JS Heavy</title></head><body><div id='out'></div><script>var a=[];for(var i=0;i<2000;i++){a.push({i:i,s:'item_'+i});}document.getElementById('out').textContent='nodes='+a.length;</script></body></html>", [System.Text.Encoding]::UTF8)
    [System.IO.File]::WriteAllText($longScrollPath, "<!doctype html><html><head><meta charset='utf-8'><title>Long Scroll</title></head><body style='margin:0;font-family:sans-serif'><script>for(var i=0;i<500;i++){var d=document.createElement('div');d.style.height='40px';d.textContent='Line '+i+' Long scroll benchmark';document.body.appendChild(d);}</script></body></html>", [System.Text.Encoding]::UTF8)
    [System.IO.File]::WriteAllText($imePath, "<!doctype html><html><head><meta charset='utf-8'><title>Vietnamese IME Fixture</title></head><body style='font-family:sans-serif;padding:24px'><h2>Vietnamese Text Input</h2><textarea id='vi' rows='6' cols='50' autofocus placeholder='Go tieng Viet...'></textarea><div id='stats'>chars=0</div><script>var el=document.getElementById('vi');var st=document.getElementById('stats');el.focus();el.addEventListener('input',function(){st.textContent='chars='+el.value.length;});</script></body></html>", [System.Text.Encoding]::UTF8)

    $jsHeavyUrl = "file:///" + ($jsHeavyPath -replace '\\', '/')
    $longScrollUrl = "file:///" + ($longScrollPath -replace '\\', '/')
    $imeUrl = "file:///" + ($imePath -replace '\\', '/')

    # Vietnamese Unicode test string constructed with pure ASCII escapes:
    # "Xin chao Viet Nam - tieng Viet co dau" with full diacritics.
    $viTestText = "Xin ch$([char]0x00E0)o Vi$([char]0x1EC7)t Nam - ti$([char]0x1EBF)ng Vi$([char]0x1EC7)t c$([char]0x00F3) d$([char]0x1EA5)u"

    $scenarios = @(
        @{ id = "A"; label = "1_blank";             urls = @("about:blank"); warmup_ms = 2500; measure_ms = 3000; action = "none"; note = "1 blank tab" },
        @{ id = "B"; label = "5_blank";             urls = @("about:blank","about:blank","about:blank","about:blank","about:blank"); warmup_ms = 3500; measure_ms = 3000; action = "none"; note = "5 blank tabs" },
        @{ id = "C"; label = "10_blank";            urls = @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank"); warmup_ms = 4500; measure_ms = 3000; action = "none"; note = "10 blank tabs" },
        @{ id = "D"; label = "5_real_sites";        urls = $realSites5; warmup_ms = 6000; measure_ms = 4000; action = "none"; note = "5 real public sites" },
        @{ id = "E"; label = "10_real_sites";       urls = $realSites10; warmup_ms = 8000; measure_ms = 4000; action = "none"; note = "10 real public sites" },
        @{ id = "F"; label = "js_heavy";            urls = @($jsHeavyUrl); warmup_ms = 3000; measure_ms = 3000; action = "none"; note = "Deterministic JS-heavy local fixture" },
        @{ id = "G"; label = "long_scroll";         urls = @($longScrollUrl); warmup_ms = 3000; measure_ms = 4000; action = "scroll"; note = "500-row scrollable local fixture + WM_MOUSEWHEEL pulses" },
        @{ id = "H"; label = "youtube_720p_local";  urls = @("https://www.youtube.com/"); local_video = $Video720Path; warmup_ms = 5000; measure_ms = 4000; action = "none"; note = "YouTube shell (MSE absent upstream) + local 720p if present" },
        @{ id = "I"; label = "youtube_1080p_local"; urls = @("https://www.youtube.com/"); local_video = $Video1080Path; warmup_ms = 5000; measure_ms = 4000; action = "none"; note = "YouTube shell (MSE absent upstream) + local 1080p if present" },
        @{ id = "J"; label = "5_tabs_plus_video";   urls = @("about:blank","about:blank","about:blank","about:blank","about:blank","https://www.youtube.com/"); warmup_ms = 6000; measure_ms = 4000; action = "none"; note = "5 blank tabs + video URL" },
        @{ id = "K"; label = "10_tabs_plus_video";  urls = @("about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","about:blank","https://www.youtube.com/"); warmup_ms = 7500; measure_ms = 4000; action = "none"; note = "10 blank tabs + video URL" },
        @{ id = "L"; label = "devtools_open";       urls = @($jsHeavyUrl); warmup_ms = 4000; measure_ms = 4000; action = "devtools"; note = "Helix docked DevTools (PostMessageW VK_F12) vs Brave (--auto-open-devtools-for-tabs)" },
        @{ id = "M"; label = "vietnamese_ime";      urls = @($imeUrl); warmup_ms = 3500; measure_ms = 4000; action = "ime_unicode"; note = "Synthetic Vietnamese Unicode WM_CHAR input to own HWND (NOT real interactive TSF/Telex/VNI preedit)" }
    )

    $sb = New-Object System.Text.StringBuilder
    [void]$sb.AppendLine("=== PHASE 16.5 - FAIR BRAVE STABLE VS HELIX BENCHMARK (A-M) ===")
    [void]$sb.AppendLine("TIMESTAMP_UTC=$timestampUtc")
    [void]$sb.AppendLine("HELIX_EXE=$ExePath")
    [void]$sb.AppendLine("BRAVE_EXE=$BravePath (SkipBrave=$SkipBrave)")
    [void]$sb.AppendLine("LOGICAL_CPUS=$logicalCpus")
    [void]$sb.AppendLine("ISOLATION=Separate temp --user-data-dir for both Helix (--private) and Brave Stable")
    [void]$sb.AppendLine("CPU_NOTE=cpu_pct is raw multi-core sum (matching Phase 16.2); cpu_norm is divided by LOGICAL_CPUS")
    [void]$sb.AppendLine("")

    foreach ($sc in $scenarios) {
        if ($OnlyScenarios.Count -gt 0 -and -not ($OnlyScenarios -contains $sc.id)) {
            continue
        }

        $targetUrls = @($sc.urls)
        $hasLocalVideo = $false
        if ($sc.local_video -and (Test-Path $sc.local_video)) {
            $targetUrls += ("file:///" + ($sc.local_video -replace '\\', '/'))
            $hasLocalVideo = $true
        }

        $hxCwd = New-TempDir -Prefix "hx165_bcwd_$($sc.id)"
        $hxProfile = New-TempDir -Prefix "hx165_bud_$($sc.id)"
        $hxArgs = @("-M", "--private", "--user-data-dir", $hxProfile, "--width", "1280", "--height", "800") + $targetUrls
        $hxAction = if ($sc.action -eq "devtools") { "devtools_helix" } else { $sc.action }

        Write-Host "[BENCH $($sc.id):$($sc.label)] Running Helix..."
        $hxSample = Run-BenchSampleWindow -BrowserName "Helix" -BinaryPath $ExePath -ArgList $hxArgs -WorkingDir $hxCwd -WarmupMs $sc.warmup_ms -MeasureMs $sc.measure_ms -ActionKind $hxAction -VietnameseText $viTestText

        $brSample = $null
        if ($SkipBrave) {
            $brSample = [ordered]@{
                browser = "BraveStable"
                status  = "SKIPPED"
                reason  = "SkipBrave_flag"
            }
        } else {
            $brProfile = New-TempDir -Prefix "hx165_brave_ud_$($sc.id)"
            $brArgs = @(
                "--user-data-dir=$brProfile",
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-background-mode",
                "--window-size=1280,800",
                "--new-window"
            )
            if ($sc.action -eq "devtools") {
                $brArgs += "--auto-open-devtools-for-tabs"
            }
            $brArgs += $targetUrls
            $brAction = if ($sc.action -eq "devtools") { "devtools_brave" } else { $sc.action }
            Write-Host "[BENCH $($sc.id):$($sc.label)] Running Brave Stable (isolated temp profile)..."
            $brSample = Run-BenchSampleWindow -BrowserName "BraveStable" -BinaryPath $BravePath -ArgList $brArgs -WorkingDir $hxCwd -WarmupMs $sc.warmup_ms -MeasureMs $sc.measure_ms -ActionKind $brAction -VietnameseText $viTestText
        }

        $entry = [ordered]@{
            id              = $sc.id
            label           = $sc.label
            note            = $sc.note
            has_local_video = $hasLocalVideo
            status          = "MEASURED"
            helix           = $hxSample
            brave           = $brSample
        }
        $benchResults += $entry

        $hxGpu = if ($null -eq $hxSample.gpu_pct) { "N/A" } else { "$($hxSample.gpu_pct)%" }
        $brGpu = if ($null -eq $brSample.gpu_pct) { "N/A" } else { "$($brSample.gpu_pct)%" }
        $line = "[$($sc.id):$($sc.label)] HELIX(status=$($hxSample.status),procs=$($hxSample.process_count),priv_end=$($hxSample.private_bytes_end),ws_end=$($hxSample.working_set_end_b),growth=$($hxSample.memory_growth_b),cpu=$($hxSample.cpu_pct_total)%,cpu_norm=$($hxSample.cpu_pct_norm)%,gpu=$hxGpu,hnd=$($hxSample.handles),gdi=$($hxSample.gdi_objects),usr=$($hxSample.user_objects),act=$($hxSample.action_note)) | BRAVE(status=$($brSample.status),procs=$($brSample.process_count),priv_end=$($brSample.private_bytes_end),ws_end=$($brSample.working_set_end_b),growth=$($brSample.memory_growth_b),cpu=$($brSample.cpu_pct_total)%,cpu_norm=$($brSample.cpu_pct_norm)%,gpu=$brGpu,hnd=$($brSample.handles),gdi=$($brSample.gdi_objects),usr=$($brSample.user_objects),act=$($brSample.action_note))"
        [void]$sb.AppendLine($line)
        Write-Host $line
    }

    $leftover = 0
    foreach ($pidItem in $script:SpawnedPids) {
        try {
            $still = Get-Process -Id $pidItem -ErrorAction SilentlyContinue
            if ($null -ne $still) {
                Stop-SpawnedPidTree -ProcId $pidItem
                Start-Sleep -Milliseconds 150
                $stillAfter = Get-Process -Id $pidItem -ErrorAction SilentlyContinue
                if ($null -ne $stillAfter) { $leftover++ }
            }
        } catch { }
    }
    $leftoverHelix = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue).Count
    $bottlesAfter = Get-BottlesFileCount
    $bottlesLeaked = [math]::Max(0, $bottlesAfter - $bottlesBefore)

    [void]$sb.AppendLine("")
    [void]$sb.AppendLine("LEFTOVER_SPAWNED=$leftover")
    [void]$sb.AppendLine("LEFTOVER_HELIX=$leftoverHelix")
    [void]$sb.AppendLine("BOTTLES_BEFORE=$bottlesBefore BOTTLES_AFTER=$bottlesAfter BOTTLES_LEAKED=$bottlesLeaked")

    $benchTxt = Join-Path $OutDir "bench_a_to_m.txt"
    $benchJson = Join-Path $OutDir "bench_a_to_m.json"
    $benchPayload = [ordered]@{
        timestamp_utc  = $timestampUtc
        helix_exe      = $ExePath
        brave_exe      = $BravePath
        skip_brave     = [bool]$SkipBrave
        logical_cpus   = $logicalCpus
        leftover_helix = $leftoverHelix
        bottles_before = $bottlesBefore
        bottles_after  = $bottlesAfter
        bottles_leaked = $bottlesLeaked
        scenarios      = $benchResults
    }
    [System.IO.File]::WriteAllText($benchTxt, $sb.ToString(), [System.Text.Encoding]::UTF8)
    [System.IO.File]::WriteAllText($benchJson, ($benchPayload | ConvertTo-Json -Depth 6), [System.Text.Encoding]::UTF8)
    Write-Host "[BENCH] Saved $benchTxt and $benchJson"
    Write-Host "LEFTOVER_HELIX=$leftoverHelix BOTTLES_LEAKED=$bottlesLeaked"
} finally {
    foreach ($pidItem in $script:SpawnedPids) {
        try {
            $still = Get-Process -Id $pidItem -ErrorAction SilentlyContinue
            if ($null -ne $still) {
                Stop-SpawnedPidTree -ProcId $pidItem
            }
        } catch { }
    }
    Start-Sleep -Milliseconds 300
    Remove-TempDirsSafe
}
