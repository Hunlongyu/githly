use super::{Ui, worker};
use crate::i18n::{Locale, LocalizedText};
use crate::native::title_bar::{Icon, icon};
use crate::update::{self, Available};
use nsh_base::{button, progress, theme};
use nsh_core::{element::desktop, prelude::*};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tempfile::TempPath;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Activity {
    #[default]
    Idle,
    Checking,
    Downloading,
    Installing,
}

#[derive(Default, Clone)]
struct State {
    activity: Activity,
    available: Option<Available>,
    installer: Option<Arc<TempPath>>,
    check_message: Option<LocalizedText>,
    message: Option<LocalizedText>,
}

impl State {
    fn finish_check(&mut self, result: anyhow::Result<Option<Available>>) {
        self.activity = Activity::Idle;
        let available = match result {
            Ok(available) => available,
            Err(error) => {
                self.check_message =
                    Some(LocalizedText::with_error(error, |l, e| l.check_failed(e)));
                return;
            }
        };
        if !matches!((&self.available, &available), (Some(old), Some(new))
            if old.version == new.version && old.url == new.url
                && old.sha256 == new.sha256 && old.size == new.size)
        {
            self.installer = None;
            self.message = None;
        }
        self.check_message = available
            .is_none()
            .then(|| LocalizedText::new(Locale::up_to_date));
        self.available = available;
    }

    fn finish_install(&mut self, result: anyhow::Result<LocalizedText>) {
        self.activity = Activity::Idle;
        self.message = Some(match result {
            Ok(message) => message,
            Err(error) => {
                self.installer = None;
                LocalizedText::with_error(error, |locale, e| locale.install_failed(e))
            }
        });
    }
}

#[derive(Clone, Copy)]
pub(super) struct Updates {
    owner: Owner,
    state: Signal<State>,
    received: Signal<u64>,
}

impl Updates {
    pub(super) fn new() -> Self {
        Self {
            owner: Owner::current(),
            state: signal_with(State::default(), SignalEquals::Never),
            received: signal(0),
        }
    }

    pub(super) fn available_version(self) -> Option<String> {
        self.state
            .with(|state| state.available.as_ref().map(|a| a.version.clone()))
    }

    pub(super) fn check(self) {
        if self.state.with_untracked(|s| s.activity != Activity::Idle) {
            return;
        }
        self.state.update(|state| {
            state.activity = Activity::Checking;
            state.check_message = None;
        });
        self.owner.run(move || {
            worker(async { update::check() }, move |result| {
                self.state.update(|s| s.finish_check(result))
            })
        });
    }

    fn download(self) {
        let state = self.state.get_untracked();
        let Some(available) = state.available.filter(|_| state.activity == Activity::Idle) else {
            return;
        };
        self.state.update(|s| {
            s.activity = Activity::Downloading;
            s.message = Some(LocalizedText::new(Locale::downloading));
        });
        self.received.set(0);
        self.owner.run(move || {
            let counter = Arc::new(AtomicU64::new(0));
            let read = counter.clone();
            let poll = set_interval(Duration::from_millis(125), move || {
                self.received.set(read.load(Ordering::Relaxed));
            });
            worker(
                async move { update::download(&available, &counter) },
                move |result| {
                    poll.cancel();
                    self.state.update(|s| {
                        s.activity = Activity::Idle;
                        s.message = Some(match result {
                            Ok(path) => {
                                s.installer = Some(Arc::new(path));
                                LocalizedText::new(Locale::download_verified)
                            }
                            Err(error) => {
                                LocalizedText::with_error(error, |l, e| l.download_failed(e))
                            }
                        });
                    });
                },
            );
        });
    }

