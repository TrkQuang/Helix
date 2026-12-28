//! Self-extracting user-scope Windows installer and uninstaller for Helix Browser.
//!
//! Uses a deterministic, bounded, SHA-256-verified `HELIXSFX` footer format with
//! zero external archive crate dependencies and `#![forbid(unsafe_code)]`.

#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::env;
use std::fs::{self, File};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;

use ring::digest::{Context, SHA256};

const SFX_MAGIC: &[u8; 8] = b"HELIXSFX";
const SFX_FOOTER_LEN: u64 = 56; // u64 offset + u64 len + [u8; 32] sha256 + [u8; 8] magic
const SFX_FOOTER_LEN_I64: i64 = 56;
const IO_CHUNK_BYTES: usize = 64 * 1024;
const MAX_SFX_FILES: u32 = 512;
const MAX_SFX_PATH_BYTES: usize = 512;
const MAX_SFX_ENTRY_BYTES: u64 = 512 * 1024 * 1024; // 512 MiB per file
const MAX_SFX_PAYLOAD_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB total payload

const DEFAULT_REG_PREFIX: &str = "Software";
const UNINSTALL_KEY_NAME: &str = "HelixBrowser";
const DISPLAY_NAME: &str = "Helix Browser";
const DISPLAY_VERSION: &str = "0.17.0-beta";
const SHORTCUT_NAME: &str = "Helix Browser.lnk";
const UNINSTALLER_EXE_NAME: &str = "HelixUninstall.exe";
const BROWSER_EXE_NAME: &str = "helix-servo.exe";
const ICON_FILE_NAME: &str = "helix.ico";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SfxFooter {
    payload_offset: u64,
    payload_len: u64,
    sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Command {
    Install(InstallOptions),
    Uninstall(UninstallOptions),
    Pack(PackOptions),
    Verify(PathBuf),
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct InstallOptions {
    silent: bool,
    install_dir: Option<PathBuf>,
    shortcut_dir: Option<PathBuf>,
    reg_prefix: String,
    desktop_shortcut: Option<bool>,
    register_default_browser: bool,
    package_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct UninstallOptions {
    silent: bool,
    install_dir: Option<PathBuf>,
    shortcut_dir: Option<PathBuf>,
    reg_prefix: String,
    remove_desktop_shortcut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PackOptions {
    input_dir: PathBuf,
    output_exe: PathBuf,
    base_exe: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ExtractSummary {
    file_count: u32,
    total_bytes: u64,
    payload_offset: u64,
}

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = match parse_cli_args(&args) {
        Ok(c) => c,
        Err(err) => {
            eprintln!("Helix Setup error: {err}");
            eprintln!("Run with --help for usage.");
            return ExitCode::from(2);
        }
    };

    let result = match cmd {
        Command::Help => {
            print_help();
            Ok(())
        }
        Command::Version => {
            println!("Helix Browser Setup {DISPLAY_VERSION} (HELIXSFX)");
            Ok(())
        }
        Command::Verify(path) => run_verify(&path),
        Command::Pack(opts) => run_pack(&opts),
        Command::Install(opts) => run_install(&opts),
        Command::Uninstall(opts) => run_uninstall(&opts),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Helix Setup failed: {err}");
            ExitCode::FAILURE
        }
    }
}

fn print_help() {
    println!(
        "\
Helix Browser Setup {DISPLAY_VERSION} (User-Scope Windows Installer)

Usage:
  HelixSetup-x64.exe [install options]
  HelixSetup-x64.exe --uninstall [uninstall options]
  HelixSetup-x64.exe --pack --input-dir <dir> --output-exe <path> --base-exe <path>
  HelixSetup-x64.exe --verify <path>
  HelixSetup-x64.exe --version
  HelixSetup-x64.exe --help

Install options:
  --silent                 Non-interactive install (default output to stdout)
  --install-dir <path>     Target directory (default: %LOCALAPPDATA%\\Programs\\Helix Browser)
  --shortcut-dir <dir>     Start Menu shortcut folder override
  --reg-prefix <subkey>    HKCU registry prefix (default: Software)
  --desktop-shortcut       Create Desktop shortcut
  --no-desktop-shortcut    Skip Desktop shortcut
  --no-default-browser     Skip HKCU Default Browser registration
  --package <path>         Read HELIXSFX payload from explicit path (testing)

Uninstall options:
  --uninstall              Remove Helix Browser files, shortcuts, and HKCU keys
  --silent                 Non-interactive uninstall
  --install-dir <path>     Installed directory to remove
  --shortcut-dir <dir>     Start Menu shortcut folder override
  --reg-prefix <subkey>    HKCU registry prefix (default: Software)
  --desktop-shortcut       Also remove Desktop shortcut
  --no-desktop-shortcut    Do not remove Desktop shortcut"
    );
}

fn next_value<'a>(args: &'a [String], idx: &mut usize, flag: &str) -> Result<&'a str, String> {
    *idx += 1;
    let Some(val) = args.get(*idx) else {
        return Err(format!("missing value for {flag}"));
    };
    if val.is_empty() {
        return Err(format!("empty value for {flag}"));
    }
    Ok(val.as_str())
}

fn parse_cli_args(args: &[String]) -> Result<Command, String> {
    let mut uninstall = false;
    let mut pack = false;
    let mut verify_path: Option<PathBuf> = None;
    let mut silent = false;
    let mut install_dir: Option<PathBuf> = None;
    let mut shortcut_dir: Option<PathBuf> = None;
    let mut reg_prefix = String::from(DEFAULT_REG_PREFIX);
    let mut desktop_shortcut: Option<bool> = None;
    let mut register_default_browser = true;
    let mut package_path: Option<PathBuf> = None;
    let mut input_dir: Option<PathBuf> = None;
    let mut output_exe: Option<PathBuf> = None;
    let mut base_exe: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--help" | "-h" | "/?" => return Ok(Command::Help),
            "--version" | "-V" => return Ok(Command::Version),
            "--uninstall" => uninstall = true,
            "--pack" => pack = true,
            "--verify" => verify_path = Some(PathBuf::from(next_value(args, &mut i, "--verify")?)),
            "--silent" | "/S" | "-S" => silent = true,
            "--install-dir" => {
                install_dir = Some(PathBuf::from(next_value(args, &mut i, "--install-dir")?));
            }
            "--shortcut-dir" => {
                shortcut_dir = Some(PathBuf::from(next_value(args, &mut i, "--shortcut-dir")?));
            }
            "--reg-prefix" => {
                reg_prefix = validate_reg_prefix(next_value(args, &mut i, "--reg-prefix")?)?;
            }
            "--desktop-shortcut" => desktop_shortcut = Some(true),
            "--no-desktop-shortcut" => desktop_shortcut = Some(false),
            "--no-default-browser" => register_default_browser = false,
            "--package" => {
                package_path = Some(PathBuf::from(next_value(args, &mut i, "--package")?));
            }
            "--input-dir" => {
                input_dir = Some(PathBuf::from(next_value(args, &mut i, "--input-dir")?));
            }
            "--output-exe" => {
                output_exe = Some(PathBuf::from(next_value(args, &mut i, "--output-exe")?));
            }
            "--base-exe" => {
                base_exe = Some(PathBuf::from(next_value(args, &mut i, "--base-exe")?));
            }
            other => return Err(format!("unknown argument: {other}")),
        }
        i += 1;
    }

    if let Some(p) = verify_path {
        if pack || uninstall {
            return Err(String::from(
                "--verify cannot be combined with --pack or --uninstall",
            ));
        }
        return Ok(Command::Verify(p));
    }

    if pack {
        if uninstall {
            return Err(String::from("--pack cannot be combined with --uninstall"));
        }
        let in_dir = input_dir.ok_or_else(|| String::from("--pack requires --input-dir"))?;
        let out_exe = output_exe.ok_or_else(|| String::from("--pack requires --output-exe"))?;
        let base = base_exe.ok_or_else(|| String::from("--pack requires --base-exe"))?;
        return Ok(Command::Pack(PackOptions {
            input_dir: in_dir,
            output_exe: out_exe,
            base_exe: base,
        }));
    }

    if uninstall {
        return Ok(Command::Uninstall(UninstallOptions {
            silent,
            install_dir,
            shortcut_dir,
            reg_prefix,
            remove_desktop_shortcut: desktop_shortcut.unwrap_or(false),
        }));
    }

    Ok(Command::Install(InstallOptions {
        silent,
        install_dir,
        shortcut_dir,
        reg_prefix,
        desktop_shortcut,
        register_default_browser,
        package_path,
    }))
}

