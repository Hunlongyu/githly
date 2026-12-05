//! NSH handles release selection and streaming verification. The platform installer
//! applies the verified asset to the appropriate Githly distribution.
use crate::i18n::{Locale, LocalizedText};
use anyhow::{Context, Result, ensure};
pub use nsh_updater::Available;
use nsh_updater::{Config, Download};
use std::{
    fs::File,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(target_os = "linux")]
mod appimage;
#[cfg(windows)]
mod http;
#[cfg(unix)]
#[path = "update/unix_http.rs"]
mod http;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod portable;
#[cfg(test)]
mod tests;

const RELEASES: &str = "https://github.com/Hunlongyu/githly/releases";
const MAX_INSTALLER: u64 = 256 * 1024 * 1024;
const MIRRORS: &[&str] = &["https://gh-proxy.org/", "https://ghfast.top/"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Distribution {
    Native,
    #[cfg(any(windows, target_os = "linux"))]
    Portable,
}

impl Distribution {
    fn current() -> Result<Self> {
        #[cfg(windows)]
        if !portable::is_installed(&std::env::current_exe()?)? {
            return Ok(Self::Portable);
        }
        #[cfg(target_os = "linux")]
        if appimage::current_path()?.is_some() {
            return Ok(Self::Portable);
        }
        Ok(Self::Native)
    }

    fn platform_key(self) -> String {
        let platform = nsh_updater::platform();
        #[cfg(windows)]
        if self == Self::Native {
            return format!("{platform}-inno");
        }
        #[cfg(target_os = "linux")]
        if self == Self::Portable {
            return format!("{platform}-appimage");
        }
        platform
    }

    fn asset_url(self, version: &str) -> String {
        let arch = match std::env::consts::ARCH {
            "x86_64" => "x64",
            "aarch64" => "arm64",
            other => other,
        };
        #[cfg(windows)]
        let suffix = if self == Self::Portable {
            ".exe"
        } else {
            "-setup.exe"
        };
        #[cfg(target_os = "linux")]
        let suffix = if self == Self::Portable {
            ".AppImage"
        } else {
            ".deb"
        };
        #[cfg(target_os = "macos")]
        let suffix = ".dmg";
        let os = std::env::consts::OS;
        format!("{RELEASES}/download/v{version}/Githly-{version}-{os}-{arch}{suffix}")
    }
}

trait Fetch {
    fn get(&self, address: &str, output: &mut dyn Write, limit: u64) -> Result<u32>;
}

pub fn check() -> Result<Option<Available>> {
    #[cfg(windows)]
    {
        static CLEANUP: std::sync::Once = std::sync::Once::new();
        CLEANUP.call_once(|| {
            if let Ok(directory) = download_directory() {
                portable::clean_downloads(&directory);
            }
        });
    }
    check_with(&http::Http, Distribution::current()?)
}

fn check_with(fetch: &impl Fetch, distribution: Distribution) -> Result<Option<Available>> {
    let mut config = Config::default();
    config.id = crate::APP_ID.into();
    config.version = env!("CARGO_PKG_VERSION").into();
    config.github = Some("Hunlongyu/githly".into());
    config.validate()?;

    let mut manifest = Vec::new();
    let status = fetch.get(&config.manifest_url(), &mut manifest, 1024 * 1024)?;
    ensure!(
        status != 404,
        LocalizedText::new(Locale::missing_update_manifest)
    );
    ensure!(
        status == 200,
        LocalizedText::new(|l| l.source_unavailable(status))
    );
    let offer = config.check(&manifest, None, &distribution.platform_key())?;
    if let Some(offer) = &offer {
        validate(offer, distribution)?;
    }
    Ok(offer)
}

fn validate(offer: &Available, distribution: Distribution) -> Result<(&str, u64)> {
    let version = semver::Version::parse(&offer.version)?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty(),
        LocalizedText::new(Locale::stable_only)
    );
    ensure!(
        offer.url == distribution.asset_url(&offer.version),
        LocalizedText::new(Locale::invalid_installer_url)
    );
    integrity(offer)
}

fn integrity(offer: &Available) -> Result<(&str, u64)> {
    let hash = offer
        .sha256
        .as_deref()
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .with_context(|| LocalizedText::new(Locale::invalid_checksum))?;
    let size = offer
        .size
        .filter(|size| (1..=MAX_INSTALLER).contains(size))
        .with_context(|| LocalizedText::new(Locale::installer_too_large))?;
    Ok((hash, size))
}

struct VerifiedWriter<'a> {
    destination: &'a mut dyn Write,
    check: Download,
    received: Option<&'a AtomicU64>,
}

impl Write for VerifiedWriter<'_> {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        let total = self.check.update(chunk).map_err(io::Error::other)?;
        self.destination.write_all(chunk)?;
        if let Some(received) = self.received {
            received.store(total, Ordering::Relaxed);
        }
        Ok(chunk.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.destination.flush()
    }
}

