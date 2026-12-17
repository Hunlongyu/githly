use crate::config::{
    Appearance as Preference, Config, ConfigStore, ConfigWriter, MotionPreference,
};
use crate::git::Git;
use crate::i18n::{self, Locale, messages};
use futures_util::future::AbortHandle;
use nsh_base::{button, theme, toast};
use nsh_core::element::{self, FileDropEvent, SignalEquals, desktop};
use nsh_core::file_dialog::OpenDialog;
use nsh_core::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

mod detail;
mod settings;
mod title_bar;
mod workbench;

const SETTINGS_SHORTCUT: &str = "mod+,";

#[cfg(windows)]
pub(super) const TITLE_BAR_HEIGHT: f32 = title_bar::HEIGHT;

static LOGO: LazyLock<String> = LazyLock::new(|| {
    nsh_core::platform::clipboard::data_uri(
        "image/png",
        include_bytes!("../assets/branding/githly-256.png"),
    )
});

pub(super) fn appearance(preference: Preference) -> Appearance {
    match preference {
        Preference::System => Appearance::System,
        Preference::Light => Appearance::Light,
        Preference::Dark => Appearance::Dark,
    }
}

fn tr(zh: &str, en: &str) -> String {
    match messages() {
        Locale::Chinese => zh.to_owned(),
        Locale::English => en.to_owned(),
    }
}

fn action(label: impl Into<String>, f: impl Fn() + 'static) -> impl IntoElement {
    let label = label.into();
    button()
        .accessibility_label(label.clone())
        .on_press(f)
        .rounded_md()
        .border_1()
        .border_color(theme().border)
        .bg(theme().card)
        .px_3()
        .h(px(32.))
        .items_center()
        .justify_center()
        .hover(|s| s.bg(theme().accent))
        .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
        .text_sm()
        .text_color(theme().foreground)
        .child(label)
}

// A click can unmount its list row or dialog before a Git operation completes.
// Parent asynchronous work to the window. Its result can change the current view.
#[derive(Clone, Copy)]
struct WindowOwner(Owner);

// A window-owned read must also be cancelled when its owner is disposed.
#[derive(Default)]
struct ActiveRead(Option<AbortHandle>);

impl Drop for ActiveRead {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

fn worker<T: Send + 'static>(
    work: impl Future<Output = T> + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    let owner = use_context::<WindowOwner>().map_or_else(Owner::current, |root| root.0);
    owner.run(|| {
        spawn(async move {
            let result = blocking::unblock(move || futures_lite::future::block_on(work)).await;
            done(result);
        });
    });
}

#[derive(Clone, Copy)]
struct Ui {
    config: Signal<Config>,
    git: Resource<Git, String>,
    detail: detail::Detail,
    workbench: workbench::Workbench,
    settings: settings::Settings,
    writer: Stored<Option<ConfigWriter>>,
    detection: Signal<Option<GitRequest>>,
    pending_path: Stored<Option<PathBuf>>,
    message: Signal<Option<(AccessibilityRole, String)>>,
    owner: Owner,
}

#[derive(Clone)]
struct GitRequest {
    path: Option<PathBuf>,
    persist: bool,
}

impl Ui {
    fn notice(self, message: String) {
        self.message.set(Some((AccessibilityRole::Alert, message)));
    }

    fn clear_recent(self) {
        self.config.update(|c| c.recent_projects.clear());
        self.save();
        self.message.set(Some((
            AccessibilityRole::Status,
            messages().recent_cleared().to_owned(),
        )));
    }

    fn save(self) {
        self.writer.with(|writer| {
            if let Some(writer) = writer {
                writer.save(self.config.get_untracked());
            }
        });
    }

    fn remember(self, path: &Path) {
        self.config.update(|c| c.remember_project(path));
        self.save();
    }

    fn detect(self, path: Option<PathBuf>, persist: bool) {
        self.detection.set(Some(GitRequest { path, persist }));
    }

    fn finish_detection(self) {
        if let Some(error) = self.git.error() {
            self.notice(error);
            return;
        }
        let Some(git) = self.git.get() else { return };
        self.workbench.use_git(git);
        if let Some(request) = self.detection.get_untracked()
            && request.persist
        {
            self.config.update(|c| c.git_path = request.path);
            self.save();
        }
        if let Some(path) = self.pending_path.with(Option::take) {
            self.open_path(path);
        }
    }

