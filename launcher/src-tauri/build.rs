use std::{env, fs, path::PathBuf};

include!("../../crates/jackdaniels-gpu/src/retired_shaders.rs");

const PACK_EXTENSIONS: &[&str] = &["dxil", "views", "interface", "cbvs", "srvs", "tsrvs", "tuavs"];

fn emit_shipped_shaders() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let shaders_dir = manifest_dir.join("../../shaders/replace");
    println!("cargo:rerun-if-changed=../../crates/jackdaniels-gpu/src/retired_shaders.rs");
    println!("cargo:rerun-if-changed={}", shaders_dir.display());

    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&shaders_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let shipped = match ext.to_ascii_lowercase().as_str() {
                "hlsl" => path.with_extension("dxil"),
                ext if ext != "dxil" && PACK_EXTENSIONS.contains(&ext) => path,
                _ => continue,
            };
            if let Some(name) = shipped.file_name().and_then(|n| n.to_str()) {
                names.push(name.to_ascii_lowercase());
            }
        }
    }
    // Retired sources may already be gone. Recognize their old files for
    // cleanup without requiring them in the current release pack.
    for stem in RETIRED {
        for ext in PACK_EXTENSIONS {
            names.push(format!("{stem}.{ext}"));
        }
    }
    names.sort();
    names.dedup();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut code = format!("pub(crate) const PACK_EXTENSIONS: &[&str] = &{PACK_EXTENSIONS:?};\n");
    code.push_str("pub(crate) const SHIPPED_SHADERS: &[&str] = &[\n");
    for name in &names {
        code.push_str(&format!("    {name:?},\n"));
    }
    code.push_str("];\n");
    code.push_str("pub(crate) const RELEASE_SHADERS: &[&str] = &[\n");
    for name in &names {
        if let Some((stem, _)) = name.rsplit_once('.') && !RETIRED.contains(&stem) {
            code.push_str(&format!("    {name:?},\n"));
        }
    }
    code.push_str("];\n");
    fs::write(out_dir.join("shipped_shaders.rs"), code).unwrap();
}

/// Loads every static import from System32 (`LOAD_LIBRARY_SEARCH_SYSTEM32`),
/// never from the launcher's folder, where game mods may have left their own
/// `winmm.dll` or `dxgi.dll`. Windows applies it before `main`, which limits
/// later loads itself (see src/platform/windows/dll_search.rs).
fn limit_imports_to_system32() {
    let target = |key: &str| env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bin=jackdaniels-launcher=/DEPENDENTLOADFLAG:0x800");
    }
}

fn emit_embedded_core() {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../bundled");
    let core = root.join("runner.exe").canonicalize().expect("Missing bundled core");
    let assets = root.join("assets.zip").canonicalize().expect("Missing bundled assets");
    println!("cargo:rerun-if-changed={}", core.display());
    println!("cargo:rerun-if-changed={}", assets.display());
    let code = format!("pub const CORE: &[u8] = include_bytes!({core:?});\npub const ASSETS: &[u8] = include_bytes!({assets:?});");
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("embedded_core.rs"), code).unwrap();
}

fn main() {
    emit_embedded_core();
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=icons/icon.png");
    // Release identity checked by scripts/build-release.ps1 (see apps/jackdaniels/build.rs).
    println!("cargo:rerun-if-env-changed=JACKDANIELS_BUILD_ID");
    let id = env::var("JACKDANIELS_BUILD_ID").ok().filter(|v| !v.is_empty());
    println!("cargo:rustc-env=MONPROJET_BUILD_ID={}", id.as_deref().unwrap_or("dev"));
    println!("cargo:rerun-if-env-changed=JACKDANIELS_SOURCE_COMMIT");
    let commit = env::var("JACKDANIELS_SOURCE_COMMIT").unwrap_or_else(|_| "dev".into());
    println!("cargo:rustc-env=MONPROJET_SOURCE_COMMIT={commit}");
    emit_shipped_shaders();
    limit_imports_to_system32();
    tauri_build::build();
}