fn validate_reg_prefix(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim().trim_matches('\\');
    if trimmed.is_empty() {
        return Err(String::from("registry prefix must not be empty"));
    }
    if trimmed.len() > 200 {
        return Err(String::from("registry prefix exceeds maximum length"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || is_bidi_char(c) || c == '/')
    {
        return Err(String::from("registry prefix contains invalid characters"));
    }
    for seg in trimmed.split('\\') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("invalid registry prefix segment in '{raw}'"));
        }
    }
    Ok(trimmed.to_string())
}

fn is_bidi_char(c: char) -> bool {
    matches!(
        c,
        '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

fn is_windows_reserved_name(segment: &str) -> bool {
    let stem = segment.split('.').next().unwrap_or(segment);
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validates a relative archive entry path against traversal, absolute paths,
/// drive letters, UNC prefixes, NTFS ADS, control/bidi chars, and Windows reserved names.
fn validate_archive_rel_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err(String::from("archive entry path is empty"));
    }
    if raw.len() > MAX_SFX_PATH_BYTES {
        return Err(format!(
            "archive entry path exceeds {MAX_SFX_PATH_BYTES} bytes"
        ));
    }
    if raw.chars().any(|c| c.is_control() || is_bidi_char(c)) {
        return Err(format!(
            "archive entry path contains control/bidi chars: {raw:?}"
        ));
    }
    if raw.contains(':') {
        return Err(format!(
            "archive entry path must not contain ':' (drive letter or ADS): {raw}"
        ));
    }
    if raw.starts_with('/') || raw.starts_with('\\') || raw.ends_with('/') || raw.ends_with('\\') {
        return Err(format!(
            "archive entry path must be strictly relative: {raw}"
        ));
    }

    let normalized = raw.replace('\\', "/");
    if normalized.starts_with("//") {
        return Err(format!("UNC paths are forbidden in archive: {raw}"));
    }

    let mut clean_segments = Vec::new();
    for seg in normalized.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("unsafe path segment '{seg}' in '{raw}'"));
        }
        if seg.ends_with('.') || seg.ends_with(' ') {
            return Err(format!(
                "path segment must not end with dot or space: '{seg}' in '{raw}'"
            ));
        }
        if is_windows_reserved_name(seg) {
            return Err(format!(
                "Windows reserved device name '{seg}' forbidden in archive: {raw}"
            ));
        }
        clean_segments.push(seg);
    }

    Ok(clean_segments.join("/"))
}

fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hex_encode(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn encode_footer(footer: &SfxFooter) -> [u8; 56] {
    let mut buf = [0u8; 56];
    buf[0..8].copy_from_slice(&footer.payload_offset.to_le_bytes());
    buf[8..16].copy_from_slice(&footer.payload_len.to_le_bytes());
    buf[16..48].copy_from_slice(&footer.sha256);
    buf[48..56].copy_from_slice(SFX_MAGIC);
    buf
}

fn decode_footer(buf: &[u8; 56], file_len: u64) -> Result<SfxFooter, String> {
    if &buf[48..56] != SFX_MAGIC {
        return Err(String::from("missing HELIXSFX archive magic footer"));
    }
    let payload_offset = u64::from_le_bytes(
        buf[0..8]
            .try_into()
            .map_err(|_| String::from("invalid footer offset"))?,
    );
    let payload_len = u64::from_le_bytes(
        buf[8..16]
            .try_into()
            .map_err(|_| String::from("invalid footer length"))?,
    );
    let sha256: [u8; 32] = buf[16..48]
        .try_into()
        .map_err(|_| String::from("invalid footer sha256"))?;

    if payload_len == 0 || payload_len > MAX_SFX_PAYLOAD_BYTES {
        return Err(format!("invalid HELIXSFX payload length: {payload_len}"));
    }
    let footer_start = file_len
        .checked_sub(SFX_FOOTER_LEN)
        .ok_or_else(|| String::from("file too small for HELIXSFX footer"))?;
    let payload_end = payload_offset
        .checked_add(payload_len)
        .ok_or_else(|| String::from("HELIXSFX payload bounds overflow"))?;
    if payload_end != footer_start {
        return Err(format!(
            "HELIXSFX payload bounds mismatch: offset={payload_offset} len={payload_len} footer_start={footer_start}"
        ));
    }

    Ok(SfxFooter {
        payload_offset,
        payload_len,
        sha256,
    })
}

/// Verifies the `HELIXSFX` footer and SHA-256 of the entire embedded payload
/// BEFORE any extraction or disk mutation occurs.
fn verify_sfx(path: &Path) -> Result<SfxFooter, String> {
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let file_len = file
        .metadata()
        .map_err(|e| format!("stat {}: {e}", path.display()))?
        .len();
    if file_len < SFX_FOOTER_LEN {
        return Err(format!(
            "{} is too small ({file_len} B) to contain a HELIXSFX payload",
            path.display()
        ));
    }

    file.seek(SeekFrom::End(-SFX_FOOTER_LEN_I64))
        .map_err(|e| format!("seek footer: {e}"))?;
    let mut footer_buf = [0u8; 56];
    file.read_exact(&mut footer_buf)
        .map_err(|e| format!("read footer: {e}"))?;
    let footer = decode_footer(&footer_buf, file_len)?;

    file.seek(SeekFrom::Start(footer.payload_offset))
        .map_err(|e| format!("seek payload: {e}"))?;
    let mut hasher = Context::new(&SHA256);
    let mut remaining = footer.payload_len;
    let mut chunk = vec![0u8; IO_CHUNK_BYTES];
    while remaining > 0 {
        let want = usize::try_from(remaining.min(IO_CHUNK_BYTES as u64)).unwrap_or(IO_CHUNK_BYTES);
        let n = file
            .read(&mut chunk[..want])
            .map_err(|e| format!("read payload for SHA-256: {e}"))?;
        if n == 0 {
            return Err(String::from(
                "unexpected EOF while hashing HELIXSFX payload",
            ));
        }
        hasher.update(&chunk[..n]);
        remaining -= n as u64;
    }

    let computed = hasher.finish();
    let computed_arr: [u8; 32] = computed
        .as_ref()
        .try_into()
        .map_err(|_| String::from("unexpected SHA-256 digest length"))?;
    if !ct_eq_32(&computed_arr, &footer.sha256) {
        return Err(format!(
            "SHA-256 integrity mismatch: expected={} computed={}",
            hex_encode(&footer.sha256),
            hex_encode(&computed_arr)
        ));
    }

    Ok(footer)
}

fn collect_input_files(
    root: &Path,
    dir: &Path,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry {}: {e}", dir.display()))?;
        let path = entry.path();
        let meta =
            fs::symlink_metadata(&path).map_err(|e| format!("lstat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing to pack symlink/reparse point: {}",
                path.display()
            ));
        }
        if meta.is_dir() {
            collect_input_files(root, &path, out)?;
        } else if meta.is_file() {
            if meta.len() > MAX_SFX_ENTRY_BYTES {
                return Err(format!(
                    "file exceeds {MAX_SFX_ENTRY_BYTES} B limit: {}",
                    path.display()
                ));
            }
            let rel = path
                .strip_prefix(root)
                .map_err(|_| format!("strip_prefix failed for {}", path.display()))?;
            let rel_str = rel
                .to_str()
                .ok_or_else(|| format!("non-UTF-8 filename: {}", path.display()))?;
            let clean = validate_archive_rel_path(rel_str)?;
            out.push((clean, path));
        }
    }
    Ok(())
}

fn write_hashed<W: Write>(
    writer: &mut W,
    hasher: &mut Context,
    bytes: &[u8],
    payload_len: &mut u64,
) -> Result<(), String> {
    writer
        .write_all(bytes)
        .map_err(|e| format!("write payload: {e}"))?;
    hasher.update(bytes);
    *payload_len = payload_len
        .checked_add(bytes.len() as u64)
        .ok_or_else(|| String::from("payload size overflow"))?;
    if *payload_len > MAX_SFX_PAYLOAD_BYTES {
        return Err(format!(
            "payload exceeds {MAX_SFX_PAYLOAD_BYTES} byte limit"
        ));
    }
    Ok(())
}

fn sync_and_replace(
    writer: BufWriter<File>,
    tmp_path: &Path,
    dest: &Path,
    label: &str,
) -> Result<(), String> {
    let inner = writer
        .into_inner()
        .map_err(|e| format!("flush {label}: {e}"))?;
    inner.sync_all().map_err(|e| format!("sync {label}: {e}"))?;
    drop(inner);
    if dest.exists() {
        fs::remove_file(dest).map_err(|e| format!("remove old {}: {e}", dest.display()))?;
    }
    fs::rename(tmp_path, dest).map_err(|e| {
        format!(
            "rename {} -> {}: {e}",
            tmp_path.display(),
            dest.display()
        )
    })?;
    Ok(())
}