    fn open_path(self, path: PathBuf) {
        if self.workbench.project_root().as_ref() == Some(&path) {
            self.workbench.cancel_open();
        } else if let Some(git) = untracked(|| self.git.get()) {
            self.workbench.open(self, git, path);
        } else {
            self.pending_path.replace(Some(path));
            if !untracked(|| self.git.loading()) {
                self.detect(self.config.with_untracked(|c| c.git_path.clone()), false);
            }
        }
    }

    fn choose_git(self) {
        self.pick(true);
    }

    fn pick(self, executable: bool) {
        self.owner.run(|| {
            spawn(async move {
                let dialog = if executable {
                    OpenDialog::files().title(messages().choose_git_exe())
                } else {
                    OpenDialog::folders().title(messages().open_project())
                };
                match element::pick_paths(dialog).await {
                    Ok(Some(paths)) => {
                        if let Some(path) = paths.into_iter().next() {
                            if executable {
                                self.detect(Some(path), true);
                            } else {
                                self.open_path(path);
                            }
                        }
                    }
                    Ok(None) => {}
                    Err(message) => self.notice(message),
                }
            });
        });
    }

    fn project_content(self) -> impl IntoElement {
        let project = computed(move || self.workbench.project_root());
        let recents = computed(move || self.config.with(|c| c.recent_projects.clone()));
        dynamic(move || {
            if project.get().is_some() {
                untracked(|| self.workbench.view(self).into_element())
            } else {
                recents.get();
                self.welcome().into_element()
            }
        })
    }

    fn welcome(self) -> impl IntoElement {
        use title_bar::{Icon, icon, toolbar_icon};

        let recent = self.config.with_untracked(|c| c.recent_projects.clone());
        let mut header = view()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(28.))
            .child(text(messages().recent_projects()).font_weight(FontWeight::SEMIBOLD));
        if !recent.is_empty() {
            header = header.child(toolbar_icon(
                messages().clear_recent(),
                Icon::ListX,
                move || self.clear_recent(),
            ));
        }
        let mut projects = view()
            .gap_2()
            .w(px(260.))
            .pl_6()
            .border_l_1()
            .border_color(move || theme().border)
            .child(header);
        for path in &recent {
            let target = path.clone();
            projects = projects.child(
                button()
                    .rounded_md()
                    .px_3()
                    .py_2()
                    .hover(|s| s.bg(theme().accent))
                    .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                    .on_press(move || self.open_path(target.clone()))
                    .child(
                        text(
                            path.file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                        )
                        .text_sm(),
                    )
                    .child(
                        text(path.display().to_string())
                            .text_xs()
                            .text_color(theme().muted_foreground),
                    ),
            );
        }
        if recent.is_empty() {
            projects = projects.child(
                text(messages().no_recent())
                    .text_sm()
                    .text_color(theme().muted_foreground),
            );
        }
        view()
            .flex_1()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_8()
            .p_6()
            .child(
                view()
                    .items_center()
                    .gap_3()
                    .w(px(350.))
                    .child(image(LOGO.as_str()).w(px(64.)).h(px(64.)))
                    .child(text("Githly").text_2xl().font_weight(FontWeight::SEMIBOLD))
                    .child(text(messages().welcome()).text_color(theme().muted_foreground))
                    .child(when(
                        move || self.git.with(|git| git.is_some()),
                        move || {
                            button()
                                .test_id("load-project-zone")
                                .accessibility_label(messages().open_local())
                                .w_full()
                                .h(px(150.))
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .gap_3()
                                .rounded_lg()
                                .border_1()
                                .border_dashed()
                                .border_color(move || theme().border)
                                .bg(move || theme().muted)
                                .hover(|s| s.bg(theme().accent))
                                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                                .child(icon(Icon::FolderOpen, 24.))
                                .child(
                                    text(messages().open_local())
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM),
                                )
                                .child(
                                    text(messages().drop_repository())
                                        .text_xs()
                                        .text_color(move || theme().muted_foreground),
                                )
                                .on_press(move || self.pick(false))
                        },
                    ))
                    .child(dynamic(move || {
                        let mut controls = view().items_center().gap_2();
                        if self.git.loading() {
                            controls = controls.child(text(messages().detect_system_git()));
                        } else if self.git.get().is_none() {
                            controls = controls
                                .child(text(
                                    self.git
                                        .error()
                                        .unwrap_or_else(|| messages().no_git().to_owned()),
                                ))
                                .child(action(messages().detect_again(), move || {
                                    self.detect(None, false)
                                }))
                                .child(action(messages().choose_git(), move || self.choose_git()))
                                .child(
                                    nsh_base::link()
                                        .href("https://git-scm.com/")
                                        .child(text(messages().git_website())),
                                );
                        } else {
                            controls = controls.child(text(self.workbench.status()).text_sm());
                        }
                        controls
                    })),
            )
            .child(projects)
    }
}

