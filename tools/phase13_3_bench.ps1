param(
    [string]$BaselineExe = "C:\Users\shuut\.gemini\antigravity\brain\4bb51d1a-fae9-4740-91e0-2e3881b4c9d1\scratch\phase13_3\helix-servo-baseline.exe",
    [string]$ReleaseExe = "c:\Users\shuut\Documents\HelixEngine\crates\helix-servo-shell\target\x86_64-pc-windows-msvc\release\helix-servo.exe",
    [string]$BraveExe = "C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe",
    [string]$OutPrefix = "c:\Users\shuut\Documents\HelixEngine\docs\phase-13.3\data\final-comparison",
    [int]$Repeats = 3
)

$ErrorActionPreference = 'Stop'

$code = @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Runtime.InteropServices;

public class HelixEx2Bench {
    [StructLayout(LayoutKind.Sequential)]
    public struct PROCESS_MEMORY_COUNTERS_EX2 {
        public uint cb;
        public uint PageFaultCount;
        public UIntPtr PeakWorkingSetSize;
        public UIntPtr WorkingSetSize;
        public UIntPtr QuotaPeakPagedPoolUsage;
        public UIntPtr QuotaPagedPoolUsage;
        public UIntPtr QuotaPeakNonPagedPoolUsage;
        public UIntPtr QuotaNonPagedPoolUsage;
        public UIntPtr PagefileUsage;
        public UIntPtr PeakPagefileUsage;
        public UIntPtr PrivateUsage;
        public UIntPtr PrivateWorkingSetSize;
        public ulong SharedCommitUsage;
    }
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern IntPtr OpenProcess(uint access, bool inherit, uint pid);
    [DllImport("psapi.dll", SetLastError = true)]
    public static extern bool GetProcessMemoryInfo(IntPtr h, out PROCESS_MEMORY_COUNTERS_EX2 c, uint cb);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetProcessHandleCount(IntPtr h, out uint count);
    [DllImport("kernel32.dll", SetLastError = true)]
    public static extern bool GetProcessTimes(IntPtr h, out long ct, out long et, out long kt, out long ut);
    [DllImport("kernel32.dll")]
    public static extern bool CloseHandle(IntPtr h);

    public class Sample {
        public int ProcCount;
        public ulong PrivateBytes;
        public ulong WsPrivateBytes;
        public ulong WsSumBytes;
        public ulong MaxWsSharedBytes;
        public ulong Handles;
        public double CpuMs;
    }

    public static Sample SamplePids(uint[] pids) {
        var s = new Sample();
        foreach (uint pid in pids) {
            IntPtr h = OpenProcess(0x1000, false, pid);
            if (h == IntPtr.Zero) continue;
            try {
                var c = new PROCESS_MEMORY_COUNTERS_EX2();
                c.cb = (uint)Marshal.SizeOf(c);
                if (GetProcessMemoryInfo(h, out c, c.cb)) {
                    ulong ws = (ulong)c.WorkingSetSize;
                    ulong pws = (ulong)c.PrivateWorkingSetSize;
                    ulong sh = ws >= pws ? (ws - pws) : 0;
                    s.ProcCount++;
                    s.PrivateBytes += (ulong)c.PrivateUsage;
                    s.WsPrivateBytes += pws;
                    s.WsSumBytes += ws;
                    if (sh > s.MaxWsSharedBytes) s.MaxWsSharedBytes = sh;
                }
                uint hc = 0;
                if (GetProcessHandleCount(h, out hc)) s.Handles += hc;
                long ct, et, kt, ut;
                if (GetProcessTimes(h, out ct, out et, out kt, out ut)) s.CpuMs += (kt + ut) / 10000.0;
            } finally {
                CloseHandle(h);
            }
        }
        return s;
    }
}
'@
Add-Type -TypeDefinition $code

