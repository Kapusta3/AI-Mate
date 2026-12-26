use std::{env, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=windows.rc");
    println!("cargo:rerun-if-changed=../desktop/icons/icon.ico");
    if env::var("TARGET").unwrap().ends_with("-windows-gnu") {
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("editor-res.o");
        let status = Command::new("windres")
            .args(["-i", "windows.rc", "-O", "coff", "-o"])
            .arg(&out)
            .status()
            .expect("MinGW windres is required");
        assert!(status.success(), "Cannot build editor resources");
        println!("cargo:rustc-link-arg-bin=ai-mate={}", out.display());
    }
}