    fn install(self) {
        let state = self.state.get_untracked();
        let (Some(available), Some(path), Activity::Idle) =
            (state.available, state.installer, state.activity)
        else {
            return;
        };
        self.state.update(|s| {
            s.activity = Activity::Installing;
            s.message = Some(LocalizedText::new(Locale::opening_installer));
        });
        #[cfg(windows)]
        nsh_core::restart::remember_program();
        self.owner.run(move || {
            worker(
                async move { update::install(&path, &available) },
                move |result| {
                    let result = result.and_then(|outcome| match outcome {
                        update::InstallOutcome::Restart(path) => {
                            restart_at(&path)?;
                            Ok(LocalizedText::new(Locale::restarting))
                        }
                        #[cfg(windows)]
                        update::InstallOutcome::InstallerStarted => {
                            Ok(LocalizedText::new(Locale::installer_opened))
                        }
                    });
                    self.state.update(|s| s.finish_install(result));
                },
            )
        });
    }

    pub(super) fn check_button(self, ui: Ui, locale: Locale) -> impl IntoElement {
        dynamic(move || {
            let version = self.available_version();
            let available = version.is_some();
            let activity = self.state.with(|s| s.activity);
            let label = match version {
                Some(version) => locale.view_update(&version),
                None if activity == Activity::Checking => locale.checking_updates().into(),
                None => locale.check_updates().into(),
            };
            button()
                .test_id("check-update")
                .accessibility_label(label.clone())
                .disabled(!available && activity != Activity::Idle)
                .flex_row()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .px(px(10.))
                .h(px(28.))
                .rounded(px(4.))
                .border_1()
                .border_color(move || theme().border)
                .bg(move || theme().card)
                .hover(|s| s.bg(theme().accent))
                .disabled_style(|s| s.opacity(0.55))
                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                .child(icon(
                    if available {
                        Icon::Update
                    } else {
                        Icon::RefreshCw
                    },
                    15.,
                ))
                .child(text(label).text_size(px(13.)).truncate())
                .on_press(move || {
                    if available {
                        ui.settings.show_update()
                    } else {
                        self.check()
                    }
                })
        })
    }

    pub(super) fn check_message(self) -> impl IntoElement {
        when(
            move || self.state.with(|s| s.check_message.is_some()),
            move || {
                text(move || {
                    self.state
                        .with(|s| s.check_message.as_ref().map(ToString::to_string))
                        .unwrap_or_default()
                })
                .text_size(px(12.))
                .text_color(move || theme().muted_foreground)
            },
        )
    }

    pub(super) fn release(self, locale: Locale) -> impl IntoElement {
        let Some(available) = self.state.with_untracked(|s| s.available.clone()) else {
            return text(locale.notes_unavailable()).into_element();
        };
        let total = available.size.filter(|size| *size > 0);
        let notes = release_notes(available.notes.as_deref().unwrap_or_default(), locale);
        let notes_url = format!(
            "{}/releases/tag/v{}",
            env!("CARGO_PKG_REPOSITORY"),
            available.version
        );
        view()
            .gap(px(12.))
            .child(
                view()
                    .test_id("release-notes-body")
                    .selectable(true)
                    .child(text(notes).select_text()),
            )
            .child(
                nsh_base::link()
                    .href(notes_url)
                    .self_start()
                    .accessibility_label(locale.release_notes())
                    .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                    .child(text(locale.release_notes()).underline()),
            )
            .child(when(
                move || self.state.with(|s| s.activity == Activity::Downloading),
                move || {
                    progress()
                        .test_id("update-progress")
                        .gap(px(8.))
                        .text_size(px(12.))
                        .track_style(|s| s.h(px(8.)).rounded_full().bg(theme().muted))
                        .indicator_style(|s| s.h(px(8.)).rounded_full().bg(theme().chart_2))
                        .accessibility_label(locale.download_update())
                        .indeterminate(total.is_none())
                        .value(move || {
                            total
                                .map_or(0., |n| 100. * self.received.get().min(n) as f32 / n as f32)
                        })
                        .child(text(move || {
                            let bytes = self.received.get();
                            let mib = bytes as f64 / 1048576.;
                            match total {
                                Some(n) => format!(
                                    "{}% · {mib:.1} / {:.1} MiB",
                                    u128::from(bytes.min(n)) * 100 / u128::from(n),
                                    n as f64 / 1048576.
                                ),
                                None => format!("{mib:.1} MiB"),
                            }
                        }))
                },
            ))
            .child(when(
                move || self.state.with(|s| s.message.is_some()),
                move || {
                    text(move || {
                        self.state
                            .with(|s| s.message.as_ref().map(ToString::to_string))
                            .unwrap_or_default()
                    })
                    .text_size(px(12.))
                    .text_color(move || theme().muted_foreground)
                },
            ))
            .child(dynamic(move || {
                let (verified, busy) = self
                    .state
                    .with(|s| (s.installer.is_some(), s.activity != Activity::Idle));
                button()
                    .test_id(if verified {
                        "install-update"
                    } else {
                        "download-update"
                    })
                    .disabled(busy)
                    .self_end()
                    .h(px(28.))
                    .items_center()
                    .justify_center()
                    .px(px(12.))
                    .rounded(px(4.))
                    .bg(move || theme().primary)
                    .hover(|s| s.bg(theme().primary.opacity(0.9)))
                    .disabled_style(|s| s.opacity(0.55))
                    .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                    .child(
                        text(if verified {
                            locale.install_update()
                        } else {
                            locale.download_update()
                        })
                        .text_size(px(13.))
                        .text_color(move || theme().primary_foreground),
                    )
                    .on_press(move || {
                        if verified {
                            self.install()
                        } else {
                            self.download()
                        }
                    })
            }))
            .into_element()
    }
}

