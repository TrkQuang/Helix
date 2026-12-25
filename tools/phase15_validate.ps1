# Phase 15 — Repeatable Windows MSVC Validation, Safety Audit & Forbidden-DLL Check
# Runs serialized checks sized for an 8 GB RAM Windows host (CARGO_BUILD_JOBS=2).
param(
    [switch]$SkipBuild,
    [switch]$SkipTests,
    [switch]$SkipClippy,
    [string]$OutLog = "docs\phase-15\data\phase15_validate.txt"
)

$ErrorActionPreference = "Continue"
$repo = Split-Path -Parent $PSScriptRoot
$shellManifest = Join-Path $repo "crates\helix-servo-shell\Cargo.toml"
$mediaManifest = Join-Path $repo "crates\helix-media\Cargo.toml"
$relDir = Join-Path $repo "crates\helix-servo-shell\target\release"
$outLogAbs = if ([System.IO.Path]::IsPathRooted($OutLog)) { $OutLog } else { Join-Path $repo $OutLog }
New-Item -ItemType Directory -Force -Path (Split-Path -Parent $outLogAbs) | Out-Null

$transcript = New-Object System.Text.StringBuilder
$results = New-Object System.Collections.Generic.List[object]

function Write-Log([string]$msg) {
    Write-Host $msg
    [void]$transcript.AppendLine($msg)
}

function Add-Result([string]$step, [string]$status, [double]$secs, [string]$detail) {
    $results.Add([pscustomobject]@{
        Step   = $step
        Status = $status
        Secs   = [math]::Round($secs, 2)
        Detail = $detail
    })
    Write-Log ("[{0}] {1} ({2:N2}s) - {3}" -f $status, $step, $secs, $detail)
}

function Import-VcVarsEnv {
    if (Get-Command dumpbin.exe -ErrorAction SilentlyContinue) {
        if (Get-Command cl.exe -ErrorAction SilentlyContinue) {
            return "PATH (already configured)"
        }
    }
    $candidates = @(
        "C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Professional\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Enterprise\VC\Auxiliary\Build\vcvars64.bat"
    )
    $vcvars = $candidates | Where-Object { Test-Path $_ } | Select-Object -First 1
    if (-not $vcvars) {
        return $null
    }
    $envLines = cmd.exe /c "`"$vcvars`" >nul 2>&1 && set"
    if ($LASTEXITCODE -ne 0) {
        return $null
    }
    foreach ($line in $envLines) {
        if ($line -match '^([^=]+)=(.*)$') {
            $name = $Matches[1]
            $val  = $Matches[2]
            if ($name -and $name -notmatch '^=') {
                Set-Item -Path "Env:$name" -Value $val
            }
        }
    }
    return $vcvars
}

function Ensure-LibClang {
    if ($env:LIBCLANG_PATH -and (Test-Path (Join-Path $env:LIBCLANG_PATH "libclang.dll"))) {
        return $env:LIBCLANG_PATH
    }
    $candidates = @(
        "C:\Program Files\LLVM\bin",
        "C:\Program Files (x86)\LLVM\bin",
        (Join-Path $env:USERPROFILE "scoop\apps\llvm\current\bin")
    )
    foreach ($dir in $candidates) {
        if ($dir -and (Test-Path (Join-Path $dir "libclang.dll"))) {
            $env:LIBCLANG_PATH = $dir
            return $dir
        }
    }
    return $null
}

function Strip-TestModule([string]$content) {
    # Truncates trailing inline `#[cfg(test)] mod ...` block for production-code audits.
    $m = [regex]::Match($content, '(?m)^\s*#\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+')
    if ($m.Success) {
        return $content.Substring(0, $m.Index)
    }
    return $content
}

function Get-CodeLines([string]$content, [switch]$ExcludeTests) {
    $src = if ($ExcludeTests) { Strip-TestModule $content } else { $content }
    $lines = $src -split "`r?`n"
    $out = New-Object System.Collections.Generic.List[object]
    $inBlockComment = $false
    for ($idx = 0; $idx -lt $lines.Count; $idx++) {
        $line = $lines[$idx]
        $clean = $line
        if ($inBlockComment) {
            $endIdx = $clean.IndexOf("*/")
            if ($endIdx -ge 0) {
                $clean = $clean.Substring($endIdx + 2)
                $inBlockComment = $false
            } else {
                continue
            }
        }
        while ($clean -match '/\*.*?\*/') {
            $clean = [regex]::Replace($clean, '/\*.*?\*/', ' ', 1)
        }
        $openIdx = $clean.IndexOf("/*")
        if ($openIdx -ge 0) {
            $clean = $clean.Substring(0, $openIdx)
            $inBlockComment = $true
        }
        $slashIdx = $clean.IndexOf("//")
        if ($slashIdx -ge 0) {
            $clean = $clean.Substring(0, $slashIdx)
        }
        if ($clean.Trim().Length -gt 0) {
            $out.Add([pscustomobject]@{ LineNo = $idx + 1; Text = $clean; Raw = $line })
        }
    }
    return $out
}