fn write_packed_entry<W: Write>(
    writer: &mut W,
    hasher: &mut Context,
    rel: &str,
    full_path: &Path,
    chunk: &mut [u8],
    payload_len: &mut u64,
) -> Result<(), String> {
    let rel_bytes = rel.as_bytes();
    let path_len = u32::try_from(rel_bytes.len()).map_err(|_| format!("path too long: {rel}"))?;
    write_hashed(writer, hasher, &path_len.to_le_bytes(), payload_len)?;
    write_hashed(writer, hasher, rel_bytes, payload_len)?;

    let mut src =
        File::open(full_path).map_err(|e| format!("open {}: {e}", full_path.display()))?;
    let data_len = src
        .metadata()
        .map_err(|e| format!("stat {}: {e}", full_path.display()))?
        .len();
    if data_len > MAX_SFX_ENTRY_BYTES {
        return Err(format!(
            "file exceeds {MAX_SFX_ENTRY_BYTES} B limit: {}",
            full_path.display()
        ));
    }
    write_hashed(writer, hasher, &data_len.to_le_bytes(), payload_len)?;

    let mut copied = 0u64;
    loop {
        let n = src
            .read(chunk)
            .map_err(|e| format!("read {}: {e}", full_path.display()))?;
        if n == 0 {
            break;
        }
        write_hashed(writer, hasher, &chunk[..n], payload_len)?;
        copied += n as u64;
    }
    if copied != data_len {
        return Err(format!(
            "file changed size while packing: {} (expected {data_len}, read {copied})",
            full_path.display()
        ));
    }
    Ok(())
}

fn pack_sfx(base_exe: &Path, input_dir: &Path, output_exe: &Path) -> Result<SfxFooter, String> {
    let base_meta = fs::symlink_metadata(base_exe)
        .map_err(|e| format!("stat base exe {}: {e}", base_exe.display()))?;
    if !base_meta.is_file() || base_meta.file_type().is_symlink() {
        return Err(format!(
            "base exe must be a regular non-symlink file: {}",
            base_exe.display()
        ));
    }
    if !input_dir.is_dir() {
        return Err(format!(
            "input directory does not exist: {}",
            input_dir.display()
        ));
    }

    let mut files = Vec::new();
    collect_input_files(input_dir, input_dir, &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut seen_lower = BTreeSet::new();
    for (rel, _) in &files {
        if !seen_lower.insert(rel.to_ascii_lowercase()) {
            return Err(format!("duplicate case-insensitive archive path: {rel}"));
        }
    }
    let file_count = u32::try_from(files.len())
        .map_err(|_| String::from("too many files to pack"))?;
    if file_count == 0 {
        return Err(String::from("input directory contains no files to pack"));
    }
    if file_count > MAX_SFX_FILES {
        return Err(format!(
            "file count {file_count} exceeds MAX_SFX_FILES ({MAX_SFX_FILES})"
        ));
    }

    if let Some(parent) = output_exe.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create output dir {}: {e}", parent.display()))?;
        }
    }
    let tmp_path = output_exe.with_extension("exe.sfxtmp");
    let res = (|| -> Result<SfxFooter, String> {
        let out_file =
            File::create(&tmp_path).map_err(|e| format!("create {}: {e}", tmp_path.display()))?;
        let mut writer = BufWriter::with_capacity(IO_CHUNK_BYTES, out_file);

        // 1. Copy base executable bytes verbatim.
        let mut base_file =
            File::open(base_exe).map_err(|e| format!("open {}: {e}", base_exe.display()))?;
        let payload_offset = io::copy(&mut base_file, &mut writer)
            .map_err(|e| format!("copy base exe: {e}"))?;

        // 2. Write payload and hash incrementally.
        let mut hasher = Context::new(&SHA256);
        let mut payload_len = 0u64;
        write_hashed(
            &mut writer,
            &mut hasher,
            &file_count.to_le_bytes(),
            &mut payload_len,
        )?;

        let mut chunk = vec![0u8; IO_CHUNK_BYTES];
        for (rel, full_path) in &files {
            write_packed_entry(
                &mut writer,
                &mut hasher,
                rel,
                full_path,
                &mut chunk,
                &mut payload_len,
            )?;
        }

        let digest = hasher.finish();
        let sha256: [u8; 32] = digest
            .as_ref()
            .try_into()
            .map_err(|_| String::from("unexpected SHA-256 digest length"))?;
        let footer = SfxFooter {
            payload_offset,
            payload_len,
            sha256,
        };
        let footer_bytes = encode_footer(&footer);
        writer
            .write_all(&footer_bytes)
            .map_err(|e| format!("write footer: {e}"))?;
        sync_and_replace(writer, &tmp_path, output_exe, "output")?;
        Ok(footer)
    })();

    if res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }

    let footer = res?;
    // Immediately verify the written artifact before reporting success.
    let verified = verify_sfx(output_exe)?;
    if verified != footer {
        return Err(String::from("post-pack verification footer mismatch"));
    }
    Ok(verified)
}

fn read_u32_bounded<R: Read>(reader: &mut R, remaining: &mut u64) -> Result<u32, String> {
    if *remaining < 4 {
        return Err(String::from("truncated HELIXSFX payload (u32)"));
    }
    let mut buf = [0u8; 4];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("read payload u32: {e}"))?;
    *remaining -= 4;
    Ok(u32::from_le_bytes(buf))
}

fn read_u64_bounded<R: Read>(reader: &mut R, remaining: &mut u64) -> Result<u64, String> {
    if *remaining < 8 {
        return Err(String::from("truncated HELIXSFX payload (u64)"));
    }
    let mut buf = [0u8; 8];
    reader
        .read_exact(&mut buf)
        .map_err(|e| format!("read payload u64: {e}"))?;
    *remaining -= 8;
    Ok(u64::from_le_bytes(buf))
}

fn join_validated_dest(install_dir: &Path, clean_rel: &str) -> Result<PathBuf, String> {
    let mut dest = install_dir.to_path_buf();
    for seg in clean_rel.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(format!("unsafe destination segment '{seg}'"));
        }
        dest.push(seg);
    }
    if !dest.starts_with(install_dir) {
        return Err(format!(
            "destination escaped install directory: {}",
            dest.display()
        ));
    }
    Ok(dest)
}

