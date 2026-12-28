# Phase 17 - Windows x64 Release Packaging, SBOM, PE/Manifest & Dumpbin Audit
# Windows PowerShell 5.1 compatible (pure ASCII). Requires NO administrator rights.

param(
    [string]$SourceDir = "crates\helix-servo-shell\target\release",
    [string]$InstallerExe = "crates\helix-installer\target\release\helix-installer.exe",
    [string]$DistRoot = "dist",
    [string]$Version = "0.17.0-beta",
    [string]$AuditLog = "docs\phase-17\data\dumpbin_release_audit.txt",
    [string]$SummaryLog = "docs\phase-17\data\release_package_summary.txt"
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

function Invoke-ProcessCapture {
    param(
        [string]$FilePath,
        [string[]]$ArgList,
        [string]$WorkingDirectory,
        [int]$TimeoutMs = 60000
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = (($ArgList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    if ($WorkingDirectory) {
        $psi.WorkingDirectory = $WorkingDirectory
    }
    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $null = $proc.Start()
    $stdoutTask = $proc.StandardOutput.ReadToEndAsync()
    $stderrTask = $proc.StandardError.ReadToEndAsync()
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
    try { $stdout = $stdoutTask.GetAwaiter().GetResult() } catch { $stdout = "" }
    try { $stderr = $stderrTask.GetAwaiter().GetResult() } catch { $stderr = "" }
    $exitCode = if ($timedOut) { -1 } else { [int]$proc.ExitCode }
    $proc.Dispose()
    return [pscustomobject]@{
        ExitCode = $exitCode
        TimedOut = $timedOut
        StdOut   = $stdout.Trim()
        StdErr   = $stderr.Trim()
    }
}

function Find-Dumpbin {
    $cmd = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
    if ($cmd) {
        return $cmd.Source
    }
    $vswhereCandidates = @(
        "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe",
        "$env:ProgramFiles\Microsoft Visual Studio\Installer\vswhere.exe"
    )
    foreach ($vswhere in $vswhereCandidates) {
        if ($vswhere -and (Test-Path $vswhere)) {
            $instPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null | Select-Object -First 1
            if ($instPath) {
                $found = Get-ChildItem -Path (Join-Path $instPath "VC\Tools\MSVC") -Filter "dumpbin.exe" -Recurse -ErrorAction SilentlyContinue |
                    Where-Object { $_.FullName -match '\\Hostx64\\x64\\dumpbin\.exe$' } |
                    Sort-Object FullName -Descending |
                    Select-Object -First 1
                if ($found) {
                    return $found.FullName
                }
            }
        }
    }
    $vsRoots = @(
        "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC",
        "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Tools\MSVC",
        "C:\Program Files\Microsoft Visual Studio\2022\Professional\VC\Tools\MSVC",
        "C:\Program Files\Microsoft Visual Studio\2022\Enterprise\VC\Tools\MSVC"
    )
    foreach ($root in $vsRoots) {
        if (Test-Path $root) {
            $found = Get-ChildItem -Path $root -Filter "dumpbin.exe" -Recurse -ErrorAction SilentlyContinue |
                Where-Object { $_.FullName -match '\\Hostx64\\x64\\dumpbin\.exe$' } |
                Sort-Object FullName -Descending |
                Select-Object -First 1
            if ($found) {
                return $found.FullName
            }
        }
    }
    return $null
}

function Test-SystemDllName([string]$DllName) {
    return ($DllName -match '(?i)^(kernel32|user32|gdi32|advapi32|shell32|ole32|oleaut32|ws2_32|ntdll|d3d11|dxgi|opengl32|winmm|comctl32|comdlg32|crypt32|bcrypt|secur32|ucrtbase|msvcrt)\.dll$')
}

function Parse-CargoLockPackages([string]$LockPath) {
    $packages = New-Object System.Collections.Generic.List[object]
    if (-not (Test-Path $LockPath)) {
        return $packages
    }
    $inPkg = $false
    $name = ""
    $ver = ""
    $source = ""
    $checksum = ""
    $lines = [System.IO.File]::ReadAllLines($LockPath)
    foreach ($line in $lines) {
        $t = $line.Trim()
        if ($t -eq "[[package]]") {
            if ($inPkg -and $name -and $ver) {
                $packages.Add([pscustomobject]@{
                    Name     = $name
                    Version  = $ver
                    Source   = $source
                    Checksum = $checksum
                })
            }
            $inPkg = $true
            $name = ""
            $ver = ""
            $source = ""
            $checksum = ""
            continue
        }
        if ($inPkg -and $t -match '^\[') {
            if ($name -and $ver) {
                $packages.Add([pscustomobject]@{
                    Name     = $name
                    Version  = $ver
                    Source   = $source
                    Checksum = $checksum
                })
            }
            $inPkg = $false
            continue
        }
        if (-not $inPkg) {
            continue
        }
        if ($t -match '^name\s*=\s*"([^"]+)"') { $name = $Matches[1] }
        elseif ($t -match '^version\s*=\s*"([^"]+)"') { $ver = $Matches[1] }
        elseif ($t -match '^source\s*=\s*"([^"]+)"') { $source = $Matches[1] }
        elseif ($t -match '^checksum\s*=\s*"([^"]+)"') { $checksum = $Matches[1] }
    }
    if ($inPkg -and $name -and $ver) {
        $packages.Add([pscustomobject]@{
            Name     = $name
            Version  = $ver
            Source   = $source
            Checksum = $checksum
        })
    }
    return $packages
}

# Pure managed Win32 PE resource inspector (icon count, RT_MANIFEST, VERSIONINFO check).
Add-Type -TypeDefinition @"
using System;
using System.IO;
using System.Text;
using System.Runtime.InteropServices;

public static class HelixPeInspector {
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr LoadLibraryExW(string lpFileName, IntPtr hFile, uint dwFlags);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool FreeLibrary(IntPtr hModule);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool EnumResourceNamesW(IntPtr hModule, IntPtr lpszType, EnumResNameProc lpEnumFunc, IntPtr lParam);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr FindResourceW(IntPtr hModule, IntPtr lpName, IntPtr lpType);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr LoadResource(IntPtr hModule, IntPtr hResInfo);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr LockResource(IntPtr hResData);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint SizeofResource(IntPtr hModule, IntPtr hResInfo);

    private delegate bool EnumResNameProc(IntPtr hModule, IntPtr lpszType, IntPtr lpszName, IntPtr lParam);

    private const uint LOAD_LIBRARY_AS_DATAFILE = 0x00000002;
    private const uint LOAD_LIBRARY_AS_IMAGE_RESOURCE = 0x00000020;
    private static readonly IntPtr RT_ICON = new IntPtr(3);
    private static readonly IntPtr RT_GROUP_ICON = new IntPtr(14);
    private static readonly IntPtr RT_VERSION = new IntPtr(16);
    private static readonly IntPtr RT_MANIFEST = new IntPtr(24);

    public static string Inspect(string path) {
        IntPtr hMod = LoadLibraryExW(path, IntPtr.Zero, LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE);
        if (hMod == IntPtr.Zero) {
            return "ERROR=LoadLibraryExW_failed_" + Marshal.GetLastWin32Error();
        }
        try {
            int iconCount = 0;
            int groupIconCount = 0;
            int versionCount = 0;
            int manifestCount = 0;
            EnumResourceNamesW(hMod, RT_ICON, (m, t, n, p) => { iconCount++; return true; }, IntPtr.Zero);
            EnumResourceNamesW(hMod, RT_GROUP_ICON, (m, t, n, p) => { groupIconCount++; return true; }, IntPtr.Zero);
            EnumResourceNamesW(hMod, RT_VERSION, (m, t, n, p) => { versionCount++; return true; }, IntPtr.Zero);
            EnumResourceNamesW(hMod, RT_MANIFEST, (m, t, n, p) => { manifestCount++; return true; }, IntPtr.Zero);

            string manifestText = "";
            IntPtr hRes = FindResourceW(hMod, new IntPtr(1), RT_MANIFEST);
            if (hRes != IntPtr.Zero) {
                uint size = SizeofResource(hMod, hRes);
                IntPtr hData = LoadResource(hMod, hRes);
                if (hData != IntPtr.Zero && size > 0 && size < 65536) {
                    IntPtr ptr = LockResource(hData);
                    if (ptr != IntPtr.Zero) {
                        byte[] buf = new byte[size];
                        Marshal.Copy(ptr, buf, 0, (int)size);
                        manifestText = Encoding.UTF8.GetString(buf);
                    }
                }
            }
            bool hasAsInvoker = manifestText.Contains("asInvoker");
            bool hasPmV2 = manifestText.Contains("PerMonitorV2");
            bool hasUtf8 = manifestText.Contains("UTF-8");
            return string.Format(
                "RT_ICON={0} RT_GROUP_ICON={1} RT_VERSION={2} RT_MANIFEST={3} MANIFEST_ASINVOKER={4} MANIFEST_PMV2={5} MANIFEST_UTF8={6}",
                iconCount, groupIconCount, versionCount, manifestCount, hasAsInvoker, hasPmV2, hasUtf8
            );
        } finally {
            FreeLibrary(hMod);
        }
    }
}
"@

Add-Type -AssemblyName System.IO.Compression.FileSystem

$sourceDirAbs = Resolve-RepoPath $SourceDir
$installerExeAbs = Resolve-RepoPath $InstallerExe
$distRootAbs = Resolve-RepoPath $DistRoot
$auditLogAbs = Resolve-RepoPath $AuditLog
$summaryLogAbs = Resolve-RepoPath $SummaryLog

$sourceServoExe = Join-Path $sourceDirAbs "helix-servo.exe"
$iconSrc = Join-Path $repo "assets\logo\helix.ico"
$licensesSrc = Join-Path $repo "THIRD-PARTY-LICENSES.md"
$releaseNotesSrc = Join-Path $repo "RELEASE_NOTES_VI.md"

if (-not (Test-Path $sourceServoExe)) {
    throw "Missing Release browser binary: $sourceServoExe"
}
if (-not (Test-Path $installerExeAbs)) {
    throw "Missing Release installer binary: $installerExeAbs"
}
foreach ($req in @($iconSrc, $licensesSrc, $releaseNotesSrc)) {
    if (-not (Test-Path $req)) {
        throw "Missing required release file: $req"
    }
}

$packageName = "helix-browser-$Version-win64-portable"
$stageDir = Join-Path $distRootAbs $packageName
$zipPath = Join-Path $distRootAbs "$packageName.zip"
$sbomPath = Join-Path $distRootAbs "SBOM-phase17.json"
$setupExePath = Join-Path $distRootAbs "HelixSetup-x64.exe"
$shaPath = Join-Path $distRootAbs "SHA256SUMS.txt"

$timestampUtc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
$failures = New-Object System.Collections.Generic.List[string]
$summary = New-Object System.Text.StringBuilder

[void]$summary.AppendLine("=== HELIX BROWSER PHASE 17 RELEASE PACKAGING ===")
[void]$summary.AppendLine("TIMESTAMP_UTC=$timestampUtc")
[void]$summary.AppendLine("VERSION=$Version")
[void]$summary.AppendLine("DIST_ROOT=$distRootAbs")

# 1. Clean and prepare dist root.
New-Item -ItemType Directory -Force -Path $distRootAbs | Out-Null
if (Test-Path $stageDir) {
    Remove-Item -Path $stageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

# 2. Generate CycloneDX 1.5 SBOM JSON from both Cargo.lock files.
$lockRoot = Join-Path $repo "Cargo.lock"
$lockShell = Join-Path $repo "crates\helix-servo-shell\Cargo.lock"
$allPkgs = @()
$allPkgs += Parse-CargoLockPackages $lockRoot
$allPkgs += Parse-CargoLockPackages $lockShell

$dedup = @{}
foreach ($p in $allPkgs) {
    $key = "$($p.Name)@$($p.Version)"
    if (-not $dedup.ContainsKey($key)) {
        $dedup[$key] = $p
    } elseif (-not $dedup[$key].Checksum -and $p.Checksum) {
        $dedup[$key] = $p
    }
}

$components = New-Object System.Collections.Generic.List[object]
foreach ($k in ($dedup.Keys | Sort-Object)) {
    $p = $dedup[$k]
    $comp = [ordered]@{
        type    = "library"
        name    = $p.Name
        version = $p.Version
        purl    = "pkg:cargo/$($p.Name)@$($p.Version)"
    }
    if ($p.Source) {
        $comp["scope"] = "required"
    } else {
        $comp["scope"] = "required"
        $comp["description"] = "Local workspace crate"
    }
    if ($p.Checksum) {
        $comp["hashes"] = @(
            [ordered]@{
                alg     = "SHA-256"
                content = $p.Checksum
            }
        )
    }
    $components.Add($comp)
}

$sbomObj = [ordered]@{
    bomFormat    = "CycloneDX"
    specVersion  = "1.5"
    serialNumber = "urn:uuid:$([guid]::NewGuid().ToString())"
    version      = 1
    metadata     = [ordered]@{
        timestamp = $timestampUtc
        component = [ordered]@{
            type    = "application"
            name    = "helix-browser"
            version = $Version
        }
        tools     = @(
            [ordered]@{
                vendor = "Helix Browser Project"
                name   = "phase17_release_package.ps1"
                version = $Version
            }
        )
    }
    components   = $components
}
$sbomJson = $sbomObj | ConvertTo-Json -Depth 6
Write-Utf8NoBom $sbomPath ($sbomJson + "`r`n")
[void]$summary.AppendLine("SBOM_PATH=$sbomPath")
[void]$summary.AppendLine("SBOM_COMPONENT_COUNT=$($components.Count)")

# 3. Stage portable directory.
Copy-Item -Path $sourceServoExe -Destination (Join-Path $stageDir "helix-servo.exe") -Force
Copy-Item -Path $iconSrc -Destination (Join-Path $stageDir "helix.ico") -Force
Copy-Item -Path $licensesSrc -Destination (Join-Path $stageDir "THIRD-PARTY-LICENSES.md") -Force
Copy-Item -Path $releaseNotesSrc -Destination (Join-Path $stageDir "RELEASE_NOTES_VI.md") -Force
Copy-Item -Path $sbomPath -Destination (Join-Path $stageDir "SBOM-phase17.json") -Force

$companionDlls = @()
foreach ($dll in (Get-ChildItem -Path $sourceDirAbs -Filter "*.dll" -File -ErrorAction SilentlyContinue)) {
    if (Test-SystemDllName $dll.Name) {
        continue
    }
    Copy-Item -Path $dll.FullName -Destination (Join-Path $stageDir $dll.Name) -Force
    $companionDlls += $dll.Name
}
[void]$summary.AppendLine("STAGE_DIR=$stageDir")
[void]$summary.AppendLine("COMPANION_DLL_COUNT=$($companionDlls.Count)")

# 4. Build portable ZIP using System.IO.Compression.ZipFile.
if (Test-Path $zipPath) {
    Remove-Item -Path $zipPath -Force
}
[System.IO.Compression.ZipFile]::CreateFromDirectory(
    $stageDir,
    $zipPath,
    [System.IO.Compression.CompressionLevel]::Optimal,
    $false
)
$zipBytes = (Get-Item $zipPath).Length
[void]$summary.AppendLine("PORTABLE_ZIP=$zipPath")
[void]$summary.AppendLine("PORTABLE_ZIP_BYTES=$zipBytes")

# 5. Build self-extracting HelixSetup-x64.exe using helix-installer.exe --pack.
if (Test-Path $setupExePath) {
    Remove-Item -Path $setupExePath -Force
}
$packRes = Invoke-ProcessCapture -FilePath $installerExeAbs -ArgList @(
    "--pack",
    "--input-dir", $stageDir,
    "--output-exe", $setupExePath,
    "--base-exe", $installerExeAbs
) -WorkingDirectory $repo -TimeoutMs 120000
[void]$summary.AppendLine("INSTALLER_PACK_EXIT=$($packRes.ExitCode)")
[void]$summary.AppendLine("INSTALLER_PACK_OUT=$($packRes.StdOut)")
if ($packRes.ExitCode -ne 0 -or -not (Test-Path $setupExePath)) {
    if ($packRes.StdErr) {
        [void]$summary.AppendLine("INSTALLER_PACK_ERR=$($packRes.StdErr)")
    }
    $failures.Add("installer_pack_failed")
} else {
    $setupBytes = (Get-Item $setupExePath).Length
    [void]$summary.AppendLine("SETUP_EXE=$setupExePath")
    [void]$summary.AppendLine("SETUP_EXE_BYTES=$setupBytes")
}

# 6. Run dumpbin /dependents on EVERY .exe/.dll in dist/.
$forbiddenPattern = '(?i)(cef|webview|gst|avcodec|avformat|ssl-1_1|crypto-1_1|libEGL|libGLESv2|wry)'
$dumpbinPath = Find-Dumpbin
$auditSb = New-Object System.Text.StringBuilder
$forbiddenHits = New-Object System.Collections.Generic.List[string]
$binFiles = @(Get-ChildItem -Path $distRootAbs -Recurse -File | Where-Object { $_.Extension -match '^\.(exe|dll)$' } | Sort-Object FullName)

[void]$auditSb.AppendLine("=== HELIX BROWSER PHASE 17 RELEASE DUMPBIN AUDIT ===")
[void]$auditSb.AppendLine("TIMESTAMP_UTC=$timestampUtc")
[void]$auditSb.AppendLine("FORBIDDEN_DLL_REGEX=$forbiddenPattern")
[void]$auditSb.AppendLine("BINARY_COUNT=$($binFiles.Count)")

if ($dumpbinPath) {
    [void]$auditSb.AppendLine("DUMPBIN_PATH=$dumpbinPath")
    [void]$auditSb.AppendLine("")
    foreach ($bf in $binFiles) {
        $rel = $bf.FullName.Substring($distRootAbs.Length).TrimStart('\')
        $res = Invoke-ProcessCapture -FilePath $dumpbinPath -ArgList @("/dependents", $bf.FullName) -WorkingDirectory $distRootAbs -TimeoutMs 30000
        [void]$auditSb.AppendLine("--- $rel ($($bf.Length) B, exit=$($res.ExitCode)) ---")
        [void]$auditSb.AppendLine($res.StdOut)
        if ($res.ExitCode -ne 0) {
            $failures.Add("dumpbin_failed:$rel")
        } else {
            foreach ($line in ($res.StdOut -split "`r?`n")) {
                $trim = $line.Trim()
                if ($trim -match '\.dll$' -and $trim -match $forbiddenPattern) {
                    $forbiddenHits.Add("$rel -> $trim")
                }
            }
        }
        [void]$auditSb.AppendLine("")
    }
    [void]$auditSb.AppendLine("FORBIDDEN_DLL_HITS=$($forbiddenHits.Count)")
    if ($forbiddenHits.Count -gt 0) {
        foreach ($hit in $forbiddenHits) {
            [void]$auditSb.AppendLine("FORBIDDEN_HIT=$hit")
        }
        $failures.Add("forbidden_dll_hits:$($forbiddenHits.Count)")
    }
    [void]$summary.AppendLine("FORBIDDEN_DLL_HITS=$($forbiddenHits.Count)")
} else {
    [void]$auditSb.AppendLine("DUMPBIN_STATUS=UNAVAILABLE")
    [void]$auditSb.AppendLine("FORBIDDEN_DLL_HITS=NOT_TESTED")
    [void]$summary.AppendLine("FORBIDDEN_DLL_HITS=NOT_TESTED")
    $failures.Add("dumpbin_unavailable")
}
Write-Utf8NoBom $auditLogAbs $auditSb.ToString()

# 7. Check PE VERSIONINFO, icon count, and manifest on helix-servo.exe and HelixSetup-x64.exe.
$peTargets = @(
    @{ Label = "helix-servo.exe"; Path = (Join-Path $stageDir "helix-servo.exe") },
    @{ Label = "HelixSetup-x64.exe"; Path = $setupExePath }
)
foreach ($t in $peTargets) {
    if (-not (Test-Path $t.Path)) {
        [void]$summary.AppendLine("PE_CHECK_$($t.Label)=MISSING")
        $failures.Add("pe_missing:$($t.Label)")
        continue
    }
    $fvi = [System.Diagnostics.FileVersionInfo]::GetVersionInfo($t.Path)
    $resInfo = [HelixPeInspector]::Inspect($t.Path)
    $sig = Get-AuthenticodeSignature -FilePath $t.Path
    [void]$summary.AppendLine("PE_$($t.Label)_PRODUCT=$($fvi.ProductName)")
    [void]$summary.AppendLine("PE_$($t.Label)_DESC=$($fvi.FileDescription)")
    [void]$summary.AppendLine("PE_$($t.Label)_FILEVER=$($fvi.FileVersion)")
    [void]$summary.AppendLine("PE_$($t.Label)_PRODVER=$($fvi.ProductVersion)")
    [void]$summary.AppendLine("PE_$($t.Label)_RESOURCES=$resInfo")
    [void]$summary.AppendLine("PE_$($t.Label)_AUTHENTICODE=$($sig.Status)")
    if ($resInfo -notmatch 'RT_VERSION=[1-9]' -or $resInfo -notmatch 'RT_ICON=[1-9]' -or $resInfo -notmatch 'MANIFEST_ASINVOKER=True' -or $resInfo -notmatch 'MANIFEST_PMV2=True') {
        $failures.Add("pe_resources_incomplete:$($t.Label):$resInfo")
    }
}

# 8. Write dist/SHA256SUMS.txt for all top-level release artifacts.
$hashLines = New-Object System.Collections.Generic.List[string]
$artifacts = @(Get-ChildItem -Path $distRootAbs -File | Where-Object { $_.Name -ne "SHA256SUMS.txt" } | Sort-Object Name)
foreach ($art in $artifacts) {
    $h = (Get-FileHash -Path $art.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    $hashLines.Add("$h  $($art.Name)")
}
Write-Utf8NoBom $shaPath (($hashLines -join "`r`n") + "`r`n")
[void]$summary.AppendLine("SHA256SUMS_PATH=$shaPath")
[void]$summary.AppendLine("=== SHA256SUMS ===")
foreach ($hl in $hashLines) {
    [void]$summary.AppendLine($hl)
}

if ($failures.Count -eq 0) {
    [void]$summary.AppendLine("OVERALL_STATUS=PASS")
    [void]$summary.AppendLine("FAILURES=none")
} else {
    [void]$summary.AppendLine("OVERALL_STATUS=FAIL")
    [void]$summary.AppendLine("FAILURES=$($failures -join '; ')")
}

Write-Utf8NoBom $summaryLogAbs $summary.ToString()
Write-Host $summary.ToString()
if ($failures.Count -gt 0) {
    exit 1
}
exit 0
