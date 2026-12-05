use super::*;
use serde_json::{Value, json};
use std::{cell::RefCell, collections::VecDeque, fs};

const NEXT: &str = "99.0.0";
const FEED: &str = "https://github.com/Hunlongyu/githly/releases/latest/download/latest.json";

struct Replies(RefCell<VecDeque<(String, u32, Vec<u8>)>>);

impl Replies {
    fn one(url: &str, body: &[u8]) -> Self {
        Self(RefCell::new([(url.to_owned(), 200, body.to_vec())].into()))
    }
}

impl Fetch for Replies {
    fn get(&self, url: &str, output: &mut dyn Write, _limit: u64) -> anyhow::Result<u32> {
        let (expected, status, body) = self.0.borrow_mut().pop_front().expect("extra request");
        assert_eq!(url, expected);
        for chunk in body.chunks(4096) {
            output.write_all(chunk)?;
        }
        Ok(status)
    }
}

fn asset(mode: Distribution, version: &str, body: &[u8]) -> Value {
    json!({
        "url": mode.asset_url(version),
        "sha256": nsh_updater::sha256(body),
        "size": body.len(),
    })
}

fn manifest(mode: Distribution, version: &str, body: &[u8]) -> Value {
    json!({
        "id": crate::APP_ID,
        "version": version,
        "notes": "Release notes",
        "platforms": { (mode.platform_key()): asset(mode, version, body) },
    })
}

fn check_manifest(data: &Value, mode: Distribution) -> anyhow::Result<Option<Available>> {
    let fetch = Replies::one(FEED, &serde_json::to_vec(data)?);
    check_with(&fetch, mode)
}

fn offer(mode: Distribution, body: &[u8]) -> Available {
    check_manifest(&manifest(mode, NEXT, body), mode)
        .unwrap()
        .unwrap()
}

#[test]
fn current_or_older_releases_and_missing_platform_offer_no_update() {
    let mode = Distribution::Native;
    for version in [env!("CARGO_PKG_VERSION"), "0.0.0"] {
        assert!(
            check_manifest(&manifest(mode, version, b"old"), mode)
                .unwrap()
                .is_none()
        );
    }
    let mut data = manifest(mode, NEXT, b"foreign asset");
    data["platforms"] = json!({"unknown-platform": asset(mode, NEXT, b"foreign asset")});
    assert!(check_manifest(&data, mode).unwrap().is_none());
}

#[test]
fn unpublished_nsh_feed_reports_its_own_error_in_both_languages() {
    let fetch = Replies(RefCell::new([(FEED.into(), 404, vec![])].into()));
    let error = check_with(&fetch, Distribution::Native).unwrap_err();
    let message = error.downcast_ref::<LocalizedText>().unwrap();
    for locale in [Locale::Chinese, Locale::English] {
        assert_eq!(message.get(locale), locale.missing_update_manifest());
    }
}

#[test]
fn offers_only_stable_versions_with_a_verified_official_asset() {
    let mode = Distribution::Native;
    assert!(check_manifest(&manifest(mode, "99.0.0-beta.1", b"asset"), mode).is_err());

    for (field, value) in [
        ("url", json!("https://example.org/update.exe")),
        ("sha256", Value::Null),
        ("sha256", json!("invalid")),
        ("size", Value::Null),
        ("size", json!(0)),
        ("size", json!(MAX_INSTALLER + 1)),
    ] {
        let mut data = manifest(mode, NEXT, b"asset");
        data["platforms"][mode.platform_key()][field] = value;
        assert!(check_manifest(&data, mode).is_err(), "{field}");
    }
}

#[cfg(any(windows, target_os = "linux"))]
#[test]
fn native_and_portable_pick_their_own_release_asset() {
    let native = Distribution::Native;
    let portable = Distribution::Portable;
    let mut data = manifest(native, NEXT, b"installer");
    data["platforms"][portable.platform_key()] = asset(portable, NEXT, b"portable");
    for (mode, body) in [(native, &b"installer"[..]), (portable, &b"portable"[..])] {
        let result = check_manifest(&data, mode).unwrap().unwrap();
        assert_eq!(result.url, mode.asset_url(NEXT));
        assert_eq!(result.sha256, Some(nsh_updater::sha256(body)));
        assert_eq!(result.size, Some(body.len() as u64));
        assert_eq!(result.notes.as_deref(), Some("Release notes"));
    }
    data["platforms"][portable.platform_key()] = asset(native, NEXT, b"installer");
    assert!(check_manifest(&data, portable).is_err());
    #[cfg(all(windows, target_arch = "x86_64"))]
    {
        assert_eq!(portable.platform_key(), "windows-x86_64");
        assert_eq!(native.platform_key(), "windows-x86_64-inno");
        assert!(portable.asset_url(NEXT).ends_with("-windows-x64.exe"));
        assert!(native.asset_url(NEXT).ends_with("-windows-x64-setup.exe"));
    }
}

#[test]
fn download_retries_mirrors_with_verified_bytes_and_cleans_up() {
    let directory = tempfile::tempdir().unwrap();
    let body = b"expected";
    let available = offer(Distribution::current().unwrap(), body);
    let direct = &available.url;
    let fetch = Replies(RefCell::new(
        [
            (direct.clone(), 503, vec![]),
            (format!("{}{direct}", MIRRORS[0]), 200, b"tampered".to_vec()),
            (format!("{}{direct}", MIRRORS[1]), 200, body.to_vec()),
        ]
        .into(),
    ));
    let received = AtomicU64::new(500);
    let path = download_with(&fetch, &available, directory.path(), &received).unwrap();
    assert_eq!(fs::read(&path).unwrap(), body);
    assert_eq!(received.load(Ordering::Relaxed), body.len() as u64);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    drop(path);
    assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
}

