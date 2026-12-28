//! Embeds the Helix Windows icon (`assets/logo/helix.ico`), `PerMonitorV2`/UTF-8
//! application manifest (`helix-servo.exe.manifest`), and `VERSIONINFO` metadata
//! into `helix-servo.exe`.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=helix.rc");
    println!("cargo:rerun-if-changed=helix-servo.exe.manifest");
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
    let rc_file = manifest_dir.join("helix.rc");
    let manifest_file = manifest_dir.join("helix-servo.exe.manifest");
    let ico_file = manifest_dir.join("../../assets/logo/helix.ico");
    if !rc_file.is_file() || !manifest_file.is_file() || !ico_file.is_file() {
        println!(
            "cargo:warning=helix.rc, helix-servo.exe.manifest, or helix.ico missing; skipping Windows resource embedding"
        );
        return;
    }

    match env::var("CARGO_CFG_TARGET_ENV").as_deref() {
        Ok("gnu") => compile_gnu(&rc_file, &manifest_dir, &out_dir),
        Ok("msvc") => compile_msvc(&rc_file, &manifest_dir, &out_dir),
        _ => {}
    }
}

fn compile_gnu(rc_file: &Path, include_dir: &Path, out_dir: &Path) {
    let out_obj = out_dir.join("helix_icon.o");
    let status = Command::new("windres")
        .arg("-I")
        .arg(include_dir)
        .arg("-i")
        .arg(rc_file)
        .arg("-O")
        .arg("coff")
        .arg("-o")
        .arg(&out_obj)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bin=helix-servo={}", out_obj.display());
        }
        Ok(s) => {
            println!("cargo:warning=windres exited with {s}; skipping Windows resource embedding");
        }
        Err(err) => {
            println!(
                "cargo:warning=windres not available ({err}); skipping Windows resource embedding"
            );
        }
    }
}

fn compile_msvc(rc_file: &Path, include_dir: &Path, out_dir: &Path) {
    let Some(rc_exe) = find_msvc_rc() else {
        println!("cargo:warning=rc.exe not found; skipping Windows resource embedding");
        return;
    };
    let out_res = out_dir.join("helix_icon.res");
    let status = Command::new(&rc_exe)
        .arg("/nologo")
        .arg("/i")
        .arg(include_dir)
        .arg(format!("/fo{}", out_res.display()))
        .arg(rc_file)
        .status();
    match status {
        Ok(s) if s.success() => {
            println!("cargo:rustc-link-arg-bin=helix-servo={}", out_res.display());
            // Prevent MSVC link.exe from synthesizing a second RT_MANIFEST ID 1 (CVT1100 collision).
            println!("cargo:rustc-link-arg-bin=helix-servo=/MANIFEST:NO");
        }
        Ok(s) => {
            println!("cargo:warning=rc.exe exited with {s}; skipping Windows resource embedding");
        }
        Err(err) => {
            println!("cargo:warning=rc.exe failed ({err}); skipping Windows resource embedding");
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
