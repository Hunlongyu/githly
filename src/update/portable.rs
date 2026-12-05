use super::{Available, copy_verified};
use crate::i18n::{Locale, LocalizedText};
use anyhow::{Context, Result};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_READ, KEY_WOW64_64KEY},
};

pub(super) fn is_installed(exe: &Path) -> Result<bool> {
    // Inno Setup records this for existing installations, including custom /DIR paths.
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{EA4B331C-38DE-4F1B-97DE-3BB671F82434}_is1";
    let key = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(KEY, KEY_READ | KEY_WOW64_64KEY)
    {
        Ok(key) => key,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.into()),
    };
    let location: String = key.get_value("InstallLocation")?;
    let installed = PathBuf::from(location).join("Githly.exe");
    match installed.canonicalize() {
        Ok(path) => Ok(path == exe.canonicalize()?),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

pub(super) fn apply(download: &Path, offer: &Available) -> Result<PathBuf> {
    let exe = std::env::current_exe()?.canonicalize()?;
    let directory = exe
        .parent()
        .with_context(|| LocalizedText::new(Locale::invalid_installer_url))?;

    // Use sibling files: Windows may keep the old image locked until exit.
    let mut output = tempfile::Builder::new()
        .prefix(".githly-update-")
        .tempfile_in(directory)?;
    copy_verified(&mut File::open(download)?, output.as_file_mut(), offer)?;
    output.as_file().sync_all()?;
    let next = output.into_temp_path();

    let mut old = tempfile::Builder::new()
        .prefix(".githly-previous-")
        .suffix(".exe")
        .tempfile_in(directory)?
        .into_temp_path();
    fs::rename(&exe, &old)?;
    // From here the backup must survive until rollback or deferred deletion.
    old.disable_cleanup(true);
    if let Err(error) = next.persist(&exe) {
        fs::rename(&old, &exe).with_context(|| old.display().to_string())?;
        return Err(error.into());
    }
    // Windows can rename a running image, but only releases it after exit.
    let _ = self_replace::self_delete_at(&old);
    Ok(exe)
}

/// Inno can still have the downloaded executable mapped when it closes Githly.
pub(super) fn clean_downloads(directory: &Path) {
    use std::os::windows::fs::MetadataExt;

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(download_pid) else {
            continue;
        };
        let ordinary_file = entry.metadata().is_ok_and(|metadata| {
            metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
        });
        if ordinary_file && process_exited(pid) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn download_pid(name: &str) -> Option<u32> {
    let (pid, random) = name
        .strip_prefix("Githly-update-")?
        .strip_suffix(".exe")?
        .split_once('-')?;
    if pid.starts_with('0')
        || !pid.bytes().all(|b| b.is_ascii_digit())
        || random.len() != 6
        || !random.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return None;
    }
    pid.parse().ok()
}

fn process_exited(pid: u32) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };

    // SAFETY: this requests only the right to wait; a non-null handle is ours.
    let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if raw.is_null() {
        return io::Error::last_os_error().raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32);
    }
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    // A signaled process has exited. Timeouts, access errors and other failures keep the file.
    unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) == WAIT_OBJECT_0 }
}

#[cfg(test)]
mod download_cleanup_tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn cleans_only_regular_downloads_of_exited_processes() {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let exited = child.id();
        assert!(child.wait().unwrap().success());
        let cache = tempfile::tempdir().unwrap();
        let stale = cache
            .path()
            .join(format!("Githly-update-{exited}-a1B2c3.exe"));
        fs::write(&stale, []).unwrap();
        let others = [
            format!("Githly-update-{}-a1B2c3.exe", std::process::id()),
            format!("Githly-update-{exited}-a1B2c3.exe.bak"),
            format!("Githly-update-{exited}-xyz.exe"),
            format!("Githly-update-{exited}-a1B_c3.exe"),
            format!("Githly-update-0{exited}-a1B2c3.exe"),
            "Githly-update-a1B2c3.exe".into(),
        ];
        for name in &others {
            fs::write(cache.path().join(name), []).unwrap();
        }
        let directory = cache
            .path()
            .join(format!("Githly-update-{exited}-AbCdEf.exe"));
        fs::create_dir(&directory).unwrap();

        clean_downloads(cache.path());

        assert!(!stale.exists());
        assert!(directory.is_dir());
        assert!(others.iter().all(|name| cache.path().join(name).is_file()));
    }
}
