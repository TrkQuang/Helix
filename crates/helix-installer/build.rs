//! Embeds icon, VERSIONINFO, and PerMonitorV2/asInvoker manifest into `helix-installer.exe`.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=helix-installer.rc");
    println!("cargo:rerun-if-changed=helix-installer.exe.manifest");
    println!("cargo:rerun-if-changed=../../assets/logo/helix.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = match env::var("CARGO_MANIFEST_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => return,
    };
    let out_dir = match env::var("OUT_DIR") {
        Ok(d) => PathBuf::from(d),
        Err(_) => return,
    };
    let rc_file = manifest_dir.join("helix-installer.rc");
    let manifest_file = manifest_dir.join("helix-installer.exe.manifest");
    let ico_file = manifest_dir.join("../../assets/logo/helix.ico");
    if !rc_file.is_file() || !manifest_file.is_file() || !ico_file.is_file() {
        println!(
            "cargo:warning=installer resource files missing; skipping Windows resource embedding"
        );
        return;
    }

    match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("gnu") => compile_gnu(&rc_file, &out_dir),
        Ok("msvc") => compile_msvc(&rc_file, &out_dir),
        _ => {}
    }
}

fn compile_gnu(rc_file: &Path, out_dir: &Path) {
    let out_obj = out_dir.join("helix_installer.o");
    let status = Command::new("windres")
        .arg("-i")
        .arg(rc_file)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&out_obj)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!(
                "cargo:rustc-link-arg-bin=helix-installer={}",
                out_obj.display()
            );
        }
        Ok(s) => {
            println!("cargo:warning=windres exited with {s}; skipping resource embedding");
        }
        Err(err) => {
            println!("cargo:warning=windres not available ({err}); skipping resource embedding");
        }
    }
}

fn compile_msvc(rc_file: &Path, out_dir: &Path) {
    let Some(rc_exe) = find_msvc_rc() else {
        println!("cargo:warning=rc.exe not found; skipping Windows resource embedding");
        return;
    };
    let out_res = out_dir.join("helix_installer.res");
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg(format!("/fo{}", out_res.display()))
        .arg(rc_file)
        .status();
    match status {
        Ok(s) if s.success() => {
            // Avoid colliding with the linker's auto-generated RT_MANIFEST ID 1.
            println!("cargo:rustc-link-arg-bin=helix-installer=/MANIFEST:NO");
            println!(
                "cargo:rustc-link-arg-bin=helix-installer={}",
                out_res.display()
            );
        }
        Ok(s) => {
            println!("cargo:warning=rc.exe exited with {s}; skipping resource embedding");
        }
        Err(err) => {
            println!("cargo:warning=rc.exe failed ({err}); skipping resource embedding");
        }
    }
}

fn find_msvc_rc() -> Option<PathBuf> {
    if Command::new("rc.exe")
        .arg("/?")
        .output()
        .is_ok_and(|o| o.status.success())
    {
        return Some(PathBuf::from("rc.exe"));
    }
    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let mut candidates = Vec::new();
    if let Ok(entries) = std::fs::read_dir(kits_bin) {
        for entry in entries.flatten() {
            let p = entry.path().join("x64").join("rc.exe");
            if p.is_file() {
                candidates.push(p);
            }
        }
    }
    candidates.sort();
    candidates.pop()
}