fn extract_sfx(sfx_path: &Path, install_dir: &Path) -> Result<ExtractSummary, String> {
    // CRITICAL: verify full SHA-256 of the embedded payload BEFORE creating/writing any file.
    let footer = verify_sfx(sfx_path)?;

    let mut file = File::open(sfx_path).map_err(|e| format!("open {}: {e}", sfx_path.display()))?;
    file.seek(SeekFrom::Start(footer.payload_offset))
        .map_err(|e| format!("seek payload: {e}"))?;

    let mut remaining = footer.payload_len;
    let file_count = read_u32_bounded(&mut file, &mut remaining)?;
    if file_count == 0 || file_count > MAX_SFX_FILES {
        return Err(format!(
            "invalid HELIXSFX file count: {file_count} (max {MAX_SFX_FILES})"
        ));
    }

    fs::create_dir_all(install_dir)
        .map_err(|e| format!("create install dir {}: {e}", install_dir.display()))?;

    let mut seen_lower = BTreeSet::new();
    let mut total_bytes = 0u64;
    let mut chunk = vec![0u8; IO_CHUNK_BYTES];

    for _ in 0..file_count {
        let path_len = read_u32_bounded(&mut file, &mut remaining)? as usize;
        if path_len == 0 || path_len > MAX_SFX_PATH_BYTES || (path_len as u64) > remaining {
            return Err(format!("invalid HELIXSFX path length: {path_len}"));
        }
        let mut path_buf = vec![0u8; path_len];
        file.read_exact(&mut path_buf)
            .map_err(|e| format!("read entry path: {e}"))?;
        remaining -= path_len as u64;

        let raw_path =
            std::str::from_utf8(&path_buf).map_err(|_| String::from("non-UTF-8 archive path"))?;
        let clean_rel = validate_archive_rel_path(raw_path)?;
        if !seen_lower.insert(clean_rel.to_ascii_lowercase()) {
            return Err(format!("duplicate archive entry rejected: {clean_rel}"));
        }

        let data_len = read_u64_bounded(&mut file, &mut remaining)?;
        if data_len > MAX_SFX_ENTRY_BYTES || data_len > remaining {
            return Err(format!(
                "invalid HELIXSFX entry size {data_len} for '{clean_rel}'"
            ));
        }

        let dest = join_validated_dest(install_dir, &clean_rel)?;
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("create dir {}: {e}", parent.display()))?;
        }
        if let Ok(meta) = fs::symlink_metadata(&dest) {
            if meta.file_type().is_symlink() {
                return Err(format!(
                    "refusing to overwrite symlink/reparse point: {}",
                    dest.display()
                ));
            }
        }

        let tmp_dest = dest.with_extension("helixtmp");
        let write_res = (|| -> Result<(), String> {
            let out =
                File::create(&tmp_dest).map_err(|e| format!("create {}: {e}", tmp_dest.display()))?;
            let mut writer = BufWriter::with_capacity(IO_CHUNK_BYTES, out);
            let mut left = data_len;
            while left > 0 {
                let want = usize::try_from(left.min(IO_CHUNK_BYTES as u64)).unwrap_or(IO_CHUNK_BYTES);
                let n = file
                    .read(&mut chunk[..want])
                    .map_err(|e| format!("read entry '{clean_rel}': {e}"))?;
                if n == 0 {
                    return Err(format!("unexpected EOF extracting '{clean_rel}'"));
                }
                writer
                    .write_all(&chunk[..n])
                    .map_err(|e| format!("write entry '{clean_rel}': {e}"))?;
                left -= n as u64;
                remaining -= n as u64;
            }
            sync_and_replace(writer, &tmp_dest, &dest, &clean_rel)
        })();
        if let Err(err) = write_res {
            let _ = fs::remove_file(&tmp_dest);
            return Err(err);
        }

        total_bytes = total_bytes
            .checked_add(data_len)
            .ok_or_else(|| String::from("extracted byte count overflow"))?;
    }

    if remaining != 0 {
        return Err(format!(
            "HELIXSFX payload has {remaining} unexpected trailing bytes"
        ));
    }

    Ok(ExtractSummary {
        file_count,
        total_bytes,
        payload_offset: footer.payload_offset,
    })
}

fn copy_base_uninstaller(sfx_path: &Path, payload_offset: u64, dest: &Path) -> Result<u64, String> {
    if let Ok(meta) = fs::symlink_metadata(dest) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing to overwrite symlink uninstaller: {}",
                dest.display()
            ));
        }
    }
    let tmp_dest = dest.with_extension("helixtmp");
    let copy_res = (|| -> Result<u64, String> {
        let src = File::open(sfx_path).map_err(|e| format!("open {}: {e}", sfx_path.display()))?;
        let mut bounded = src.take(payload_offset);
        let out = File::create(&tmp_dest)
            .map_err(|e| format!("create {}: {e}", tmp_dest.display()))?;
        let mut writer = BufWriter::with_capacity(IO_CHUNK_BYTES, out);
        let copied = io::copy(&mut bounded, &mut writer)
            .map_err(|e| format!("copy uninstaller stub: {e}"))?;
        if copied != payload_offset {
            return Err(format!(
                "uninstaller stub truncated: copied={copied} expected={payload_offset}"
            ));
        }
        sync_and_replace(writer, &tmp_dest, dest, "uninstaller stub")?;
        Ok(copied)
    })();
    if copy_res.is_err() {
        let _ = fs::remove_file(&tmp_dest);
    }
    copy_res
}

fn default_install_dir() -> Result<PathBuf, String> {
    let local_app_data = env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| String::from("LOCALAPPDATA is not set; pass --install-dir"))?;
    Ok(PathBuf::from(local_app_data)
        .join("Programs")
        .join("Helix Browser"))
}

