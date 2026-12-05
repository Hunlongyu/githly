use super::{Available, copy_verified};
use crate::i18n::{Locale, LocalizedText};
use anyhow::{Context, Result};
use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

pub(super) fn current_path() -> Result<Option<PathBuf>> {
    let Some(dir) = std::env::var_os("APPDIR") else {
        return Ok(None);
    };
    // A terminal packaged as an AppImage can pass its environment to native Githly.
    let bundled = Path::new(&dir).join("usr/bin/githly");
    if bundled.canonicalize().ok().as_ref() != Some(&std::env::current_exe()?) {
        return Ok(None);
    }
    let image = std::env::var_os("APPIMAGE")
        .with_context(|| LocalizedText::new(Locale::invalid_installer_url))?;
    Ok(Some(Path::new(&image).canonicalize()?))
}

pub(super) fn replace(image: &Path, download: &Path, offer: &Available) -> Result<()> {
    let directory = image
        .parent()
        .with_context(|| LocalizedText::new(Locale::invalid_installer_url))?;
    let mode = fs::metadata(image)?.permissions().mode() & 0o777;
    let mut staged = tempfile::NamedTempFile::new_in(directory)?;
    let file = staged.as_file_mut();
    copy_verified(&mut File::open(download)?, file, offer)?;
    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.sync_all()?;
    staged.persist(image)?;
    Ok(())
}