fn download_directory() -> Result<PathBuf> {
    Ok(directories::BaseDirs::new()
        .with_context(|| LocalizedText::new(Locale::update_cache_dir))?
        .cache_dir()
        .join("githly")
        .join("updates"))
}

pub fn download(available: &Available, received: &AtomicU64) -> Result<tempfile::TempPath> {
    let directory = download_directory()?;
    std::fs::create_dir_all(&directory)?;
    download_with(&http::Http, available, &directory, received)
}

fn download_with(
    fetch: &impl Fetch,
    offer: &Available,
    directory: &Path,
    received: &AtomicU64,
) -> Result<tempfile::TempPath> {
    let (hash, size) = validate(offer, Distribution::current()?)?;
    let extension = Path::new(&offer.url)
        .extension()
        .and_then(|e| e.to_str())
        .expect("validated release asset extension");
    let mut error = anyhow::anyhow!(LocalizedText::new(Locale::installer_failed));
    for prefix in std::iter::once(&"").chain(MIRRORS) {
        received.store(0, Ordering::Relaxed);
        let result = (|| {
            let mut file = tempfile::Builder::new()
                .prefix(&format!("Githly-update-{}-", std::process::id()))
                .suffix(&format!(".{extension}"))
                .tempfile_in(directory)?;
            let mut writer = VerifiedWriter {
                destination: file.as_file_mut(),
                check: Download::new(hash, Some(size)),
                received: Some(received),
            };
            let status = fetch.get(&format!("{prefix}{}", offer.url), &mut writer, size)?;
            ensure!(
                status == 200,
                LocalizedText::new(|l| l.download_http(status))
            );
            writer.check.finish()?;
            file.as_file().sync_all()?;
            Ok(file.into_temp_path())
        })();
        match result {
            Ok(path) => return Ok(path),
            Err(failed) => error = failed,
        }
    }
    Err(error)
}

// Check the actual bytes being installed again, including during single-file staging.
fn copy_verified(source: &mut File, destination: &mut dyn Write, offer: &Available) -> Result<()> {
    let (hash, size) = integrity(offer)?;
    let mut writer = VerifiedWriter {
        destination,
        check: Download::new(hash, Some(size)),
        received: None,
    };
    io::copy(source, &mut writer)?;
    writer.check.finish()?;
    Ok(())
}

pub enum InstallOutcome {
    Restart(PathBuf),
    #[cfg(windows)]
    InstallerStarted,
}

pub fn install(path: &Path, available: &Available) -> Result<InstallOutcome> {
    let distribution = Distribution::current()?;
    validate(available, distribution)?;
    #[cfg(windows)]
    if distribution == Distribution::Portable {
        return portable::apply(path, available).map(InstallOutcome::Restart);
    }
    #[cfg(target_os = "linux")]
    if distribution == Distribution::Portable {
        let image = appimage::current_path()?
            .with_context(|| LocalizedText::new(Locale::invalid_installer_url))?;
        appimage::replace(&image, path, available)?;
        return Ok(InstallOutcome::Restart(image));
    }
    #[cfg(windows)]
    let mut source = {
        use std::os::windows::fs::OpenOptionsExt;
        // Hold the verified installer against writes/renames until CreateProcess opens it.
        File::options().read(true).share_mode(1).open(path)?
    };
    #[cfg(unix)]
    let mut source = File::open(path)?;
    copy_verified(&mut source, &mut io::sink(), available)?;
    #[cfg(target_os = "linux")]
    {
        // Wait for the package transaction, including the desktop authorization
        // prompt. Opening a .deb in a viewer does not confirm it was installed.
        let output = std::process::Command::new("/usr/bin/pkexec")
            .args(["/usr/bin/apt-get", "--yes", "--no-remove", "install"])
            .arg(path)
            .output()
            .with_context(|| LocalizedText::new(Locale::installer_launch_failed))?;
        ensure!(
            output.status.success(),
            "apt ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        let installed = std::process::Command::new("/usr/bin/dpkg-query")
            .args(["-W", "-f=${Status} ${Version}", "githly"])
            .output()?;
        ensure!(
            installed.status.success()
                && installed.stdout
                    == format!("install ok installed {}", available.version).as_bytes(),
            "dpkg did not confirm installation of Githly {}",
            available.version
        );
        Ok(InstallOutcome::Restart("/usr/bin/githly".into()))
    }
    #[cfg(target_os = "macos")]
    {
        macos::install(path, &available.version).map(InstallOutcome::Restart)
    }
    #[cfg(windows)]
    {
        let mut command = std::process::Command::new(path);
        // The normal installer keeps errors visible and uses Restart Manager to close
        // applications gracefully. No shell, forced termination, or silent overwrite.
        command.arg("/UPDATE").arg("/NORESTART");
        if let Some(directory) = std::env::current_exe()?.parent() {
            command.arg(format!("/DIR={}", directory.display()));
        }
        command
            .spawn()
            .with_context(|| LocalizedText::new(Locale::installer_launch_failed))?;
        Ok(InstallOutcome::InstallerStarted)
    }
}