function Get-Stats($vals) {
    $sorted = @($vals | Sort-Object)
    $n = $sorted.Count
    if ($n -eq 0) { return [PSCustomObject]@{ median = 0; p95 = 0; min = 0; max = 0 } }
    $med = if ($n % 2 -eq 1) { [double]$sorted[[int][Math]::Floor($n / 2.0)] } else { ([double]$sorted[$n/2 - 1] + [double]$sorted[$n/2]) / 2.0 }
    $idx = [Math]::Min($n - 1, [Math]::Max(0, [int][Math]::Ceiling($n * 0.95) - 1))
    return [PSCustomObject]@{
        median = [Math]::Round($med, 2)
        p95 = [Math]::Round([double]$sorted[$idx], 2)
        min = [Math]::Round([double]$sorted[0], 2)
        max = [Math]::Round([double]$sorted[$n - 1], 2)
    }
}

function Measure-Helix {
    param([string]$BrowserLabel, [string]$Exe, [string]$Scenario, [string[]]$Urls, [int]$SettleSec, [int]$Reps)
    $privs = @(); $pwss = @(); $wssums = @(); $shareds = @(); $procs = @(); $cpupcts = @(); $inits = @()
    $procName = [System.IO.Path]::GetFileNameWithoutExtension($Exe)
    for ($r = 0; $r -lt $Reps; $r++) {
        Get-Process -Name $procName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 300
        $mf = [System.IO.Path]::GetTempFileName()
        $argsList = @("-M", "--headless", "--timeout-ms", "25000", "--auto-close-ms", "$(( $SettleSec + 10 ) * 1000)", "--metrics-json", $mf)
        foreach ($u in $Urls) { $argsList += @("--tab", $u) }
        $p = Start-Process -FilePath $Exe -ArgumentList $argsList -PassThru -WindowStyle Hidden
        Start-Sleep -Seconds $SettleSec
        $all = @(Get-Process -Name $procName -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
        $s0 = [HelixEx2Bench]::SamplePids([uint32[]]$all)
        Start-Sleep -Seconds 3
        $all2 = @(Get-Process -Name $procName -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
        $s1 = [HelixEx2Bench]::SamplePids([uint32[]]$all2)
        $idlePct = [Math]::Max(0.0, (($s1.CpuMs - $s0.CpuMs) / 3000.0) * 100.0)
        $p.WaitForExit(15000) | Out-Null
        Get-Process -Name $procName -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
        $initMs = 0.0
        if (Test-Path $mf) {
            $raw = Get-Content -Raw $mf -ErrorAction SilentlyContinue
            if ($raw) { $obj = $raw | ConvertFrom-Json; if ($obj.init_ms) { $initMs = [double]$obj.init_ms } }
            Remove-Item -Force $mf -ErrorAction SilentlyContinue
        }
        $privs += ($s1.PrivateBytes / 1MB)
        $pwss += ($s1.WsPrivateBytes / 1MB)
        $wssums += ($s1.WsSumBytes / 1MB)
        $shareds += ($s1.MaxWsSharedBytes / 1MB)
        $procs += $s1.ProcCount
        $cpupcts += $idlePct
        $inits += $initMs
    }
    $sp = Get-Stats $privs; $sw = Get-Stats $pwss; $ss = Get-Stats $wssums; $sh = Get-Stats $shareds; $sc = Get-Stats $cpupcts; $si = Get-Stats $inits; $spr = Get-Stats $procs
    $row = [PSCustomObject]@{
        browser = $BrowserLabel; scenario = $Scenario; tabs = $Urls.Count; repeats = $Reps
        procs_med = $spr.median; priv_med_mb = $sp.median; priv_p95_mb = $sp.p95
        ws_priv_med_mb = $sw.median; ws_priv_p95_mb = $sw.p95; ws_sum_med_mb = $ss.median
        ws_shared_max_mb = $sh.median; idle_cpu_pct_med = $sc.median; init_ms_med = $si.median
        exe_mb = [Math]::Round((Get-Item $Exe).Length / 1MB, 2)
    }
    Write-Output ("[{0}|{1}] procs={2} priv={3}MB (p95={4}) wsPriv={5}MB wsSum={6}MB sharedMax={7}MB idleCpu={8}% init={9}ms exe={10}MB" -f `
        $row.browser, $row.scenario, $row.procs_med, $row.priv_med_mb, $row.priv_p95_mb, $row.ws_priv_med_mb, $row.ws_sum_med_mb, $row.ws_shared_max_mb, $row.idle_cpu_pct_med, $row.init_ms_med, $row.exe_mb)
    return $row
}

function Measure-Brave {
    param([string]$Scenario, [string[]]$Urls, [int]$SettleSec, [int]$Reps)
    if (-not (Test-Path $BraveExe)) {
        Write-Warning "Brave not found at $BraveExe"
        return $null
    }
    $privs = @(); $pwss = @(); $wssums = @(); $shareds = @(); $procs = @(); $cpupcts = @()
    $preExisting = @(Get-Process -Name "brave" -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Id)
    for ($r = 0; $r -lt $Reps; $r++) {
        $tmpProfile = Join-Path $env:TEMP ("helix-brave-bench-" + [Guid]::NewGuid().ToString("N"))
        New-Item -ItemType Directory -Force -Path $tmpProfile | Out-Null
        $argsList = @("--user-data-dir=$tmpProfile", "--no-first-run", "--no-default-browser-check", "--disable-sync", "--disable-background-networking")
        $argsList += $Urls
        $p = Start-Process -FilePath $BraveExe -ArgumentList $argsList -PassThru
        Start-Sleep -Seconds $SettleSec
        $mine = @(Get-Process -Name "brave" -ErrorAction SilentlyContinue | Where-Object { $preExisting -notcontains $_.Id } | Select-Object -ExpandProperty Id)
        $s0 = [HelixEx2Bench]::SamplePids([uint32[]]$mine)
        Start-Sleep -Seconds 3
        $mine2 = @(Get-Process -Name "brave" -ErrorAction SilentlyContinue | Where-Object { $preExisting -notcontains $_.Id } | Select-Object -ExpandProperty Id)
        $s1 = [HelixEx2Bench]::SamplePids([uint32[]]$mine2)
        $idlePct = [Math]::Max(0.0, (($s1.CpuMs - $s0.CpuMs) / 3000.0) * 100.0)
        # Cleanly terminate ONLY our temporary benchmark Brave processes (never user's Brave!).
        foreach ($id in $mine2) { Stop-Process -Id $id -Force -ErrorAction SilentlyContinue }
        Start-Sleep -Milliseconds 600
        Remove-Item -Recurse -Force $tmpProfile -ErrorAction SilentlyContinue
        $privs += ($s1.PrivateBytes / 1MB)
        $pwss += ($s1.WsPrivateBytes / 1MB)
        $wssums += ($s1.WsSumBytes / 1MB)
        $shareds += ($s1.MaxWsSharedBytes / 1MB)
        $procs += $s1.ProcCount
        $cpupcts += $idlePct
    }
    $sp = Get-Stats $privs; $sw = Get-Stats $pwss; $ss = Get-Stats $wssums; $sh = Get-Stats $shareds; $sc = Get-Stats $cpupcts; $spr = Get-Stats $procs
    $row = [PSCustomObject]@{
        browser = "BraveStable"; scenario = $Scenario; tabs = $Urls.Count; repeats = $Reps
        procs_med = $spr.median; priv_med_mb = $sp.median; priv_p95_mb = $sp.p95
        ws_priv_med_mb = $sw.median; ws_priv_p95_mb = $sw.p95; ws_sum_med_mb = $ss.median
        ws_shared_max_mb = $sh.median; idle_cpu_pct_med = $sc.median; init_ms_med = 0
        exe_mb = [Math]::Round((Get-Item $BraveExe).Length / 1MB, 2)
    }
    Write-Output ("[{0}|{1}] procs={2} priv={3}MB (p95={4}) wsPriv={5}MB wsSum={6}MB sharedMax={7}MB idleCpu={8}% exe={9}MB" -f `
        $row.browser, $row.scenario, $row.procs_med, $row.priv_med_mb, $row.priv_p95_mb, $row.ws_priv_med_mb, $row.ws_sum_med_mb, $row.ws_shared_max_mb, $row.idle_cpu_pct_med, $row.exe_mb)
    return $row
}

$urls1 = @("https://example.com/")
$urls5 = @("https://example.com/?t=1","https://example.com/?t=2","https://example.com/?t=3","https://example.com/?t=4","https://example.com/?t=5")
$urls10same = @(1..10 | ForEach-Object { "https://example.com/?t=$_" })
$urls10_3org = @(
    "https://example.com/","https://example.org/","https://example.net/",
    "https://example.com/?1","https://example.org/?1","https://example.net/?1",
    "https://example.com/?2","https://example.org/?2","https://example.net/?2",
    "https://example.com/?3"
)

$rows = @()
$rows += Measure-Helix -BrowserLabel "Phase13.2_Dev" -Exe $BaselineExe -Scenario "1tab_light" -Urls $urls1 -SettleSec 6 -Reps $Repeats
$rows += Measure-Helix -BrowserLabel "Phase13.2_Dev" -Exe $BaselineExe -Scenario "5tab_same" -Urls $urls5 -SettleSec 7 -Reps $Repeats
$rows += Measure-Helix -BrowserLabel "Phase13.2_Dev" -Exe $BaselineExe -Scenario "10tab_same" -Urls $urls10same -SettleSec 8 -Reps $Repeats
$rows += Measure-Helix -BrowserLabel "Phase13.2_Dev" -Exe $BaselineExe -Scenario "10tab_3org" -Urls $urls10_3org -SettleSec 8 -Reps $Repeats

$rows += Measure-Helix -BrowserLabel "Phase13.3_Release" -Exe $ReleaseExe -Scenario "1tab_light" -Urls $urls1 -SettleSec 6 -Reps $Repeats
$rows += Measure-Helix -BrowserLabel "Phase13.3_Release" -Exe $ReleaseExe -Scenario "5tab_same" -Urls $urls5 -SettleSec 7 -Reps $Repeats
$rows += Measure-Helix -BrowserLabel "Phase13.3_Release" -Exe $ReleaseExe -Scenario "10tab_same" -Urls $urls10same -SettleSec 8 -Reps $Repeats
$rows += Measure-Helix -BrowserLabel "Phase13.3_Release" -Exe $ReleaseExe -Scenario "10tab_3org" -Urls $urls10_3org -SettleSec 8 -Reps $Repeats

$b1 = Measure-Brave -Scenario "1tab_light" -Urls $urls1 -SettleSec 7 -Reps $Repeats
if ($b1) { $rows += $b1 }
$b5 = Measure-Brave -Scenario "5tab_same" -Urls $urls5 -SettleSec 8 -Reps $Repeats
if ($b5) { $rows += $b5 }
$b10s = Measure-Brave -Scenario "10tab_same" -Urls $urls10same -SettleSec 9 -Reps $Repeats
if ($b10s) { $rows += $b10s }
$b10o = Measure-Brave -Scenario "10tab_3org" -Urls $urls10_3org -SettleSec 9 -Reps $Repeats
if ($b10o) { $rows += $b10o }

$parent = Split-Path -Parent $OutPrefix
if ($parent -and -not (Test-Path $parent)) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
$rows | ConvertTo-Json -Depth 4 | Set-Content -Path "$OutPrefix.json" -Encoding UTF8
$rows | Export-Csv -Path "$OutPrefix.csv" -NoTypeInformation -Encoding UTF8
Write-Output "Saved: $OutPrefix.json and $OutPrefix.csv"
