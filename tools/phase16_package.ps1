# Phase 16 — Portable Windows x64 Packaging & Verification Script
# Windows PowerShell 5.1 compatible. Requires NO administrator rights.
# Stages dist/helix-browser-phase16-win64-portable/, builds ZIP, extracts to %TEMP%,
# verifies --version / --help via System.Diagnostics.ProcessStartInfo, checks
# Authenticode signature honestly, runs dumpbin forbidden-DLL check, cleans %TEMP%,
# and writes docs/phase-16/data/packaging_verify.txt.

param(
    [string]$SourceDir = "crates\helix-servo-shell\target\release",
    [string]$DistRoot = "dist",
    [string]$PackageName = "helix-browser-phase16-win64-portable",
    [string]$VerifyLog = "docs\phase-16\data\packaging_verify.txt",
    [switch]$SkipLaunchCheck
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

function Join-ProcessArgs([string[]]$ArgList) {
    if (-not $ArgList -or $ArgList.Count -eq 0) {
        return ""
    }
    return (($ArgList | ForEach-Object { Format-ProcessArg $_ }) -join " ")
}

function Invoke-ProcessCapture {
    param(
        [string]$FilePath,
        [string[]]$ArgList,
        [string]$WorkingDirectory,
        [int]$TimeoutMs = 15000
    )
    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $FilePath
    $psi.Arguments = Join-ProcessArgs $ArgList
    $psi.UseShellExecute = $false
    $psi.CreateNoWindow = $true
    $psi.RedirectStandardOutput = $true
    $psi.RedirectStandardError = $true
    if ($WorkingDirectory) {
        $psi.WorkingDirectory = $WorkingDirectory
    }

    $proc = New-Object System.Diagnostics.Process
    $proc.StartInfo = $psi
    $started = $proc.Start()
    if (-not $started) {
        throw "Failed to launch process: $FilePath $($psi.Arguments)"
    }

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
            # Ignore kill race if process exited concurrently.
        }
    } else {
        # Ensure async redirected streams finish flushing after exit.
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

    # Try locating MSVC dumpbin.exe via vswhere.exe without mutating machine state.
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

    # Fallback direct scan of standard VS 2022 locations.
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

function Get-CrateVersion([string]$CargoTomlPath) {
    if (-not (Test-Path $CargoTomlPath)) {
        return "unknown"
    }
    $inPackage = $false
    foreach ($line in (Get-Content -Path $CargoTomlPath)) {
        $trim = $line.Trim()
        if ($trim -match '^\[(.+)\]$') {
            $inPackage = ($Matches[1] -eq "package")
            continue
        }
        if ($inPackage -and $trim -match '^version\s*=\s*"([^"]+)"') {
            return $Matches[1]
        }
    }
    return "unknown"
}

function Test-SystemDllName([string]$DllName) {
    # Skip common Microsoft CRT/system DLLs only when deciding companion status?
    # Note: target/release only holds build-output DLLs; still exclude known OS system names defensively.
    return ($DllName -match '(?i)^(kernel32|user32|gdi32|advapi32|shell32|ole32|oleaut32|ws2_32|ntdll|d3d11|dxgi|opengl32|winmm|comctl32|comdlg32|crypt32|bcrypt|secur32|ucrtbase|msvcrt)\.dll$')
}

$sourceDirAbs = Resolve-RepoPath $SourceDir
$distRootAbs = Resolve-RepoPath $DistRoot
$stageDir = Join-Path $distRootAbs $PackageName
$zipPath = Join-Path $distRootAbs "$PackageName.zip"
$verifyLogAbs = Resolve-RepoPath $VerifyLog
$sourceExe = Join-Path $sourceDirAbs "helix-servo.exe"
$shellCargoToml = Join-Path $repo "crates\helix-servo-shell\Cargo.toml"

if (-not (Test-Path $sourceExe)) {
    throw "Missing Release binary: $sourceExe (build Release before packaging)."
}

$forbiddenPattern = '(?i)(cef|webview|gst|avcodec|avformat|ssl-1_1|crypto-1_1|libEGL|libGLESv2|wry)'
$timestampUtc = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
$crateVersion = Get-CrateVersion $shellCargoToml
$gitHead = "unknown"
$gitBranch = "unknown"
try {
    $gitCmd = Get-Command git.exe -ErrorAction SilentlyContinue
    if ($gitCmd) {
        $h = (& git.exe -C $repo rev-parse --short HEAD 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $h) { $gitHead = $h }
        $b = (& git.exe -C $repo rev-parse --abbrev-ref HEAD 2>$null | Out-String).Trim()
        if ($LASTEXITCODE -eq 0 -and $b) { $gitBranch = $b }
    }
} catch {
    # Keep unknown if git metadata unavailable.
}

$report = New-Object System.Text.StringBuilder
$failures = New-Object System.Collections.Generic.List[string]

[void]$report.AppendLine("=== HELIX BROWSER PHASE 16 PORTABLE PACKAGING VERIFICATION ===")
[void]$report.AppendLine("TIMESTAMP_UTC=$timestampUtc")
[void]$report.AppendLine("PACKAGE_NAME=$PackageName")
[void]$report.AppendLine("CRATE_VERSION=$crateVersion")
[void]$report.AppendLine("GIT_BRANCH=$gitBranch")
[void]$report.AppendLine("GIT_HEAD=$gitHead")
[void]$report.AppendLine("SOURCE_DIR=$sourceDirAbs")
[void]$report.AppendLine("STAGE_DIR=$stageDir")
[void]$report.AppendLine("ZIP_PATH=$zipPath")
[void]$report.AppendLine("SKIP_LAUNCH_CHECK=$([bool]$SkipLaunchCheck)")
[void]$report.AppendLine("ADMIN_RIGHTS_REQUIRED=false")
[void]$report.AppendLine("")

# 1. Clean and create staging directory.
if (Test-Path $stageDir) {
    Remove-Item -Path $stageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
New-Item -ItemType Directory -Force -Path $distRootAbs | Out-Null

# 2. Copy helix-servo.exe.
$stagedExe = Join-Path $stageDir "helix-servo.exe"
Copy-Item -Path $sourceExe -Destination $stagedExe -Force
$exeSize = (Get-Item $stagedExe).Length
[void]$report.AppendLine("STAGED_EXE=helix-servo.exe")
[void]$report.AppendLine("STAGED_EXE_BYTES=$exeSize")

# 3. Copy any non-system companion DLLs present in target/release.
$companionDlls = @()
$releaseDlls = @(Get-ChildItem -Path $sourceDirAbs -Filter "*.dll" -File -ErrorAction SilentlyContinue)
foreach ($dll in $releaseDlls) {
    if (Test-SystemDllName $dll.Name) {
        continue
    }
    Copy-Item -Path $dll.FullName -Destination (Join-Path $stageDir $dll.Name) -Force
    $companionDlls += $dll.Name
}
[void]$report.AppendLine("COMPANION_DLL_COUNT=$($companionDlls.Count)")
if ($companionDlls.Count -gt 0) {
    [void]$report.AppendLine("COMPANION_DLLS=$($companionDlls -join ', ')")
} else {
    [void]$report.AppendLine("COMPANION_DLLS=none")
}

# 4. Copy application icon (prefer assets/logo/helix.ico, fallback to assets/logo/helix-logo.png or assets/Helix.png).
$iconCandidates = @(
    "assets\logo\helix.ico",
    "assets\helix.ico",
    "assets\logo\helix-icon-256.png",
    "assets\logo\helix-logo.png",
    "assets\Helix.png"
)
$copiedIcon = $null
foreach ($relIcon in $iconCandidates) {
    $absIcon = Join-Path $repo $relIcon
    if (Test-Path $absIcon) {
        $destName = Split-Path -Leaf $absIcon
        Copy-Item -Path $absIcon -Destination (Join-Path $stageDir $destName) -Force
        $copiedIcon = "$relIcon -> $destName"
        break
    }
}
if ($copiedIcon) {
    [void]$report.AppendLine("ICON_INCLUDED=$copiedIcon")
} else {
    [void]$report.AppendLine("ICON_INCLUDED=NONE_FOUND")
}

# 5. Write VERSION.txt.
$versionContent = @(
    "Helix Browser (helix-servo) - Phase 16 Portable Windows x64"
    "Version: $crateVersion"
    "Branch: $gitBranch"
    "Commit: $gitHead"
    "Built/Packaged UTC: $timestampUtc"
    "Engine: servo = `"=0.9.0`" (4 local patches)"
    "Target: x86_64-pc-windows-msvc"
    "Code Signing: NotSigned (unsigned developer/research portable build)"
) -join "`r`n"
Write-Utf8NoBom (Join-Path $stageDir "VERSION.txt") ($versionContent + "`r`n")

# 5b. Copy THIRD-PARTY-LICENSES.md (adblock-rust MPL-2.0, EasyList/EasyPrivacy, clipboard-win, etc.).
$licenseSrc = Join-Path $repoRoot "crates\helix-adblock\THIRD-PARTY-LICENSES.md"
if (Test-Path $licenseSrc) {
    Copy-Item -Path $licenseSrc -Destination (Join-Path $stageDir "THIRD-PARTY-LICENSES.md") -Force
    [void]$report.AppendLine("THIRD_PARTY_LICENSES_INCLUDED=True")
} else {
    [void]$report.AppendLine("THIRD_PARTY_LICENSES_INCLUDED=False")
}

# 6. Write Vietnamese README-PORTABLE.md (honest CLI docs + unsigned notice).
$readmeContent = @'
# Helix Browser — Bản Portable Windows x64 (Phase 16)

Bản phân phối portable này chứa tệp thực thi `helix-servo.exe` (động cơ `servo = "=0.9.0"` kèm 4 bản vá cục bộ, giao diện `winit` + `surfman` WGL/D3D11, phát media ngoài tiến trình qua Windows Media Foundation) và không yêu cầu quyền quản trị viên (Administrator) để giải nén hay chạy.

## Cảnh báo trung thực về chữ ký số (Unsigned Build)

- Bản build này **chưa được ký số** (Authenticode status: **NotSigned** — không có chứng chỉ EV/OV Code Signing).
- Windows SmartScreen có thể hiển thị cảnh báo "Windows protected your PC" khi mở lần đầu. Chỉ chạy tệp nếu bạn tự build hoặc đã đối chiếu mã băm SHA-256 trong tệp `SHA256SUMS.txt`.
- Helix Browser Phase 16 là bản thử nghiệm nghiên cứu/tương thích, **không** hỗ trợ DRM (EME/Widevine) hay MSE (MediaSource Extensions).

## Thành phần gói portable

- `helix-servo.exe` — Tệp thực thi trình duyệt chính (Windows x64 MSVC Release).
- `helix.ico` (nếu đi kèm) — Biểu tượng ứng dụng Helix Browser.
- `VERSION.txt` — Phiên bản, nhánh, commit và thời điểm đóng gói.
- `DEPENDENCY-MANIFEST.txt` — Kết quả `dumpbin /dependents` và kiểm tra DLL cấm (không chứa CEF/WebView2/GStreamer/FFmpeg/OpenSSL 1.1/ANGLE/wry).
- `THIRD-PARTY-LICENSES.md` — Thông báo bản quyền mã nguồn mở (`adblock-rust` MPL-2.0, EasyList/EasyPrivacy CC BY-SA 3.0 / GPLv3+, ABPVN, StevenBlack MIT, `clipboard-win` BSL-1.0).
- `SHA256SUMS.txt` — Mã băm SHA-256 thực tế của các tệp trong thư mục portable.

## Cách chạy & Các cờ dòng lệnh (CLI flags)

Mở PowerShell hoặc Command Prompt trong thư mục đã giải nén:

```powershell
# Mở trình duyệt với URL mặc định hoặc trang cụ thể
.\helix-servo.exe https://example.com

# Mở nhiều tab
.\helix-servo.exe --tab https://example.com --tab https://www.rust-lang.org

# Mở tab mới (không kèm URL sẽ mở helix://newtab)
.\helix-servo.exe --new-tab
.\helix-servo.exe --new-tab https://doc.rust-lang.org/book/

# Mở phiên cửa sổ mới sạch (không khôi phục session cũ)
.\helix-servo.exe --new-window https://example.com

# Sử dụng thư mục hồ sơ (profile) riêng biệt
.\helix-servo.exe --user-data-dir ".\profiles\work" https://example.com

# Chế độ ẩn danh (không ghi bookmark/history/session/download xuống UserProfileStore)
.\helix-servo.exe --private --multiprocess https://example.com

# Chụp ảnh màn hình trang web ra PNG (kết hợp --headless hoặc GUI)
.\helix-servo.exe --multiprocess --headless --width 1280 --height 800 --timeout-ms 25000 --auto-close-ms 3500 --screenshot ".\shot.png" https://example.com

# Kiểm tra năng lực codec Windows Media Foundation trong tiến trình media cô lập
.\helix-servo.exe --probe-media

# Xem phiên bản và hướng dẫn đầy đủ
.\helix-servo.exe --version
.\helix-servo.exe --help
```

## Tóm tắt các tùy chọn chính

| Tùy chọn | Ý nghĩa |
|---|---|
| `--user-data-dir <dir>` | Chỉ định thư mục lưu trữ hồ sơ người dùng (bookmarks, history, downloads, settings, session). |
| `--private` | Bật chế độ duyệt riêng tư (0 ghi dữ liệu người dùng xuống đĩa trong `UserProfileStore`). |
| `--new-window` | Mở phiên cửa sổ mới độc lập, bỏ qua khôi phục session cũ. |
| `--new-tab [url]` | Mở thêm tab mới với `url` (hoặc `helix://newtab` nếu không truyền URL). |
| `--screenshot, -o <file.png>` | Lưu ảnh chụp màn hình khung hình đã render ra tệp PNG. |
| `--probe-media` | Dò khả năng giải mã codec WMF qua tiến trình media utility sandboxed. |
| `--multiprocess, -M` | Chạy chế độ đa tiến trình (sandbox AppContainer + Low IL + Job Object). |
| `--headless` | Chạy không mở cửa sổ tương tác (dùng `SoftwareRenderingContext`). |
| `--cpu-render` | Ép dùng đường render phần mềm thay vì GPU WGL/D3D11. |
| `--width, -w <W>` / `--height <H>` | Đặt kích thước viewport. |
| `--auto-close-ms <MS>` | Tự động đóng trình duyệt sau số mili-giây chỉ định. |
| `--timeout-ms <MS>` | Thời gian chờ tải trang tối đa (mili-giây). |
| `--metrics-json <file.json>` | Xuất số liệu đo đạc phiên chạy ra tệp JSON. |
| `--allow-file-root <dir>` | Cho phép truy cập có kiểm soát tệp cục bộ `file://` bên trong thư mục chỉ định. |
| `--disable-shields` | Tắt Helix Native Shields (chặn quảng cáo/tracker) trong phiên chạy hiện tại. |
| `--shields-list <path>` | Nạp thêm tệp bộ lọc cục bộ định dạng Adblock/Hosts cho Helix Shields. |
| `--shields-allow <host>` | Thêm tên miền vào danh sách cho phép (allowlist) của Helix Shields trong phiên. |
| `--verbose` | Bật ghi nhật ký chẩn đoán ra console (chế độ GUI mặc định không mở cửa sổ CMD). |
| `--probe-js <expr>` | Thực thi biểu thức JavaScript thăm dò và in kết quả. |
| `--version, -V` | In phiên bản `helix-servo` và trạng thái `servo-engine`. |
| `--help, -h` | In hướng dẫn sử dụng đầy đủ. |

> **Lưu ý:** Không sử dụng cờ gỡ lỗi `--no-sandbox-dev-only` khi duyệt web thông thường vì cờ này tắt cách ly AppContainer.

## Kiểm tra toàn vẹn tệp

```powershell
Get-Content .\SHA256SUMS.txt
Get-FileHash .\helix-servo.exe -Algorithm SHA256
```

## Giới hạn đã biết

- Chưa có chữ ký số Windows (`NotSigned`).
- Chưa có trình cài đặt MSI/NSIS hay cơ chế tự cập nhật.
- Không hỗ trợ EME/DRM (Widevine) hoặc MSE (MediaSource Extensions).
- Một số trang yêu cầu đăng nhập/CAPTCHA/chống bot có thể chặn truy cập tự động.
'@
Write-Utf8NoBom (Join-Path $stageDir "README-PORTABLE.md") ($readmeContent + "`r`n")

# 7. Run dumpbin /dependents + forbidden-DLL check on staged binaries and write DEPENDENCY-MANIFEST.txt.
$dumpbinPath = Find-Dumpbin
$depSb = New-Object System.Text.StringBuilder
$forbiddenHits = New-Object System.Collections.Generic.List[string]
$targetsToInspect = @($stagedExe) + ($companionDlls | ForEach-Object { Join-Path $stageDir $_ })

[void]$depSb.AppendLine("=== HELIX BROWSER PHASE 16 DEPENDENCY MANIFEST ===")
[void]$depSb.AppendLine("TIMESTAMP_UTC=$timestampUtc")
[void]$depSb.AppendLine("FORBIDDEN_DLL_REGEX=$forbiddenPattern")
if ($dumpbinPath) {
    [void]$depSb.AppendLine("DUMPBIN_PATH=$dumpbinPath")
    [void]$depSb.AppendLine("")
    foreach ($binPath in $targetsToInspect) {
        $binName = Split-Path -Leaf $binPath
        $binBytes = (Get-Item $binPath).Length
        $res = Invoke-ProcessCapture -FilePath $dumpbinPath -ArgList @("/dependents", $binPath) -WorkingDirectory $stageDir -TimeoutMs 30000
        [void]$depSb.AppendLine("--- DUMPBIN /DEPENDENTS: $binName ($binBytes B, exit=$($res.ExitCode)) ---")
        if ($res.ExitCode -ne 0) {
            [void]$depSb.AppendLine($res.StdOut)
            [void]$depSb.AppendLine($res.StdErr)
            $failures.Add("dumpbin_failed:${binName}:exit=$($res.ExitCode)")
        } else {
            [void]$depSb.AppendLine($res.StdOut)
            foreach ($line in ($res.StdOut -split "`r?`n")) {
                $trim = $line.Trim()
                if ($trim -match '\.dll$' -and $trim -match $forbiddenPattern) {
                    $forbiddenHits.Add("$binName -> $trim")
                }
            }
        }
        [void]$depSb.AppendLine("")
    }
    [void]$depSb.AppendLine("FORBIDDEN_DLL_HITS=$($forbiddenHits.Count)")
    if ($forbiddenHits.Count -gt 0) {
        foreach ($hit in $forbiddenHits) {
            [void]$depSb.AppendLine("FORBIDDEN_HIT=$hit")
        }
        $failures.Add("forbidden_dll_hits:$($forbiddenHits.Count)")
    }
    [void]$report.AppendLine("DUMPBIN_STATUS=CHECKED")
    [void]$report.AppendLine("DUMPBIN_PATH=$dumpbinPath")
    [void]$report.AppendLine("FORBIDDEN_DLL_HITS=$($forbiddenHits.Count)")
} else {
    [void]$depSb.AppendLine("DUMPBIN_STATUS=UNAVAILABLE (dumpbin.exe not found on PATH or standard VS 2022 locations)")
    [void]$depSb.AppendLine("FORBIDDEN_DLL_HITS=NOT_TESTED")
    [void]$report.AppendLine("DUMPBIN_STATUS=UNAVAILABLE")
    [void]$report.AppendLine("FORBIDDEN_DLL_HITS=NOT_TESTED")
    $failures.Add("dumpbin_unavailable")
}
Write-Utf8NoBom (Join-Path $stageDir "DEPENDENCY-MANIFEST.txt") $depSb.ToString()

# 8. Compute real SHA-256 hashes for all staged files (excluding SHA256SUMS.txt itself).
$hashLines = New-Object System.Collections.Generic.List[string]
$stagedFiles = @(Get-ChildItem -Path $stageDir -File | Sort-Object Name)
foreach ($sf in $stagedFiles) {
    $h = Get-FileHash -Path $sf.FullName -Algorithm SHA256
    $hashLines.Add("$($h.Hash.ToLowerInvariant())  $($sf.Name)")
}
$shaPath = Join-Path $stageDir "SHA256SUMS.txt"
Write-Utf8NoBom $shaPath (($hashLines -join "`r`n") + "`r`n")
[void]$report.AppendLine("STAGED_FILE_COUNT=$(($stagedFiles.Count + 1))")
[void]$report.AppendLine("SHA256SUMS_ENTRIES=$($hashLines.Count)")

# 9. Build ZIP archive using Compress-Archive -Force.
if (Test-Path $zipPath) {
    Remove-Item -Path $zipPath -Force
}
Compress-Archive -Path (Join-Path $stageDir "*") -DestinationPath $zipPath -CompressionLevel Optimal -Force
$zipItem = Get-Item $zipPath
$zipHash = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
[void]$report.AppendLine("ZIP_BYTES=$($zipItem.Length)")
[void]$report.AppendLine("ZIP_SHA256=$zipHash")
[void]$report.AppendLine("")

# 10. Check Authenticode signature honestly on staged exe.
$sig = Get-AuthenticodeSignature -FilePath $stagedExe
$sigStatus = $sig.Status.ToString()
$sigMsg = if ($sig.StatusMessage) { ($sig.StatusMessage -replace '[\r\n]+', ' ').Trim() } else { "none" }
$sigSigner = if ($sig.SignerCertificate) { $sig.SignerCertificate.Subject } else { "none" }
[void]$report.AppendLine("AUTHENTICODE_STATUS=$sigStatus")
[void]$report.AppendLine("AUTHENTICODE_SIGNER=$sigSigner")
[void]$report.AppendLine("AUTHENTICODE_MESSAGE=$sigMsg")
[void]$report.AppendLine("")

# 11. Extract ZIP to unique %TEMP% directory, verify contents & launch check, then clean up.
$tempExtract = Join-Path $env:TEMP ("helix-p16-pkg-verify-" + $PID + "-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$cleanupOk = $false
try {
    New-Item -ItemType Directory -Force -Path $tempExtract | Out-Null
    Expand-Archive -Path $zipPath -DestinationPath $tempExtract -Force
    $extractedExe = Join-Path $tempExtract "helix-servo.exe"
    $extractedExists = Test-Path $extractedExe
    [void]$report.AppendLine("TEMP_EXTRACT_DIR=$tempExtract")
    [void]$report.AppendLine("EXTRACTED_EXE_EXISTS=$extractedExists")

    if (-not $extractedExists) {
        $failures.Add("extracted_exe_missing")
    } else {
        # Verify extracted SHA256 matches staged exe.
        $stagedExeHash = (Get-FileHash -Path $stagedExe -Algorithm SHA256).Hash.ToLowerInvariant()
        $extractedExeHash = (Get-FileHash -Path $extractedExe -Algorithm SHA256).Hash.ToLowerInvariant()
        $hashMatch = ($stagedExeHash -eq $extractedExeHash)
        [void]$report.AppendLine("EXTRACTED_EXE_SHA256=$extractedExeHash")
        [void]$report.AppendLine("EXTRACTED_EXE_HASH_MATCH=$hashMatch")
        if (-not $hashMatch) {
            $failures.Add("extracted_exe_hash_mismatch")
        }

        if ($SkipLaunchCheck) {
            [void]$report.AppendLine("LAUNCH_VERSION_STATUS=SKIPPED")
            [void]$report.AppendLine("LAUNCH_HELP_STATUS=SKIPPED")
        } else {
            # Verify --version
            $verRes = Invoke-ProcessCapture -FilePath $extractedExe -ArgList @("--version") -WorkingDirectory $tempExtract -TimeoutMs 15000
            [void]$report.AppendLine("LAUNCH_VERSION_EXIT=$($verRes.ExitCode)")
            [void]$report.AppendLine("LAUNCH_VERSION_TIMED_OUT=$($verRes.TimedOut)")
            [void]$report.AppendLine("LAUNCH_VERSION_STDOUT=$($verRes.StdOut -replace '[\r\n]+', ' | ')")
            if ($verRes.StdErr) {
                [void]$report.AppendLine("LAUNCH_VERSION_STDERR=$($verRes.StdErr -replace '[\r\n]+', ' | ')")
            }
            if ($verRes.TimedOut -or $verRes.ExitCode -ne 0 -or $verRes.StdOut.Length -eq 0) {
                [void]$report.AppendLine("LAUNCH_VERSION_STATUS=FAIL")
                $failures.Add("launch_version_failed:exit=$($verRes.ExitCode)")
            } else {
                [void]$report.AppendLine("LAUNCH_VERSION_STATUS=PASS")
            }

            # Verify --help
            $helpRes = Invoke-ProcessCapture -FilePath $extractedExe -ArgList @("--help") -WorkingDirectory $tempExtract -TimeoutMs 15000
            $helpFirstLine = ($helpRes.StdOut -split "`r?`n" | Select-Object -First 1)
            [void]$report.AppendLine("LAUNCH_HELP_EXIT=$($helpRes.ExitCode)")
            [void]$report.AppendLine("LAUNCH_HELP_TIMED_OUT=$($helpRes.TimedOut)")
            [void]$report.AppendLine("LAUNCH_HELP_FIRST_LINE=$helpFirstLine")
            [void]$report.AppendLine("LAUNCH_HELP_LEN=$($helpRes.StdOut.Length)")
            if ($helpRes.StdErr) {
                [void]$report.AppendLine("LAUNCH_HELP_STDERR=$($helpRes.StdErr -replace '[\r\n]+', ' | ')")
            }
            if ($helpRes.TimedOut -or $helpRes.ExitCode -ne 0 -or $helpRes.StdOut -notmatch 'Usage:\s*helix-servo') {
                [void]$report.AppendLine("LAUNCH_HELP_STATUS=FAIL")
                $failures.Add("launch_help_failed:exit=$($helpRes.ExitCode)")
            } else {
                [void]$report.AppendLine("LAUNCH_HELP_STATUS=PASS")
            }
        }
    }
} finally {
    if (Test-Path $tempExtract) {
        try {
            Remove-Item -Path $tempExtract -Recurse -Force
            $cleanupOk = (-not (Test-Path $tempExtract))
        } catch {
            $cleanupOk = $false
        }
    } else {
        $cleanupOk = $true
    }
}
[void]$report.AppendLine("TEMP_CLEANUP_OK=$cleanupOk")
if (-not $cleanupOk) {
    $failures.Add("temp_cleanup_failed")
}

[void]$report.AppendLine("")
[void]$report.AppendLine("=== STAGED FILES & SHA-256 ===")
foreach ($hl in $hashLines) {
    [void]$report.AppendLine($hl)
}
$shaFileHash = (Get-FileHash -Path $shaPath -Algorithm SHA256).Hash.ToLowerInvariant()
[void]$report.AppendLine("$shaFileHash  SHA256SUMS.txt")
[void]$report.AppendLine("")

if ($failures.Count -eq 0) {
    [void]$report.AppendLine("OVERALL_STATUS=PASS")
    [void]$report.AppendLine("FAILURES=none")
} else {
    [void]$report.AppendLine("OVERALL_STATUS=FAIL")
    [void]$report.AppendLine("FAILURES=$($failures -join '; ')")
}

Write-Utf8NoBom $verifyLogAbs $report.ToString()
Write-Host $report.ToString()
Write-Host "Saved packaging verification log to: $verifyLogAbs"

if ($failures.Count -gt 0) {
    exit 1
}
exit 0