fn default_shortcut_dir() -> Result<PathBuf, String> {
    let app_data = env::var_os("APPDATA")
        .filter(|v| !v.is_empty())
        .ok_or_else(|| String::from("APPDATA is not set; pass --shortcut-dir"))?;
    Ok(PathBuf::from(app_data)
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs"))
}

fn default_desktop_dir() -> Option<PathBuf> {
    env::var_os("USERPROFILE")
        .filter(|v| !v.is_empty())
        .map(|u| PathBuf::from(u).join("Desktop"))
}

fn is_safe_uninstall_dir(path: &Path) -> Result<(), String> {
    let s = path.to_string_lossy();
    if s.trim().is_empty() || s.chars().any(char::is_control) {
        return Err(String::from("invalid install directory path"));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(format!(
            "refusing install directory containing '..': {}",
            path.display()
        ));
    }
    let normal_count = path
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    if normal_count < 2 {
        return Err(format!(
            "refusing to remove overly broad directory: {}",
            path.display()
        ));
    }
    for env_key in ["USERPROFILE", "LOCALAPPDATA", "APPDATA", "TEMP", "TMP"] {
        if let Some(val) = env::var_os(env_key) {
            if paths_equal_ci(path, Path::new(&val)) {
                return Err(format!(
                    "refusing to remove system folder %{env_key}%: {}",
                    path.display()
                ));
            }
        }
    }
    Ok(())
}

fn normalize_cmp(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    while s.ends_with('\\') && s.len() > 3 {
        s.pop();
    }
    s.to_ascii_lowercase()
}

fn paths_equal_ci(a: &Path, b: &Path) -> bool {
    normalize_cmp(a) == normalize_cmp(b)
}

fn path_is_inside(child: &Path, parent: &Path) -> bool {
    let c = normalize_cmp(child);
    let p = normalize_cmp(parent);
    if c == p {
        return true;
    }
    c.starts_with(&format!("{p}\\"))
}

fn remove_dir_contents_no_follow(dir: &Path, skip_file: Option<&Path>) -> Result<bool, String> {
    if !dir.exists() {
        return Ok(true);
    }
    let mut all_removed = true;
    let entries = fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry {}: {e}", dir.display()))?;
        let path = entry.path();
        let meta =
            fs::symlink_metadata(&path).map_err(|e| format!("lstat {}: {e}", path.display()))?;
        if meta.file_type().is_symlink() {
            // Remove only the symlink entry itself, never follow into target.
            if meta.is_dir() {
                fs::remove_dir(&path)
                    .map_err(|e| format!("remove symlink dir {}: {e}", path.display()))?;
            } else {
                fs::remove_file(&path)
                    .map_err(|e| format!("remove symlink {}: {e}", path.display()))?;
            }
        } else if meta.is_dir() {
            let empty = remove_dir_contents_no_follow(&path, skip_file)?;
            if empty {
                fs::remove_dir(&path)
                    .map_err(|e| format!("remove dir {}: {e}", path.display()))?;
            } else {
                all_removed = false;
            }
        } else if skip_file.is_some_and(|sf| paths_equal_ci(&path, sf)) {
            all_removed = false;
        } else {
            fs::remove_file(&path).map_err(|e| format!("remove file {}: {e}", path.display()))?;
        }
    }
    Ok(all_removed)
}

#[cfg(windows)]
fn schedule_self_delete_dir(dir: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let dir_str = dir.to_string_lossy();
    // Reject cmd.exe metacharacters to guarantee zero command injection risk.
    if dir_str
        .chars()
        .any(|c| matches!(c, '"' | '&' | '|' | '%' | '!' | '^' | '<' | '>' | '\r' | '\n'))
    {
        return Err(String::from(
            "install dir contains cmd metacharacters; skipping delayed self-delete",
        ));
    }
    let cmd_arg = format!("ping -n 2 127.0.0.1 >nul & rmdir /S /Q \"{dir_str}\"");
    std::process::Command::new("cmd.exe")
        .arg("/C")
        .raw_arg(cmd_arg)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(|e| format!("spawn delayed cleanup: {e}"))?;
    Ok(())
}

#[cfg(not(windows))]
fn schedule_self_delete_dir(_dir: &Path) -> Result<(), String> {
    Ok(())
}

fn uninstall_root_subkey(reg_prefix: &str) -> String {
    format!(r"{reg_prefix}\Microsoft\Windows\CurrentVersion\Uninstall")
}

fn format_uninstall_command(
    uninstaller_exe: &Path,
    install_dir: &Path,
    shortcut_dir: &Path,
    reg_prefix: &str,
    remove_desktop_shortcut: bool,
) -> String {
    let desktop_flag = if remove_desktop_shortcut {
        "--desktop-shortcut"
    } else {
        "--no-desktop-shortcut"
    };
    format!(
        "\"{}\" --uninstall --install-dir \"{}\" --shortcut-dir \"{}\" --reg-prefix \"{}\" {desktop_flag}",
        uninstaller_exe.display(),
        install_dir.display(),
        shortcut_dir.display(),
        reg_prefix
    )
}

fn run_verify(path: &Path) -> Result<(), String> {
    let footer = verify_sfx(path)?;
    println!(
        "HELIXSFX_VALID=true offset={} len={} sha256={}",
        footer.payload_offset,
        footer.payload_len,
        hex_encode(&footer.sha256)
    );
    Ok(())
}

fn run_pack(opts: &PackOptions) -> Result<(), String> {
    let footer = pack_sfx(&opts.base_exe, &opts.input_dir, &opts.output_exe)?;
    let total_size = fs::metadata(&opts.output_exe)
        .map_err(|e| format!("stat {}: {e}", opts.output_exe.display()))?
        .len();
    println!(
        "PACKED={} total_bytes={} payload_offset={} payload_len={} sha256={}",
        opts.output_exe.display(),
        total_size,
        footer.payload_offset,
        footer.payload_len,
        hex_encode(&footer.sha256)
    );
    Ok(())
}

