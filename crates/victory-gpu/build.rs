//! Fingerprints the shader translator, so that cached translations
//! (`src/shader_cache.rs`) last until the translator itself changes and not
//! only until the next build of anything.

use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn compile_launch(here: &Path) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    println!("cargo:rerun-if-changed=src/launch.hlsl");
    println!("cargo:rerun-if-env-changed=VICTORY_PC_DXC");
    let dxc = std::env::var_os("VICTORY_PC_DXC").map(PathBuf::from).or_else(|| {
        let kits = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join("Windows Kits/10/bin");
        let mut found: Vec<_> = std::fs::read_dir(kits).ok()?.flatten()
            .map(|e| e.path().join("x64/dxc.exe")).filter(|p| p.is_file()).collect();
        found.sort(); found.pop()
    }).unwrap_or_else(|| PathBuf::from("dxc.exe"));
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("rakasa-launch.dxil");
    let result = std::process::Command::new(&dxc)
        .args(["-nologo", "-T", "as_6_6", "-E", "main", "-Fo"])
        .arg(&out).arg(here.join("src/launch.hlsl")).output()
        .expect("DXC is needed to compile launch.hlsl; set VICTORY_PC_DXC to a recent dxc.exe");
    assert!(result.status.success(), "launch.hlsl failed: {}", String::from_utf8_lossy(&result.stderr));
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    compile_launch(&here);
    let crates = here.join("..");
    let root = crates.join("..");
    // The translator, what it is built from, and the form entries are kept in.
    let mut all = vec![
        crates.join("victory-shader/Cargo.toml"),
        here.join("src/shader_cache.rs"),
        root.join("Cargo.lock"),
        root.join("rust-toolchain.toml"),
    ];
    let source = crates.join("victory-shader/src");
    println!("cargo:rerun-if-changed={}", source.display());
    files(&source, &mut all);
    all.sort();
    let mut hash = blake3::Hasher::new();
    for path in &all {
        println!("cargo:rerun-if-changed={}", path.display());
        // Names and line endings as they are in every checkout.
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes: Vec<u8> = std::fs::read(path).unwrap_or_default().into_iter().filter(|&b| b != 13).collect();
        hash.update(name.as_bytes());
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=VICTORY_TRANSLATOR={}", hash.finalize().to_hex());
    // The `dlss` feature links the DLSS SDK's loader (`nvsdk_ngx_d.lib`, the
    // dynamic-CRT one) from `VICTORY_DLSS_SDK`.
    println!("cargo:rerun-if-env-changed=VICTORY_DLSS_SDK");
    if std::env::var_os("CARGO_FEATURE_DLSS").is_some() {
        let sdk = std::env::var_os("VICTORY_DLSS_SDK")
            .map(PathBuf::from)
            .expect("the dlss feature needs VICTORY_DLSS_SDK (the NVIDIA/DLSS checkout)");
        println!("cargo:rustc-link-search=native={}", sdk.join("lib/Windows_x86_64/x64").display());
    }
}
