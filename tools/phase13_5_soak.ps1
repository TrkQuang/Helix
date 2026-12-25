# Phase 13.5 Milestone 13.5.6: 5-minute continuous stability soak test
# Samples Private Bytes, Working Set, Handles, Threads, and Orphan PIDs every 30s.
param(
    [string]$ExePath = "crates\helix-servo-shell\target\release\helix-servo.exe",
    [int]$DurationSeconds = 300,
    [int]$IntervalSeconds = 30,
    [string]$OutCsv = "docs\phase-13.5\data\soak-5min.csv",
    [string]$Url = "https://www.iana.org/domains/reserved"
)

$ErrorActionPreference = "Continue"
New-Item -ItemType Directory -Force -Path (Split-Path $OutCsv) | Out-Null
$pngTmp = Join-Path $env:TEMP "helix-soak-shot.png"

"elapsed_s,cycle,exit_code,browser_pid,private_mb,ws_mb,handles,threads,orphan_count,shot_bytes" | Set-Content -Encoding UTF8 -Path $OutCsv

$sw = [System.Diagnostics.Stopwatch]::StartNew()
$cycle = 0
$nextSample = 0

while ($sw.Elapsed.TotalSeconds -lt $DurationSeconds) {
    $cycle++
    if (Test-Path $pngTmp) { Remove-Item -Force $pngTmp }
    $proc = Start-Process -FilePath $ExePath -ArgumentList @(
        "-M", "--headless", "--width", "1280", "--height", "800",
        "--timeout-ms", "15000", "--auto-close-ms", "2000",
        "--screenshot", $pngTmp,
        "--tab", $Url, "--tab", "https://example.com/"
    ) -PassThru -NoNewWindow -RedirectStandardOutput (Join-Path $env:TEMP "helix-soak-out.txt") -RedirectStandardError (Join-Path $env:TEMP "helix-soak-err.txt")

    Start-Sleep -Milliseconds 2500
    $privMb = 0.0; $wsMb = 0.0; $handles = 0; $threads = 0
    $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
    if ($p) {
        $privMb = [math]::Round($p.PrivateMemorySize64 / 1MB, 2)
        $wsMb = [math]::Round($p.WorkingSet64 / 1MB, 2)
        $handles = $p.HandleCount
        $threads = $p.Threads.Count
        $kids = Get-CimInstance Win32_Process -Filter "ParentProcessId=$($proc.Id)" -ErrorAction SilentlyContinue
        foreach ($k in $kids) {
            $kp = Get-Process -Id $k.ProcessId -ErrorAction SilentlyContinue
            if ($kp) {
                $privMb = [math]::Round($privMb + ($kp.PrivateMemorySize64 / 1MB), 2)
                $wsMb = [math]::Round($wsMb + ($kp.WorkingSet64 / 1MB), 2)
                $handles += $kp.HandleCount
                $threads += $kp.Threads.Count
            }
        }
    }

    if (-not $proc.WaitForExit(25000)) {
        try { $proc.Kill() } catch {}
        $exitCode = -1
    } else {
        $exitCode = $proc.ExitCode
    }
    Start-Sleep -Milliseconds 500
    $orphans = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue).Count
    $shotBytes = if (Test-Path $pngTmp) { (Get-Item $pngTmp).Length } else { 0 }

    $elapsedS = [int]$sw.Elapsed.TotalSeconds
    if ($elapsedS -ge $nextSample -or $cycle -eq 1) {
        $row = "$elapsedS,$cycle,$exitCode,$($proc.Id),$privMb,$wsMb,$handles,$threads,$orphans,$shotBytes"
        Add-Content -Encoding UTF8 -Path $OutCsv -Value $row
        Write-Output "SOAK $row"
        $nextSample = $elapsedS + $IntervalSeconds
    }
}

Remove-Item -Force -ErrorAction SilentlyContinue $pngTmp, (Join-Path $env:TEMP "helix-soak-out.txt"), (Join-Path $env:TEMP "helix-soak-err.txt")
Write-Output "SOAK_DONE cycles=$cycle elapsed_s=$([int]$sw.Elapsed.TotalSeconds) csv=$OutCsv"