fn run_install(opts: &InstallOptions) -> Result<(), String> {
    let sfx_path = match &opts.package_path {
        Some(p) => p.clone(),
        None => env::current_exe().map_err(|e| format!("current_exe: {e}"))?,
    };
    let install_dir = match &opts.install_dir {
        Some(d) => d.clone(),
        None => default_install_dir()?,
    };
    let shortcut_dir = match &opts.shortcut_dir {
        Some(d) => d.clone(),
        None => default_shortcut_dir()?,
    };
    is_safe_uninstall_dir(&install_dir)?;

    let summary = extract_sfx(&sfx_path, &install_dir)?;
    let uninstaller_exe = install_dir.join(UNINSTALLER_EXE_NAME);
    let stub_bytes = copy_base_uninstaller(&sfx_path, summary.payload_offset, &uninstaller_exe)?;
    let total_bytes = summary.total_bytes.saturating_add(stub_bytes);
    let estimated_kb = u32::try_from(total_bytes.div_ceil(1024)).unwrap_or(u32::MAX);

    let browser_exe = install_dir.join(BROWSER_EXE_NAME);
    let icon_path = {
        let ico = install_dir.join(ICON_FILE_NAME);
        if ico.is_file() {
            ico
        } else {
            browser_exe.clone()
        }
    };

    fs::create_dir_all(&shortcut_dir)
        .map_err(|e| format!("create shortcut dir {}: {e}", shortcut_dir.display()))?;
    let start_menu_lnk = shortcut_dir.join(SHORTCUT_NAME);
    helix_sandbox::os_integration::create_windows_shortcut(
        &start_menu_lnk,
        &browser_exe,
        "",
        &icon_path,
        "Helix Browser (Servo Engine)",
        &install_dir,
    )?;

    let create_desktop = opts.desktop_shortcut.unwrap_or(!opts.silent);
    if create_desktop {
        if let Some(desktop_dir) = default_desktop_dir() {
            let desktop_lnk = desktop_dir.join(SHORTCUT_NAME);
            helix_sandbox::os_integration::create_windows_shortcut(
                &desktop_lnk,
                &browser_exe,
                "",
                &icon_path,
                "Helix Browser (Servo Engine)",
                &install_dir,
            )?;
        }
    }

    let uninstall_cmd = format_uninstall_command(
        &uninstaller_exe,
        &install_dir,
        &shortcut_dir,
        &opts.reg_prefix,
        create_desktop,
    );
    let uninstall_root = uninstall_root_subkey(&opts.reg_prefix);
    helix_sandbox::os_integration::register_uninstall_entry_under(
        &uninstall_root,
        UNINSTALL_KEY_NAME,
        DISPLAY_NAME,
        DISPLAY_VERSION,
        &install_dir,
        &browser_exe,
        &uninstall_cmd,
        estimated_kb,
    )?;

    if opts.register_default_browser {
        helix_sandbox::os_integration::register_default_browser_under(
            &opts.reg_prefix,
            &browser_exe,
            &icon_path,
        )?;
    }

    println!(
        "INSTALLED=true files={} bytes={} estimated_kb={} dir=\"{}\" shortcut=\"{}\" reg_prefix=\"{}\" default_browser={} desktop_shortcut={}",
        summary.file_count,
        total_bytes,
        estimated_kb,
        install_dir.display(),
        start_menu_lnk.display(),
        opts.reg_prefix,
        opts.register_default_browser,
        create_desktop
    );
    Ok(())
}