#[test]
fn truncated_oversized_and_equal_length_tampered_replies_leave_no_file() {
    let directory = tempfile::tempdir().unwrap();
    let available = offer(Distribution::current().unwrap(), b"expected");
    let direct = &available.url;
    for body in [b"short".as_slice(), b"much too long", b"tampered"] {
        let replies = std::iter::once(&"")
            .chain(MIRRORS)
            .map(|prefix| (format!("{prefix}{direct}"), 200, body.to_vec()))
            .collect();
        let fetch = Replies(RefCell::new(replies));
        assert!(download_with(&fetch, &available, directory.path(), &AtomicU64::new(0)).is_err());
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 0);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn appimage_replacement_preserves_permissions_and_rejects_tampered_download() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let image = dir.path().join("My Githly.AppImage");
    let download = dir.path().join("update");
    let available = offer(Distribution::Portable, b"new");
    fs::write(&image, b"old").unwrap();
    fs::set_permissions(&image, fs::Permissions::from_mode(0o750)).unwrap();
    fs::write(&download, b"bad").unwrap();
    assert!(appimage::replace(&image, &download, &available).is_err());
    assert_eq!(fs::read(&image).unwrap(), b"old");
    fs::write(&download, b"new").unwrap();
    appimage::replace(&image, &download, &available).unwrap();
    assert_eq!(fs::read(&image).unwrap(), b"new");
    assert_eq!(
        fs::metadata(&image).unwrap().permissions().mode() & 0o777,
        0o750
    );
}

#[cfg(windows)]
#[test]
fn portable_upgrade_replaces_only_the_running_renamed_executable() {
    use std::{
        process::Command,
        time::{Duration, Instant},
    };

    const CACHE: &str = "GITHLY_TEST_PORTABLE_UPDATE_CACHE";
    const NAME: &str = "My portable Githly.exe";
    let system_program = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("whoami.exe");
    let body = fs::read(&system_program).unwrap();
    if let Some(cache) = std::env::var_os(CACHE) {
        let cache = PathBuf::from(cache);
        let exe = cache.parent().unwrap().join(NAME).canonicalize().unwrap();
        assert_eq!(
            exe,
            std::env::current_exe().unwrap().canonicalize().unwrap()
        );
        assert_eq!(Distribution::current().unwrap(), Distribution::Portable);
        let available = offer(Distribution::Portable, &body);
        let running_digest = nsh_updater::sha256(&fs::read(&exe).unwrap());
        let download = || {
            download_with(
                &Replies::one(&available.url, &body),
                &available,
                &cache,
                &AtomicU64::new(0),
            )
            .unwrap()
        };
        let wrong = download();
        let mut replaced = body.clone();
        *replaced.last_mut().unwrap() ^= 1;
        fs::write(&wrong, replaced).unwrap();
        assert!(install(&wrong, &available).is_err());
        assert_eq!(
            nsh_updater::sha256(&fs::read(&exe).unwrap()),
            running_digest
        );
        drop(wrong);
        let right = download();
        let InstallOutcome::Restart(restart) = install(&right, &available).unwrap() else {
            panic!("a portable update must restart the replacement");
        };
        assert_eq!(restart.canonicalize().unwrap(), exe);
        return;
    }

    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("download cache");
    let exe = dir.path().join(NAME);
    fs::create_dir(&cache).unwrap();
    fs::copy(std::env::current_exe().unwrap(), &exe).unwrap();
    let config = dir.path().join("config.json");
    let uninstaller = dir.path().join("unins000.exe");
    let other_copy = dir.path().join("Githly.exe");
    fs::write(&config, br#"{"keep":true}"#).unwrap();
    fs::write(&uninstaller, b"unrelated application").unwrap();
    fs::write(&other_copy, b"other release").unwrap();
    let status = Command::new(&exe)
        .args([
            "--exact",
            "update::tests::portable_upgrade_replaces_only_the_running_renamed_executable",
        ])
        .env(CACHE, &cache)
        // A portable EXE may live on a different volume from the system temp dir.
        .env("TMP", dir.path().join("unavailable-temp"))
        .env("TEMP", dir.path().join("unavailable-temp"))
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fs::read(&exe).unwrap(), body);
    let reference = Command::new(system_program).output().unwrap();
    let relaunched = Command::new(&exe).output().unwrap();
    assert!(reference.status.success() && relaunched.status.success());
    assert_eq!(relaunched.stdout, reference.stdout);
    assert_eq!(fs::read(config).unwrap(), br#"{"keep":true}"#);
    assert_eq!(fs::read(uninstaller).unwrap(), b"unrelated application");
    assert_eq!(fs::read(other_copy).unwrap(), b"other release");
    assert_eq!(fs::read_dir(&cache).unwrap().count(), 0);
    let deadline = Instant::now() + Duration::from_secs(10);
    while fs::read_dir(dir.path()).unwrap().count() != 5 {
        assert!(Instant::now() < deadline, "update left temporary entries");
        std::thread::sleep(Duration::from_millis(50));
    }
}
