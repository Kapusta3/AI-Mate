use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    // Generate the compressed assets once, before Cargo compiles the client and
    // its test harness in parallel. Both targets must read a finished WASM file.
    let mut attributes = tauri_build::Attributes::new().codegen(tauri_build::CodegenContext::new());
    if env::var("TARGET").unwrap().ends_with("-windows-gnu") {
        exclude_mingw_manifest();
        let windows =
            tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
        attributes = attributes.windows_attributes(windows);
    }
    tauri_build::try_build(attributes).expect("Tauri build failed");
}

// Recent MinGW GCC adds a second RT_MANIFEST after the application's resources.
// Keep the toolchain's other end files and change only this package's link step.
fn exclude_mingw_manifest() {
    let linker = env::var_os("RUSTC_LINKER").unwrap_or_else(|| "gcc".into());
    let Ok(output) = Command::new(linker).arg("-dumpspecs").output() else {
        return;
    };
    let specs = String::from_utf8_lossy(&output.stdout);
    let mut lines = specs
        .lines()
        .skip_while(|line| *line != "*endfile:")
        .skip(1);
    let Some(endfile) = lines.next() else { return };
    let default = "%{!shared:%:if-exists(default-manifest.o%s)}";
    if !endfile.contains(default) {
        return;
    }
    let path = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("app.specs");
    fs::write(
        &path,
        format!("*endfile:\n{}\n\n", endfile.replace(default, "")),
    )
    .expect("Cannot write MinGW link specs");
    println!("cargo:rustc-link-arg=-specs={}", path.display());
}
