use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../src-tauri/icons/icon.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    if !ico_path.is_file() {
        println!(
            "cargo:warning=icon.ico not found at {}; executable will not have an embedded icon",
            ico_path.display()
        );
        return;
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let rc_path = out_dir.join("frf_icon.rc");
    let ico_rc = ico_path
        .canonicalize()
        .unwrap_or(ico_path)
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('\\', "/");
    let rc_contents = format!("1 ICON \"{ico_rc}\"\n");
    if let Err(e) = fs::write(&rc_path, rc_contents) {
        println!("cargo:warning=Failed writing icon rc script: {e}");
        return;
    }

    // Prefer windres outputting pe-x86-64 COFF (links directly with rust-lld / lld-link on MSVC).
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let coff_target = if target_arch == "x86" {
        "pe-i386"
    } else {
        "pe-x86-64"
    };
    let obj_path = out_dir.join("frf_icon.o");
    if run_windres(&rc_path, &obj_path, coff_target) {
        println!("cargo:rustc-link-arg-bins={}", obj_path.display());
        return;
    }

    // Fallback to Windows SDK rc.exe if available.
    let res_path = out_dir.join("frf_icon.res");
    if run_rc_exe(&rc_path, &res_path) {
        println!("cargo:rustc-link-arg-bins={}", res_path.display());
        return;
    }

    println!("cargo:warning=Neither windres nor rc.exe found; exe icon resource not embedded");
}

fn run_windres(rc_path: &Path, obj_path: &Path, coff_target: &str) -> bool {
    let status = Command::new("windres")
        .args([
            "-i",
            &rc_path.to_string_lossy(),
            "-o",
            &obj_path.to_string_lossy(),
            "-O",
            "coff",
            "-F",
            coff_target,
        ])
        .status();
    matches!(status, Ok(s) if s.success()) && obj_path.is_file()
}

fn run_rc_exe(rc_path: &Path, res_path: &Path) -> bool {
    let status = Command::new("rc.exe")
        .args([
            "/nologo",
            &format!("/fo{}", res_path.to_string_lossy()),
            &rc_path.to_string_lossy(),
        ])
        .status();
    matches!(status, Ok(s) if s.success()) && res_path.is_file()
}