fn make_ui(
    store: ConfigStore,
    config: Config,
    project: Option<PathBuf>,
    error: Option<String>,
    can_save: bool,
) -> Ui {
    let owner = Owner::current();
    provide_context(WindowOwner(owner));
    let message = signal(error.map(|error| (AccessibilityRole::Alert, error)));
    let writer = if can_save {
        let (send_errors, errors) = async_channel::unbounded();
        match ConfigWriter::start(store, send_errors) {
            Ok(writer) => {
                spawn(async move {
                    while let Ok(error) = errors.recv().await {
                        message.set(Some((
                            AccessibilityRole::Alert,
                            messages().save_failed(error),
                        )));
                    }
                });
                Some(writer)
            }
            Err(error) => {
                message.set(Some((
                    AccessibilityRole::Alert,
                    messages().save_failed(error),
                )));
                None
            }
        }
    } else {
        None
    };
    // A retry can target the same path. NSH drops superseded loads and
    // keeps the last working Git executable if a replacement fails.
    let detection = signal_with(None::<GitRequest>, SignalEquals::Never);
    let git = resource(
        move || detection.get(),
        |request, _| async move {
            blocking::unblock(move || futures_lite::future::block_on(Git::detect(request.path)))
                .await
                .map_err(|error| format!("{error:#}"))
        },
    );
    let ui = Ui {
        config: element::signal_with(config, SignalEquals::Never),
        git,
        detail: detail::Detail::new(),
        workbench: workbench::Workbench::new(),
        settings: settings::Settings::new(),
        writer: stored(writer),
        detection,
        pending_path: stored(project),
        message,
        owner,
    };
    effect(move || {
        if matches!(git.state(), ResourceState::Ready | ResourceState::Errored) {
            untracked(|| ui.finish_detection());
        }
    });
    ui
}

#[cfg(test)]
fn test_ui() -> Ui {
    make_ui(
        ConfigStore {
            path: PathBuf::new(),
        },
        Config::default(),
        None,
        None,
        false,
    )
}
pub(super) fn root(startup: crate::Startup) -> impl IntoElement {
    let can_save = startup.error.is_none();
    let ui = make_ui(
        startup.store,
        startup.config,
        startup.project,
        startup.error,
        can_save,
    );
    let language = computed(move || ui.config.with(|c| c.language));
    let color = computed(move || ui.config.with(|c| c.appearance));
    effect(move || set_color_scheme(appearance(color.get())));
    effect(move || {
        let language = language.get();
        let locale = i18n::set_language(language);
        nsh_core::i18n::set_locale(match language {
            i18n::Language::System => None,
            _ => nsh_core::platform::Locale::parse(locale.tag()),
        });
    });
    let window = desktop::current_window();
    let launch_window = window.clone();
    desktop::on_reopen(move || window.focus());
    #[cfg(windows)]
    let launches = startup.launches;
    #[cfg(unix)]
    let launches = startup.instance;
    launches.listen(move |path| {
        launch_window.focus();
        if let Some(path) = path {
            ui.open_path(path);
        }
    });
    spawn(async move {
        loop {
            if let Some(path) = element::next_open_files().await.into_iter().next() {
                ui.open_path(path);
            }
        }
    });
    element::on_key("mod+o", move |_| ui.pick(false));
    element::on_key(SETTINGS_SHORTCUT, move |_| ui.settings.show());
    element::on_key("mod+f", move |_| ui.workbench.focus_history());
    element::on_key("mod+b", move |_| ui.workbench.show_branches());
    let has_repo = computed(move || ui.workbench.has_repo());
    let previous_focus = stored(None);
    effect(move || {
        let focused = lifecycle() == nsh_core::platform::Lifecycle::Active;
        let regained_focus = previous_focus.replace(Some(focused)) == Some(false) && focused;
        if has_repo.get() {
            if regained_focus {
                untracked(|| ui.workbench.on_focus());
            }
            let timer = element::set_interval(
                if focused {
                    ui.workbench.poll_interval.get()
                } else {
                    Duration::from_secs(600)
                },
                move || ui.workbench.tick(),
            );
            cleanup(move || timer.cancel());
        }
    });
    ui.detect(ui.config.with_untracked(|c| c.git_path.clone()), false);
    ui.settings.startup();
    view()
        .flex_1()
        .bg(theme().background)
        .text_color(theme().foreground)
        .on_file_drop(move |event: &FileDropEvent| {
            if let Some(path) = event
                .uris
                .first()
                .and_then(|uri| url::Url::parse(uri).ok())
                .and_then(|url| url.to_file_path().ok())
            {
                ui.open_path(path);
            }
        })
        .child(dynamic(move || {
            language.get();
            title_bar::view(ui)
        }))
        .child(dynamic(move || {
            language.get();
            ui.project_content()
        }))
        .child(ui.settings.view(ui))
        .child(ui.notice_view())
}

