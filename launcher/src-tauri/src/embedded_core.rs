use std::{fs, io::Write, path::{Path, PathBuf}};
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};

mod payload {
    include!(concat!(env!("OUT_DIR"), "/embedded_core.rs"));
}

// Keep the bundled runner in a versioned runtime directory so its dependencies
// can be installed next to it without requiring a second download by the user.
pub fn install(base: &Path) -> Result<Option<PathBuf>> {
    if !cfg!(windows) || payload::CORE.is_empty() {
        return Ok(None);
    }
    let mut hash = Sha256::new();
    hash.update(payload::CORE);
    hash.update(payload::ASSETS);
    let digest = hash.finalize();
    let version: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    let dir = base.join("runtime").join(version);
    let core = dir.join("JACK'DANIELS-core.exe");
    fs::create_dir_all(&dir).context("Creating the runtime folder")?;
    if !payload::ASSETS.is_empty() {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(payload::ASSETS))?;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index)?;
            let Some(name) = entry.enclosed_name() else { continue };
            let target = dir.join(name);
            if entry.is_dir() {
                fs::create_dir_all(target)?;
                continue;
            }
            if target.is_file() { continue; }
            if let Some(parent) = target.parent() { fs::create_dir_all(parent)?; }
            let mut file = tempfile::NamedTempFile::new_in(target.parent().unwrap_or(&dir))?;
            std::io::copy(&mut entry, &mut file)?;
            file.flush()?;
            file.persist(&target).map_err(|error| error.error)?;
        }
    }
    if fs::read(&core).is_ok_and(|bytes| bytes == payload::CORE) {
        return Ok(Some(core));
    }
    fs::create_dir_all(&dir).context("Creating the runtime folder")?;
    let mut staged = tempfile::NamedTempFile::new_in(&dir)?;
    staged.write_all(payload::CORE)?;
    staged.flush()?;
    staged.persist(&core).map_err(|error| error.error).context("Writing the bundled core")?;
    Ok(Some(core))
}
