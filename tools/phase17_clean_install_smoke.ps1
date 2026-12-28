# Phase 17 - Clean Install, Single-Instance IPC & Clean Uninstall Smoke Test
# Windows PowerShell 5.1 compatible (pure ASCII). Uses isolated %TEMP% dirs and
# isolated HKCU\Software\HelixSmokeTest17 so real user Windows settings are untouched.

param(
    [string]$SetupExe = "dist\HelixSetup-x64.exe",
    [string]$LogPath = "docs\phase-17\data\clean_install_smoke.txt",
    [string]$RegPrefix = "Software\HelixSmokeTest17"
)

$ErrorActionPreference = "Stop"
$repo = Split-Path -Parent $PSScriptRoot

function Resolve-RepoPath([string]$PathValue) {
    if ([System.IO.Path]::IsPathRooted($PathValue)) {
        return $PathValue
    }
    return Join-Path $repo $PathValue
}

function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $dir = Split-Path -Parent $Path
    if ($dir -and -not (Test-Path $dir)) {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    }
    $enc = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $enc)
}

function Format-ProcessArg([string]$Arg) {
    if ($null -eq $Arg -or $Arg.Length -eq 0) {
        return '""'
    }
    if ($Arg -notmatch '[\s"]') {
        return $Arg
    }
    $escaped = $Arg -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Invoke-ProcessWait {
    param(
        [string]$FilePath,
        [string[]]$ArgList,
        [int]$TimeoutMs = 60000
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = (($ArgList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $null = $proc.Start()
    $outTask = $proc.StandardOutput.ReadToEndAsync()
    $errTask = $proc.StandardError.ReadToEndAsync()
    $exited = $proc.WaitForExit($TimeoutMs)
    $timedOut = $false
    if (-not $exited) {
        $timedOut = $true
        try {
            $proc.Kill()
            $null = $proc.WaitForExit(3000)
        } catch {
        }
    } else {
        $proc.WaitForExit()
    }
    $stdout = ""
    $stderr = ""
    try { $stdout = $outTask.GetAwaiter().GetResult() } catch { }
    try { $stderr = $errTask.GetAwaiter().GetResult() } catch { }
    $code = if ($timedOut) { -1 } else { [int]$proc.ExitCode }
    $proc.Dispose()
    return [pscustomobject]@{
        ExitCode = $code
        TimedOut = $timedOut
        StdOut   = $stdout.Trim()
        StdErr   = $stderr.Trim()
    }
}

function Get-ChildConhostCount([int]$RootPid) {
    $all = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$RootPid" -ErrorAction SilentlyContinue)
    return @($all | Where-Object { $_.Name -ieq "conhost.exe" }).Count
}

function Get-ProcessTreeIds([int]$RootPid) {
    $ids = New-Object System.Collections.Generic.HashSet[int]
    $queue = New-Object System.Collections.Generic.Queue[int]
    $null = $ids.Add($RootPid)
    $queue.Enqueue($RootPid)
    while ($queue.Count -gt 0) {
        $cur = $queue.Dequeue()
        $children = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=$cur" -ErrorAction SilentlyContinue)
        foreach ($c in $children) {
            if ($ids.Add([int]$c.ProcessId)) {
                $queue.Enqueue([int]$c.ProcessId)
            }
        }
    }
    return @($ids)
}

$setupExeAbs = Resolve-RepoPath $SetupExe
$logAbs = Resolve-RepoPath $LogPath
if (-not (Test-Path $setupExeAbs)) {
    throw "Missing installer executable: $setupExeAbs"
}

$tag = "$PID-" + [guid]::NewGuid().ToString("N").Substring(0, 8)
$installDir = Join-Path $env:TEMP "helix-p17-smoke-install-$tag"
$shortcutDir = Join-Path $env:TEMP "helix-p17-smoke-shortcuts-$tag"
$profileDir = Join-Path $env:TEMP "helix-p17-smoke-profile-$tag"
$regRootPs = "HKCU:\$RegPrefix"
$uninstallKeyPs = "$regRootPs\Microsoft\Windows\CurrentVersion\Uninstall\HelixBrowser"
$startMenuInternetPs = "$regRootPs\Clients\StartMenuInternet\Helix"
$registeredAppsPs = "$regRootPs\RegisteredApplications"
$urlClassPs = "$regRootPs\Classes\HelixURL"
$htmlClassPs = "$regRootPs\Classes\HelixHTML"

$report = New-Object System.Text.StringBuilder
$failures = New-Object System.Collections.Generic.List[string]
$timestampUtc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")

[void]$report.AppendLine("=== HELIX BROWSER PHASE 17 CLEAN INSTALL SMOKE TEST ===")
[void]$report.AppendLine("TIMESTAMP_UTC=$timestampUtc")
[void]$report.AppendLine("SETUP_EXE=$setupExeAbs")
[void]$report.AppendLine("INSTALL_DIR=$installDir")
[void]$report.AppendLine("SHORTCUT_DIR=$shortcutDir")
[void]$report.AppendLine("PROFILE_DIR=$profileDir")
[void]$report.AppendLine("REG_PREFIX=$RegPrefix")
[void]$report.AppendLine("")

try {
    # Pre-clean isolated test paths if any prior run aborted.
    if (Test-Path $regRootPs) {
        Remove-Item -Path $regRootPs -Recurse -Force
    }
    foreach ($d in @($installDir, $shortcutDir, $profileDir)) {
        if (Test-Path $d) {
            Remove-Item -Path $d -Recurse -Force
        }
    }

    # 1. Verify HELIXSFX integrity explicitly.
    $verRes = Invoke-ProcessWait -FilePath $setupExeAbs -ArgList @("--verify", $setupExeAbs) -TimeoutMs 60000
    [void]$report.AppendLine("VERIFY_EXIT=$($verRes.ExitCode)")
    [void]$report.AppendLine("VERIFY_OUT=$($verRes.StdOut)")
    if ($verRes.ExitCode -ne 0 -or $verRes.StdOut -notmatch 'HELIXSFX_VALID=true') {
        $failures.Add("sfx_verify_failed")
    }

    # 2. Isolated silent install.
    $instRes = Invoke-ProcessWait -FilePath $setupExeAbs -ArgList @(
        "--silent",
        "--install-dir", $installDir,
        "--shortcut-dir", $shortcutDir,
        "--reg-prefix", $RegPrefix,
        "--no-desktop-shortcut"
    ) -TimeoutMs 120000
    [void]$report.AppendLine("INSTALL_EXIT=$($instRes.ExitCode)")
    [void]$report.AppendLine("INSTALL_OUT=$($instRes.StdOut)")
    if ($instRes.StdErr) {
        [void]$report.AppendLine("INSTALL_ERR=$($instRes.StdErr)")
    }
    if ($instRes.ExitCode -ne 0 -or $instRes.TimedOut) {
        $failures.Add("install_failed:exit=$($instRes.ExitCode)")
    }

    # 3. Verify installed files.
    $expectedFiles = @(
        "helix-servo.exe",
        "helix.ico",
        "HelixUninstall.exe",
        "THIRD-PARTY-LICENSES.md",
        "RELEASE_NOTES_VI.md",
        "SBOM-phase17.json"
    )
    $missingFiles = @()
    foreach ($ef in $expectedFiles) {
        $fp = Join-Path $installDir $ef
        if (-not (Test-Path $fp)) {
            $missingFiles += $ef
        }
    }
    [void]$report.AppendLine("MISSING_INSTALLED_FILES=$($missingFiles.Count)")
    if ($missingFiles.Count -gt 0) {
        [void]$report.AppendLine("MISSING_FILES_LIST=$($missingFiles -join ', ')")
        $failures.Add("missing_installed_files:$($missingFiles -join ',')")
    }

    # 4. Verify Start Menu .lnk shortcut.
    $lnkPath = Join-Path $shortcutDir "Helix Browser.lnk"
    $lnkExists = Test-Path $lnkPath
    [void]$report.AppendLine("SHORTCUT_EXISTS=$lnkExists")
    if (-not $lnkExists) {
        $failures.Add("shortcut_missing")
    }

    # 5. Verify HKCU Uninstall + Default Browser registry keys.
    $uninstallExists = Test-Path $uninstallKeyPs
    [void]$report.AppendLine("REG_UNINSTALL_EXISTS=$uninstallExists")
    if ($uninstallExists) {
        $uProps = Get-ItemProperty -Path $uninstallKeyPs
        [void]$report.AppendLine("REG_DISPLAY_NAME=$($uProps.DisplayName)")
        [void]$report.AppendLine("REG_DISPLAY_VERSION=$($uProps.DisplayVersion)")
        [void]$report.AppendLine("REG_INSTALL_LOCATION=$($uProps.InstallLocation)")
        [void]$report.AppendLine("REG_NO_MODIFY=$($uProps.NoModify)")
        [void]$report.AppendLine("REG_NO_REPAIR=$($uProps.NoRepair)")
        [void]$report.AppendLine("REG_ESTIMATED_SIZE_KB=$($uProps.EstimatedSize)")
        if (-not $uProps.DisplayName -or -not $uProps.UninstallString) {
            $failures.Add("reg_uninstall_incomplete")
        }
    } else {
        $failures.Add("reg_uninstall_missing")
    }

    $smiExists = Test-Path $startMenuInternetPs
    $urlClsExists = Test-Path $urlClassPs
    $htmlClsExists = Test-Path $htmlClassPs
    $regAppVal = $null
    if (Test-Path $registeredAppsPs) {
        $regAppVal = (Get-ItemProperty -Path $registeredAppsPs -ErrorAction SilentlyContinue).Helix
    }
    [void]$report.AppendLine("REG_STARTMENUINTERNET_EXISTS=$smiExists")
    [void]$report.AppendLine("REG_CLASS_HELIXURL_EXISTS=$urlClsExists")
    [void]$report.AppendLine("REG_CLASS_HELIXHTML_EXISTS=$htmlClsExists")
    [void]$report.AppendLine("REG_REGISTERED_APP_VALUE=$regAppVal")
    if (-not $smiExists -or -not $urlClsExists -or -not $htmlClsExists -or -not $regAppVal) {
        $failures.Add("reg_default_browser_incomplete")
    }

    # 6. Launch installed helix-servo.exe + verify Single-Instance IPC + 0 conhost children.
    $installedExe = Join-Path $installDir "helix-servo.exe"
    if (Test-Path $installedExe) {
        New-Item -ItemType Directory -Force -Path $profileDir | Out-Null
        $rootProc = Start-Process -FilePath $installedExe -ArgumentList @(
            "--multiprocess",
            "--user-data-dir", "`"$profileDir`"",
            "about:blank"
        ) -PassThru
        Start-Sleep -Seconds 4
        $rootProc.Refresh()
        $alive = (-not $rootProc.HasExited)
        $conhostCount = if ($alive) { Get-ChildConhostCount -RootPid $rootProc.Id } else { -1 }
        [void]$report.AppendLine("LAUNCH_PID=$($rootProc.Id)")
        [void]$report.AppendLine("LAUNCH_ALIVE=$alive")
        [void]$report.AppendLine("LAUNCH_CONHOST_CHILDREN=$conhostCount")
        if (-not $alive) {
            $failures.Add("installed_browser_exited_early")
        }
        if ($conhostCount -ne 0) {
            $failures.Add("conhost_children_nonzero:$conhostCount")
        }

        if ($alive) {
            # Send 2nd instance with URL -> should forward over Single-Instance Named Pipe and exit 0 quickly.
            $sw = [System.Diagnostics.Stopwatch]::StartNew()
            $ipcRes = Invoke-ProcessWait -FilePath $installedExe -ArgList @(
                "--user-data-dir", $profileDir,
                "https://example.com/"
            ) -TimeoutMs 10000
            $sw.Stop()
            $rootStillAlive = (-not $rootProc.HasExited)
            $rootTreeIds = Get-ProcessTreeIds -RootPid $rootProc.Id
            $otherRoots = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue | Where-Object {
                ($rootTreeIds -notcontains $_.Id) -and $_.Path -eq $installedExe
            })
            [void]$report.AppendLine("IPC_SECOND_EXIT=$($ipcRes.ExitCode)")
            [void]$report.AppendLine("IPC_SECOND_TIMED_OUT=$($ipcRes.TimedOut)")
            [void]$report.AppendLine("IPC_SECOND_ELAPSED_MS=$($sw.ElapsedMilliseconds)")
            [void]$report.AppendLine("IPC_ROOT_TREE_COUNT=$($rootTreeIds.Count)")
            [void]$report.AppendLine("IPC_ROOT_STILL_ALIVE=$rootStillAlive")
            [void]$report.AppendLine("IPC_EXTRA_ROOT_COUNT=$($otherRoots.Count)")
            if ($ipcRes.TimedOut -or $ipcRes.ExitCode -ne 0 -or -not $rootStillAlive -or $otherRoots.Count -ne 0) {
                $failures.Add("single_instance_ipc_failed:exit=$($ipcRes.ExitCode):extra=$($otherRoots.Count)")
            }

            # Close cleanly via CloseMainWindow.
            $closedSent = $rootProc.CloseMainWindow()
            $cleanExited = $rootProc.WaitForExit(10000)
            [void]$report.AppendLine("CLOSE_MAIN_WINDOW_SENT=$closedSent")
            [void]$report.AppendLine("CLOSE_CLEAN_EXIT=$cleanExited")
            if (-not $cleanExited) {
                $treeIds = Get-ProcessTreeIds -RootPid $rootProc.Id
                foreach ($tid in $treeIds) {
                    Stop-Process -Id $tid -Force -ErrorAction SilentlyContinue
                }
                $failures.Add("browser_did_not_exit_cleanly")
            }
            Start-Sleep -Milliseconds 750
        }

        $leftoverProcs = @(Get-Process -Name "helix-servo" -ErrorAction SilentlyContinue | Where-Object {
            $_.Path -eq $installedExe
        })
        [void]$report.AppendLine("LEFTOVER_PROCESSES=$($leftoverProcs.Count)")
        if ($leftoverProcs.Count -ne 0) {
            foreach ($lp in $leftoverProcs) {
                Stop-Process -Id $lp.Id -Force -ErrorAction SilentlyContinue
            }
            $failures.Add("leftover_processes:$($leftoverProcs.Count)")
        }
    }

    # 7. Clean uninstall and verify 0 leftovers.
    $uninstRes = Invoke-ProcessWait -FilePath $setupExeAbs -ArgList @(
        "--uninstall",
        "--silent",
        "--install-dir", $installDir,
        "--shortcut-dir", $shortcutDir,
        "--reg-prefix", $RegPrefix
    ) -TimeoutMs 60000
    [void]$report.AppendLine("UNINSTALL_EXIT=$($uninstRes.ExitCode)")
    [void]$report.AppendLine("UNINSTALL_OUT=$($uninstRes.StdOut)")
    if ($uninstRes.ExitCode -ne 0 -or $uninstRes.TimedOut) {
        $failures.Add("uninstall_failed:exit=$($uninstRes.ExitCode)")
    }

    $leftoverFiles = if (Test-Path $installDir) { @(Get-ChildItem -Path $installDir -Recurse -Force).Count } else { 0 }
    $leftoverShortcuts = if (Test-Path $lnkPath) { 1 } else { 0 }
    $leftoverReg = if (Test-Path $regRootPs) { 1 } else { 0 }
    [void]$report.AppendLine("LEFTOVER_INSTALL_DIR_EXISTS=$(Test-Path $installDir)")
    [void]$report.AppendLine("LEFTOVER_FILES=$leftoverFiles")
    [void]$report.AppendLine("LEFTOVER_SHORTCUTS=$leftoverShortcuts")
    [void]$report.AppendLine("LEFTOVER_REG_ROOT=$leftoverReg")
    if ((Test-Path $installDir) -or $leftoverFiles -ne 0 -or $leftoverShortcuts -ne 0 -or $leftoverReg -ne 0) {
        $failures.Add("uninstall_leftovers:files=$leftoverFiles,shortcuts=$leftoverShortcuts,reg=$leftoverReg")
    }
} finally {
    # Ensure isolated smoke-test temp dirs/registry keys never leak even on error.
    if (Test-Path $regRootPs) {
        Remove-Item -Path $regRootPs -Recurse -Force -ErrorAction SilentlyContinue
    }
    foreach ($d in @($profileDir, $shortcutDir, $installDir)) {
        if (Test-Path $d) {
            Remove-Item -Path $d -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}

[void]$report.AppendLine("")
if ($failures.Count -eq 0) {
    [void]$report.AppendLine("OVERALL_STATUS=PASS")
    [void]$report.AppendLine("FAILURES=none")
} else {
    [void]$report.AppendLine("OVERALL_STATUS=FAIL")
    [void]$report.AppendLine("FAILURES=$($failures -join '; ')")
}

Write-Utf8NoBom $logAbs $report.ToString()
Write-Host $report.ToString()
if ($failures.Count -gt 0) {
    exit 1
}
exit 0