impl Ui {
    fn notice_view(self) -> impl IntoElement {
        dynamic(move || {
            let mut slot = view().absolute().bottom(px(16.)).right(px(16.));
            if let Some((role, message)) = self.message.get() {
                let motion = self.config.with_untracked(|c| match c.motion {
                    MotionPreference::System => !element::reduce_motion(),
                    MotionPreference::Subtle => true,
                    MotionPreference::Off => false,
                });
                let dismiss = move || self.message.set(None);
                let mut notification = toast()
                    .role(role)
                    .accessibility_label(message.clone())
                    .on_dismiss_request(dismiss)
                    .max_w(px(480.))
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .rounded_md()
                    .border_1()
                    .border_color(theme().border)
                    .bg(theme().card)
                    .px_3()
                    .py_2()
                    .shadow_lg();
                if motion {
                    notification = notification
                        .transition_all()
                        .duration(150.)
                        .starting_class("opacity-0");
                }
                slot = slot.child(
                    notification
                        .child(text(message).text_sm().flex_shrink(1.))
                        .child(action(tr("关闭", "Dismiss"), dismiss)),
                );
            }
            slot
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;

    const MESSAGE: &str = "Could not read worktrees: Could not start Git: The directory name is invalid. (os error 267)";

    #[component]
    fn DetectionWindow() -> impl IntoElement {
        let ui = test_ui();
        ui.detect(None, false);
        view()
            .flex_1()
            .child(text(move || {
                ui.git.with(|git| match git {
                    Some(_) if ui.config.with(|c| c.git_path.is_none()) => "Using system Git",
                    _ => "No system Git",
                })
            }))
            .child(action("Choose missing Git", move || {
                ui.detect(Some(PathBuf::from("missing-git")), true)
            }))
            .child(action("Clear recent", move || ui.clear_recent()))
            .child(ui.notice_view())
    }

    #[test]
    fn failed_git_selection_keeps_working_git_and_announces_errors_as_alerts() {
        let config = EngineConfig::new(nsh_testing::windowed_root::<DetectionWindow>());
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:Using system Git").unwrap();
        app.press("text:Clear recent").unwrap();
        app.wait_for("role:status").unwrap();
        app.press("text:Choose missing Git").unwrap();
        app.wait_for("role:alert").unwrap();
        assert!(app.shows("Using system Git"));
    }

    #[component]
    fn NoticeWindow() -> impl IntoElement {
        let ui = test_ui();
        ui.notice(MESSAGE.to_owned());
        view().flex_1().child(ui.notice_view())
    }

    #[test]
    fn long_notice_keeps_dismiss_button_inside() {
        let mut config = EngineConfig::new(nsh_testing::windowed_root::<NoticeWindow>());
        config.viewport = size(px(900.), px(600.));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("role:alert").unwrap();
        let bounds = |selector: &str| app.screen().layout(selector).unwrap().unwrap().bounds;
        let notice = bounds("role:alert");
        let message = bounds(&format!("text:{MESSAGE}"));
        let dismiss = bounds("role:button");
        assert!(message.size.height > dismiss.size.height);
        assert!(message.right() < dismiss.origin.x);
        assert!(dismiss.right() + px(12.) <= notice.right());
        app.press("role:button").unwrap();
        app.wait_for_gone("role:alert", Duration::from_secs(4))
            .unwrap();
    }
}