Write-Log "=== HELIX PHASE 15 WINDOWS MSVC VALIDATION ==="
Write-Log "Timestamp : $(Get-Date -Format 'yyyy-MM-dd HH:mm:ss zzz')"
Write-Log "Repo      : $repo"

$vcSource = Import-VcVarsEnv
$env:CARGO_BUILD_JOBS = "2"
$libclang = Ensure-LibClang

Write-Log "MSVC Env  : $(if ($vcSource) { $vcSource } else { 'NOT FOUND' })"
Write-Log "LIBCLANG  : $(if ($libclang) { $libclang } else { 'NOT FOUND' })"
Write-Log "BUILD_JOBS: $($env:CARGO_BUILD_JOBS)"

if (-not $vcSource) {
    Add-Result "env:vcvars64" "FAIL" 0 "vcvars64.bat not found"
} else {
    Add-Result "env:vcvars64" "PASS" 0 $vcSource
}
if (-not $libclang) {
    Add-Result "env:libclang" "FAIL" 0 "libclang.dll not found"
} else {
    Add-Result "env:libclang" "PASS" 0 $libclang
}

# 1. cargo fmt --check
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$fmtShell = & cargo fmt --manifest-path $shellManifest -- --check 2>&1 | Out-String
$fmtShellCode = $LASTEXITCODE
$fmtMedia = & cargo fmt --manifest-path $mediaManifest -- --check 2>&1 | Out-String
$fmtMediaCode = $LASTEXITCODE
$sw.Stop()
if ($fmtShellCode -eq 0 -and $fmtMediaCode -eq 0) {
    Add-Result "cargo_fmt_check" "PASS" $sw.Elapsed.TotalSeconds "helix-servo-shell + helix-media formatted cleanly"
} else {
    $msg = "shell_exit=$fmtShellCode media_exit=$fmtMediaCode"
    Write-Log $fmtShell
    Write-Log $fmtMedia
    Add-Result "cargo_fmt_check" "FAIL" $sw.Elapsed.TotalSeconds $msg
}

# 2. cargo clippy
if ($SkipClippy) {
    Add-Result "cargo_clippy" "SKIP" 0 "Skipped via -SkipClippy"
} else {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $clipOut = & cargo clippy --manifest-path $shellManifest --no-deps --all-targets --features servo-engine -- -D warnings 2>&1 | Out-String
    $clipCode = $LASTEXITCODE
    $sw.Stop()
    [void]$transcript.AppendLine($clipOut)
    if ($clipCode -eq 0) {
        Add-Result "cargo_clippy" "PASS" $sw.Elapsed.TotalSeconds "0 warnings (-D warnings, --all-targets --features servo-engine)"
    } else {
        Write-Log ($clipOut.Trim())
        Add-Result "cargo_clippy" "FAIL" $sw.Elapsed.TotalSeconds "exit=$clipCode (see log)"
    }
}

# 3. Static Rust safety audit
$sw = [System.Diagnostics.Stopwatch]::StartNew()
$auditFail = New-Object System.Collections.Generic.List[string]

$forbidFiles = @(
    (Join-Path $repo "crates\helix-servo-shell\src\lib.rs"),
    (Join-Path $repo "crates\helix-servo-shell\src\main.rs"),
    (Join-Path $repo "crates\helix-servo-shell\src\bin\media_benchmark.rs"),
    (Join-Path $repo "crates\helix-servo-shell\src\bin\memory_benchmark.rs")
)
foreach ($f in $forbidFiles) {
    if (-not (Test-Path $f)) {
        $auditFail.Add("missing forbid-check target: $f")
        continue
    }
    $txt = Get-Content -Path $f -Raw -ErrorAction SilentlyContinue
    if ($txt -notmatch '#!\[forbid\(unsafe_code\)\]') {
        $auditFail.Add("missing #![forbid(unsafe_code)] in $(Split-Path -Leaf $f)")
    }
}