fn release_notes(notes: &str, locale: Locale) -> String {
    let normalized = notes.replace("\r\n", "\n");
    let body = normalized
        .split("\n## 下载")
        .next()
        .unwrap_or_default()
        .trim();
    if body.is_empty() {
        return locale.notes_unavailable().into();
    }
    match body.split_once("\n**English**\n") {
        Some((zh, en)) if !zh.trim().is_empty() && !en.trim().is_empty() => match locale {
            Locale::Chinese => zh.trim(),
            Locale::English => en.trim(),
        },
        _ => body,
    }
    .to_owned()
}

// The portable updater replaces the original Windows executable in place.
#[cfg(windows)]
fn restart_at(path: &Path) -> std::io::Result<()> {
    std::fs::metadata(path)?;
    desktop::restart();
    Ok(())
}

// An AppImage's running executable is inside a temporary mount, and an
// updated macOS bundle can move to Applications. Launch the installed path
// after this process releases the single-instance lock.
#[cfg(unix)]
fn restart_at(path: &Path) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    std::fs::metadata(path)?;
    let mut launch = Command::new("/bin/sh");
    launch
        .arg("-c")
        .arg("while kill -0 \"$0\" 2>/dev/null; do sleep 0.1; done; exec \"$@\"")
        .arg(std::process::id().to_string());
    #[cfg(target_os = "macos")]
    launch.args(["/usr/bin/open", "-n"]).arg(path).arg("--args");
    #[cfg(target_os = "linux")]
    launch.arg(path);
    launch
        .args(std::env::args_os().skip(1))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    desktop::quit();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_bilingual_release_notes_and_preserves_single_language() {
        let notes = "- 修复搜索\r\n\r\n**English**\r\n\r\n- Fix search\r\n## 下载\r\n链接";
        assert_eq!(release_notes(notes, Locale::Chinese), "- 修复搜索");
        assert_eq!(release_notes(notes, Locale::English), "- Fix search");
        assert_eq!(
            release_notes("One language", Locale::Chinese),
            "One language"
        );
    }

    fn release_fixture() -> Available {
        let mut update = Available::default();
        update.version = "1.2.3".into();
        update.notes = Some("Release in English".into());
        update.url = "https://example.com/githly.exe".into();
        update.sha256 = Some("a".repeat(64));
        update.size = Some(1_048_576);
        update
    }

    fn verified_package() -> Arc<TempPath> {
        Arc::new(tempfile::NamedTempFile::new().unwrap().into_temp_path())
    }

    #[test]
    fn rechecking_reuses_the_verified_file_only_for_the_same_asset() {
        let available = release_fixture();
        let mut state = State::default();
        state.finish_check(Ok(Some(available.clone())));
        let package = verified_package();
        let path = package.to_path_buf();
        state.installer = Some(package);
        state.finish_check(Err(anyhow::anyhow!("offline")));
        assert!(state.installer.is_some() && path.exists());
        state.finish_check(Ok(Some(available.clone())));
        assert!(state.installer.is_some() && path.exists());
        for change in [
            (|u: &mut Available| u.sha256 = Some("b".repeat(64))) as fn(&mut Available),
            |u| u.url.push_str("?new"),
            |u| u.size = None,
            |u| u.version = "2.0.0".into(),
        ] {
            let mut other = available.clone();
            change(&mut other);
            state.finish_check(Ok(Some(other)));
            assert!(state.installer.is_none());
            state.finish_check(Ok(Some(available.clone())));
            state.installer = Some(verified_package());
        }
        assert!(!path.exists());
        state.finish_check(Ok(None));
        assert!(state.available.is_none());
        assert!(state.installer.is_none());
    }

    #[component]
    fn UpdateWindow() -> impl IntoElement {
        let updates = Updates::new();
        updates
            .state
            .update(|s| s.finish_check(Ok(Some(release_fixture()))));
        view()
            .flex_1()
            .child(updates.release(Locale::English))
            .child(super::super::action("Receive half", move || {
                updates.state.update(|s| s.activity = Activity::Downloading);
                updates.received.set(524_288);
            }))
            .child(super::super::action("Finish verification", move || {
                updates.state.update(|s| {
                    s.activity = Activity::Idle;
                    s.installer = Some(verified_package());
                });
            }))
            .child(super::super::action("Fail installation", move || {
                updates
                    .state
                    .update(|s| s.finish_install(Err(anyhow::anyhow!("test: checksum mismatch"))));
            }))
    }

    #[test]
    fn release_actions_follow_download_progress_and_verification() {
        let mut config =
            nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<UpdateWindow>());
        config.viewport = size(px(900.), px(640.));
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("text:Release in English").unwrap();
        app.wait_for("id:download-update").unwrap();
        assert!(!app.shows("Install update…"));
        app.press("text:Receive half").unwrap();
        app.wait_for("role:progressbar[Download update]").unwrap();
        app.wait_for("text:50% · 0.5 / 1.0 MiB").unwrap();
        app.press("text:Finish verification").unwrap();
        app.wait_for("id:install-update").unwrap();
        app.wait_for_gone("id:update-progress", Duration::from_secs(2))
            .unwrap();
        app.press("text:Fail installation").unwrap();
        app.wait_for("id:download-update").unwrap();
        app.wait_until("installation error", Duration::from_secs(2), |screen| {
            screen
                .texts()
                .iter()
                .any(|msg| msg.contains("test: checksum mismatch"))
        })
        .unwrap();
    }

    #[component]
    fn UnknownSizeWindow() -> impl IntoElement {
        let updates = Updates::new();
        let mut available = release_fixture();
        available.size = None;
        available.notes = None;
        updates.state.update(|s| {
            s.finish_check(Ok(Some(available)));
            s.activity = Activity::Downloading;
        });
        updates.received.set(786_432);
        updates.release(Locale::English)
    }

    #[test]
    fn unknown_size_reports_bytes_and_empty_notes_have_a_fallback() {
        let config =
            nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<UnknownSizeWindow>());
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&format!("text:{}", Locale::English.notes_unavailable()))
            .unwrap();
        app.wait_for("role:progressbar[Download update]").unwrap();
        app.wait_for("text:0.8 MiB").unwrap();
    }
}