fn run_uninstall(opts: &UninstallOptions) -> Result<(), String> {
    let current_exe = env::current_exe().ok();
    let install_dir = match &opts.install_dir {
        Some(d) => d.clone(),
        None => default_install_dir()?,
    };
    let shortcut_dir = match &opts.shortcut_dir {
        Some(d) => d.clone(),
        None => default_shortcut_dir()?,
    };
    is_safe_uninstall_dir(&install_dir)?;

    let start_menu_lnk = shortcut_dir.join(SHORTCUT_NAME);
    if let Ok(meta) = fs::symlink_metadata(&start_menu_lnk) {
        if !meta.is_dir() {
            let _ = fs::remove_file(&start_menu_lnk);
        }
    }

    if opts.remove_desktop_shortcut {
        if let Some(desktop_dir) = default_desktop_dir() {
            let desktop_lnk = desktop_dir.join(SHORTCUT_NAME);
            if let Ok(meta) = fs::symlink_metadata(&desktop_lnk) {
                if !meta.is_dir() {
                    let _ = fs::remove_file(&desktop_lnk);
                }
            }
        }
    }

    let uninstall_root = uninstall_root_subkey(&opts.reg_prefix);
    let _ = helix_sandbox::os_integration::unregister_uninstall_entry_under(
        &uninstall_root,
        UNINSTALL_KEY_NAME,
    );
    let _ = helix_sandbox::os_integration::unregister_default_browser_under(&opts.reg_prefix);

    let running_inside = current_exe
        .as_deref()
        .is_some_and(|exe| path_is_inside(exe, &install_dir));
    let skip_exe = if running_inside {
        current_exe.as_deref()
    } else {
        None
    };

    let all_removed = remove_dir_contents_no_follow(&install_dir, skip_exe)?;
    if all_removed && install_dir.exists() {
        fs::remove_dir(&install_dir)
            .map_err(|e| format!("remove install dir {}: {e}", install_dir.display()))?;
    } else if running_inside && install_dir.exists() {
        if let Err(err) = schedule_self_delete_dir(&install_dir) {
            eprintln!("note: {err}");
        }
    }

    if !opts.silent {
        eprintln!("Removing {DISPLAY_NAME} from {}...", install_dir.display());
    }
    println!(
        "UNINSTALLED=true dir=\"{}\" shortcut=\"{}\" reg_prefix=\"{}\" immediate_clean={}",
        install_dir.display(),
        start_menu_lnk.display(),
        opts.reg_prefix,
        all_removed
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    fn temp_test_dir(label: &str) -> PathBuf {
        let id = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = env::temp_dir().join(format!("helix-installer-test-{}-{label}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn path_validation_rejects_traversal_ads_and_reserved_names() {
        let bad = [
            "",
            "../evil.exe",
            "sub/../../evil.exe",
            "/etc/passwd",
            "\\windows\\system32\\cmd.exe",
            "C:/windows/win.ini",
            "C:\\helix.exe",
            "\\\\server\\share\\file.txt",
            "//server/share/file.txt",
            "helix.exe:hidden",
            "CON",
            "sub/nul.txt",
            "COM1.dll",
            "lpt9",
            "dir/trailing.",
            "dir/trailing ",
            "bad\0name.txt",
            "bidi\u{202E}exe.txt",
            "dir//double.txt",
            "dir/./dot.txt",
            "trailing/",
        ];
        for case in bad {
            assert!(
                validate_archive_rel_path(case).is_err(),
                "expected rejection for {case:?}"
            );
        }

        assert_eq!(
            validate_archive_rel_path("helix-servo.exe").expect("valid root file"),
            "helix-servo.exe"
        );
        assert_eq!(
            validate_archive_rel_path("sub\\nested\\data.json").expect("valid nested file"),
            "sub/nested/data.json"
        );
    }

    #[test]
    fn pack_verify_extract_round_trip_and_tamper_rejection() {
        let root = temp_test_dir("roundtrip");
        let base_exe = root.join("base.exe");
        let input_dir = root.join("stage");
        let output_exe = root.join("HelixSetup-x64.exe");
        let extract_dir = root.join("installed");

        fs::create_dir_all(input_dir.join("sub")).expect("create sub dir");
        let base_bytes = b"MZ-FAKE-STUB-HEADER-1234567890";
        fs::write(&base_exe, base_bytes).expect("write base");
        fs::write(input_dir.join("helix-servo.exe"), b"BINARY-PAYLOAD-ABC")
            .expect("write helix-servo.exe");
        fs::write(input_dir.join("sub/notes.txt"), "Xin chao Helix!".as_bytes())
            .expect("write nested file");
        fs::write(input_dir.join("empty.dat"), b"").expect("write empty file");

        let footer = pack_sfx(&base_exe, &input_dir, &output_exe).expect("pack_sfx");
        assert_eq!(footer.payload_offset, base_bytes.len() as u64);

        let verified = verify_sfx(&output_exe).expect("verify_sfx");
        assert_eq!(verified, footer);

        let summary = extract_sfx(&output_exe, &extract_dir).expect("extract_sfx");
        assert_eq!(summary.file_count, 3);
        assert_eq!(
            fs::read(extract_dir.join("helix-servo.exe")).expect("read exe"),
            b"BINARY-PAYLOAD-ABC"
        );
        assert_eq!(
            fs::read_to_string(extract_dir.join("sub/notes.txt")).expect("read notes"),
            "Xin chao Helix!"
        );
        assert_eq!(
            fs::read(extract_dir.join("empty.dat")).expect("read empty"),
            b""
        );

        let stub = extract_dir.join("HelixUninstall.exe");
        copy_base_uninstaller(&output_exe, summary.payload_offset, &stub).expect("copy stub");
        assert_eq!(fs::read(&stub).expect("read stub"), base_bytes);

        // Flip 1 bit inside the payload and confirm rejection BEFORE extracting a single byte.
        let mut raw = fs::read(&output_exe).expect("read packed exe");
        raw[footer.payload_offset as usize] ^= 0x01;
        let tampered_exe = root.join("tampered.exe");
        fs::write(&tampered_exe, raw).expect("write tampered");

        let tampered_out = root.join("should_not_exist");
        assert!(verify_sfx(&tampered_exe).is_err());
        assert!(extract_sfx(&tampered_exe, &tampered_out).is_err());
        assert!(!tampered_out.exists(), "must not touch disk on hash mismatch");

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cli_parser_supports_all_modes() {
        let install = parse_cli_args(&[
            "--silent".into(),
            "--install-dir".into(),
            r"C:\Temp\Helix".into(),
            "--shortcut-dir".into(),
            r"C:\Temp\Links".into(),
            "--reg-prefix".into(),
            r"Software\HelixSmokeTest17".into(),
            "--no-desktop-shortcut".into(),
            "--no-default-browser".into(),
        ])
        .expect("parse install");
        assert!(matches!(
            install,
            Command::Install(InstallOptions {
                silent: true,
                desktop_shortcut: Some(false),
                register_default_browser: false,
                ..
            })
        ));

        let uninstall = parse_cli_args(&[
            "--uninstall".into(),
            "--silent".into(),
            "--install-dir".into(),
            r"C:\Temp\Helix".into(),
            "--reg-prefix".into(),
            r"Software\HelixSmokeTest17".into(),
        ])
        .expect("parse uninstall");
        assert!(matches!(uninstall, Command::Uninstall(_)));

        let pack = parse_cli_args(&[
            "--pack".into(),
            "--input-dir".into(),
            "stage".into(),
            "--output-exe".into(),
            "out.exe".into(),
            "--base-exe".into(),
            "base.exe".into(),
        ])
        .expect("parse pack");
        assert!(matches!(pack, Command::Pack(_)));

        assert!(parse_cli_args(&["--reg-prefix".into(), "../bad".into()]).is_err());
        assert_eq!(
            uninstall_root_subkey("Software"),
            r"Software\Microsoft\Windows\CurrentVersion\Uninstall"
        );
        assert_eq!(
            uninstall_root_subkey(r"Software\HelixSmokeTest17"),
            r"Software\HelixSmokeTest17\Microsoft\Windows\CurrentVersion\Uninstall"
        );
    }
}