$shellSrcFiles = @(Get-ChildItem -Path (Join-Path $repo "crates\helix-servo-shell\src") -Filter "*.rs" -Recurse -File)
$mediaSrcFiles = @(Get-ChildItem -Path (Join-Path $repo "crates\helix-media\src") -Filter "*.rs" -Recurse -File)

$transmuteHits = New-Object System.Collections.Generic.List[string]
$shellUnsafeHits = New-Object System.Collections.Generic.List[string]
$prodUnwrapHits = New-Object System.Collections.Generic.List[string]
$binUnwrapHits = New-Object System.Collections.Generic.List[string]

foreach ($file in ($shellSrcFiles + $mediaSrcFiles)) {
    $relPath = $file.FullName.Substring($repo.Length).TrimStart('\', '/')
    $isBin = $relPath -match 'helix-servo-shell[\\/]src[\\/]bin[\\/]'
    $isShell = $relPath -match '^crates[\\/]helix-servo-shell[\\/]'
    $raw = Get-Content -Path $file.FullName -Raw
    $codeLines = Get-CodeLines -content $raw -ExcludeTests

    foreach ($cl in $codeLines) {
        if ($cl.Text -match '\btransmute\b') {
            $transmuteHits.Add("${relPath}:$($cl.LineNo): $($cl.Text.Trim())")
        }
        if ($isShell -and ($cl.Text -match '\bunsafe\b') -and ($cl.Text -notmatch 'unsafe_code')) {
            $shellUnsafeHits.Add("${relPath}:$($cl.LineNo): $($cl.Text.Trim())")
        }
        if ($cl.Text -match '\.unwrap\s*\(') {
            if ($isBin) {
                $binUnwrapHits.Add("${relPath}:$($cl.LineNo)")
            } else {
                $prodUnwrapHits.Add("${relPath}:$($cl.LineNo): $($cl.Text.Trim())")
            }
        }
    }
}

if ($transmuteHits.Count -gt 0) {
    $auditFail.Add("std::mem::transmute hits=$($transmuteHits.Count)")
    $transmuteHits | ForEach-Object { Write-Log "  [TRANSMUTE] $_" }
}
if ($shellUnsafeHits.Count -gt 0) {
    $auditFail.Add("unsafe in helix-servo-shell hits=$($shellUnsafeHits.Count)")
    $shellUnsafeHits | ForEach-Object { Write-Log "  [UNSAFE] $_" }
}
if ($prodUnwrapHits.Count -gt 0) {
    $auditFail.Add("runtime .unwrap() in production src hits=$($prodUnwrapHits.Count)")
    $prodUnwrapHits | Select-Object -First 30 | ForEach-Object { Write-Log "  [UNWRAP] $_" }
}
$sw.Stop()
$auditSummary = "transmute=$($transmuteHits.Count) shell_unsafe=$($shellUnsafeHits.Count) prod_unwrap=$($prodUnwrapHits.Count) bin_unwrap_info=$($binUnwrapHits.Count)"
if ($auditFail.Count -eq 0) {
    Add-Result "static_rust_audit" "PASS" $sw.Elapsed.TotalSeconds $auditSummary
} else {
    Add-Result "static_rust_audit" "FAIL" $sw.Elapsed.TotalSeconds ("$auditSummary | " + ($auditFail -join '; '))
}

# 4. cargo test --features servo-engine
if ($SkipTests) {
    Add-Result "cargo_test" "SKIP" 0 "Skipped via -SkipTests"
} else {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $testOut = & cargo test --manifest-path $shellManifest --features servo-engine 2>&1 | Out-String
    $testCode = $LASTEXITCODE
    $sw.Stop()
    [void]$transcript.AppendLine($testOut)
    if ($testCode -eq 0) {
        $passedSum = ([regex]::Matches($testOut, 'test result: ok\. \d+ passed; \d+ failed; \d+ ignored') | ForEach-Object { $_.Value }) -join ' | '
        Add-Result "cargo_test" "PASS" $sw.Elapsed.TotalSeconds $(if ($passedSum) { $passedSum } else { "exit=0" })
    } else {
        Write-Log ($testOut.Trim())
        Add-Result "cargo_test" "FAIL" $sw.Elapsed.TotalSeconds "exit=$testCode (see log)"
    }
}

# 5. Release thin-LTO build
$bins = @("helix-servo", "media_benchmark", "memory_benchmark")
if ($SkipBuild) {
    Add-Result "release_build" "SKIP" 0 "Skipped via -SkipBuild"
} else {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $buildArgs = @("build", "--manifest-path", $shellManifest, "--release", "--features", "servo-engine")
    foreach ($b in $bins) { $buildArgs += @("--bin", $b) }
    $buildOut = & cargo @buildArgs 2>&1 | Out-String
    $buildCode = $LASTEXITCODE
    $sw.Stop()
    [void]$transcript.AppendLine($buildOut)
    if ($buildCode -eq 0) {
        $sizes = ($bins | ForEach-Object {
            $exePath = Join-Path $relDir "$_.exe"
            if (Test-Path $exePath) {
                $len = (Get-Item $exePath).Length
                "${_}.exe=$([math]::Round($len/1MB,2))MiB(${len}B)"
            } else {
                "${_}.exe=MISSING"
            }
        }) -join ', '
        Add-Result "release_build" "PASS" $sw.Elapsed.TotalSeconds $sizes
    } else {
        Write-Log ($buildOut.Trim())
        Add-Result "release_build" "FAIL" $sw.Elapsed.TotalSeconds "exit=$buildCode (see log)"
    }
}

# 6. dumpbin /dependents forbidden-DLL check
$dumpbin = Get-Command dumpbin.exe -ErrorAction SilentlyContinue
$dumpFile = Join-Path $repo "docs\phase-15\data\dumpbin_phase15_release.txt"
$forbiddenPattern = '(?i)(cef|webview|gst|avcodec|avformat|ssl-1_1|crypto-1_1|libEGL|libGLESv2|wry)'
if (-not $dumpbin) {
    Add-Result "dumpbin_forbidden_dlls" "SKIP" 0 "dumpbin.exe not found in environment"
} else {
    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $dumpSb = New-Object System.Text.StringBuilder
    $dllViolations = New-Object System.Collections.Generic.List[string]
    $checkedCount = 0
    $missingExes = New-Object System.Collections.Generic.List[string]

    foreach ($b in $bins) {
        $exePath = Join-Path $relDir "$b.exe"
        if (-not (Test-Path $exePath)) {
            $missingExes.Add("$b.exe")
            continue
        }
        $checkedCount++
        $out = & dumpbin.exe /dependents $exePath 2>&1 | Out-String
        [void]$dumpSb.AppendLine("=== DUMPBIN /DEPENDENTS: $b.exe ($((Get-Item $exePath).Length) B) ===")
        [void]$dumpSb.AppendLine($out)
        foreach ($line in ($out -split "`r?`n")) {
            $trim = $line.Trim()
            if ($trim -match '\.dll$' -and $trim -match $forbiddenPattern) {
                $dllViolations.Add("$b.exe -> $trim")
            }
        }
    }
    $dumpSb.ToString() | Set-Content -Path $dumpFile -Encoding UTF8
    $sw.Stop()
    if ($missingExes.Count -gt 0) {
        Add-Result "dumpbin_forbidden_dlls" "FAIL" $sw.Elapsed.TotalSeconds ("missing binaries: " + ($missingExes -join ', '))
    } elseif ($dllViolations.Count -gt 0) {
        Add-Result "dumpbin_forbidden_dlls" "FAIL" $sw.Elapsed.TotalSeconds ("FORBIDDEN DLLs: " + ($dllViolations -join '; '))
    } else {
        Add-Result "dumpbin_forbidden_dlls" "PASS" $sw.Elapsed.TotalSeconds "checked=$checkedCount binaries, 0 forbidden DLLs (saved dumpbin_phase15_release.txt)"
    }
}

Write-Log ""
Write-Log "=== PHASE 15 VALIDATION SUMMARY ==="
Write-Log "| Step | Status | Time (s) | Detail |"
Write-Log "|---|---|---:|---|"
foreach ($r in $results) {
    Write-Log ("| {0} | {1} | {2:N2} | {3} |" -f $r.Step, $r.Status, $r.Secs, $r.Detail)
}

$passCount = @($results | Where-Object { $_.Status -eq "PASS" }).Count
$failCount = @($results | Where-Object { $_.Status -eq "FAIL" }).Count
$skipCount = @($results | Where-Object { $_.Status -eq "SKIP" }).Count
Write-Log ""
Write-Log "TOTAL: PASS=$passCount FAIL=$failCount SKIP=$skipCount"

$transcript.ToString() | Set-Content -Path $outLogAbs -Encoding UTF8
Write-Host "Saved validation log to: $outLogAbs"

if ($failCount -gt 0) {
    exit 1
}
exit 0
