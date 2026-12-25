//! Build script compiling the minimal MSVC C shim `wgl_dx_interop_shim.c` with zero extra crates.

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=src/wmf/wgl_dx_interop_shim.c");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_os != "windows" || target_env != "msvc" {
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set"));
    let src = PathBuf::from("src/wmf/wgl_dx_interop_shim.c");
    let obj = out_dir.join("wgl_dx_interop_shim.obj");
    let lib = out_dir.join("helix_wgl_dx_interop.lib");

    let cl_status = Command::new("cl.exe")
        .args(["/nologo", "/c", "/O2", "/W3", "/MD"])
        .arg(format!("/Fo{}", obj.display()))
        .arg(&src)
        .status()
        .expect("cl.exe must be available inside MSVC Build Tools environment");
    assert!(cl_status.success(), "cl.exe failed compiling wgl_dx_interop_shim.c");

    let lib_status = Command::new("lib.exe")
        .args(["/nologo"])
        .arg(format!("/OUT:{}", lib.display()))
        .arg(&obj)
        .status()
        .expect("lib.exe must be available inside MSVC Build Tools environment");
    assert!(lib_status.success(), "lib.exe failed archiving helix_wgl_dx_interop.lib");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=helix_wgl_dx_interop");
    println!("cargo:rustc-link-lib=dylib=opengl32");
}
