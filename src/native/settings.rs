use super::title_bar::{Icon, icon};
use super::{Ui, action, worker};
use crate::config::{Appearance, Config, HistoryDisplay, MotionPreference};
use crate::i18n::{Language, Locale, messages};
use nsh_base::{dialog, link, radio, radio_group, switch, tab, tabs, theme};
use nsh_core::prelude::*;

mod updates;
use updates::Updates;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    About,
    Release,
}

#[derive(Clone, Copy)]
pub(super) struct Settings {
    open: Signal<bool>,
    page: Signal<Page>,
    updates: Updates,
}

impl Settings {
    pub(super) fn new() -> Self {
        Self {
            open: signal(false),
            page: signal(Page::General),
            updates: Updates::new(),
        }
    }

    pub(super) fn startup(self) {
        if !cfg!(test) {
            self.updates.check();
        }
    }

    pub(super) fn show(self) {
        self.page.set(Page::General);
        self.open.set(true);
    }

    pub(super) fn available_version(self) -> Option<String> {
        self.updates.available_version()
    }

    pub(super) fn show_update(self) {
        self.page.set(Page::Release);
        self.open.set(true);
    }

    pub(super) fn view(self, ui: Ui) -> impl IntoElement {
        when(self.open, move || {
            let language = computed(move || ui.config.with(|c| c.language));
            let release = computed(move || self.page.get() == Page::Release);
            let title = computed(move || {
                let locale = language.get().resolve();
                if release.get() {
                    let label = locale.release_notes();
                    self.available_version().map_or_else(
                        || label.to_owned(),
                        |version| format!("{label} · v{version}"),
                    )
                } else {
                    locale.settings().to_owned()
                }
            });
            let panel =
                view()
                    .test_id("settings-panel")
                    .w(relative(0.94))
                    .max_w(move || px(if release.get() { 620. } else { 596. }))
                    .max_h(relative(0.92))
                    .px(px(20.))
                    .py(px(16.))
                    .gap(px(12.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().background)
                    .text_color(move || theme().foreground)
                    .shadow_lg()
                    .child(
                        view()
                            .h(px(30.))
                            .flex_shrink_0()
                            .flex_row()
                            .items_center()
                            .gap(px(8.))
                            .pr(px(30.))
                            .child(when(
                                move || !release.get(),
                                || {
                                    view()
                                        .size(px(30.))
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(6.))
                                        .bg(move || theme().chart_2.opacity(0.12))
                                        .child(
                                            icon(Icon::Settings, 17.)
                                                .text_color(move || theme().chart_2),
                                        )
                                },
                            ))
                            .child(
                                text(move || title.get())
                                    .truncate()
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(when(
                        move || !release.get(),
                        move || dynamic(move || self.page_tabs(language.get().resolve())),
                    ))
                    .child(dynamic(move || {
                        let locale = language.get().resolve();
                        let page = self.page.get();
                        scroll()
                            .test_id("settings-scroll")
                            .w_full()
                            .h(px(if page == Page::Release { 360. } else { 280. }))
                            .min_h(px(0.))
                            .text_size(px(13.))
                            .line_height(px(18.))
                            .child(match page {
                                Page::General => general(ui, locale).into_element(),
                                Page::About => self.about(ui, locale).into_element(),
                                Page::Release => self.updates.release(locale).into_element(),
                            })
                    }))
                    .child(
                        view()
                            .test_id("settings-footer")
                            .flex_row()
                            .flex_shrink_0()
                            .justify_end()
                            .border_t_1()
                            .border_color(move || theme().border)
                            .pt(px(12.))
                            .child(dynamic(move || {
                                let done = language.get().resolve().done();
                                nsh_base::button()
                                    .accessibility_label(done)
                                    .min_w(px(76.))
                                    .h(px(28.))
                                    .px(px(12.))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(5.))
                                    .bg(move || theme().primary)
                                    .text_color(move || theme().primary_foreground)
                                    .hover(|s| s.opacity(0.90))
                                    .focus_visible(|s| {
                                        s.outline(px(2.)).outline_color(theme().ring)
                                    })
                                    .text_size(px(13.))
                                    .child(done)
                                    .on_press(move || self.open.set(false))
                            })),
                    )
                    .child(view().absolute().top(px(8.)).right(px(10.)).child(dynamic(
                        move || {
                            let close = match language.get().resolve() {
                                Locale::Chinese => "关闭",
                                Locale::English => "Close",
                            };
                            super::title_bar::toolbar_icon(close, Icon::Close, move || {
                                self.open.set(false)
                            })
                        },
                    )));
            dialog()
                .label(move || title.get())
                .animation(move || {
                    use nsh_core::ModalAnimation;
                    match ui.config.with(|c| c.motion) {
                        MotionPreference::Off => ModalAnimation::None,
                        MotionPreference::System if reduce_motion() => ModalAnimation::None,
                        _ => ModalAnimation::Fade,
                    }
                })
                .on_cancel(move || self.open.set(false))
                .child(
                    view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .bg(AdaptiveColor::new(rgba(0x00000033), rgba(0x00000080)))
                        .child(panel),
                )
        })
    }

    fn page_tabs(self, locale: Locale) -> impl IntoElement {
        let page_tab = |page, label: &'static str, glyph| {
            tab()
                .accessibility_label(label)
                .selected(move || self.page.get() == page)
                .flex_row()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .px(px(12.))
                .h_full()
                .border_b(px(2.))
                .border_color(AdaptiveColor::TRANSPARENT)
                .text_color(move || theme().muted_foreground)
                .hover(|s| s.bg(theme().accent))
                .selected_style(|s| {
                    s.border_color(theme().primary)
                        .text_color(theme().foreground)
                })
                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                .child(icon(glyph, 15.))
                .child(text(label).text_size(px(13.)))
                .on_press(move || self.page.set(page))
        };
        tabs()
            .test_id("settings-pages")
            .flex_row()
            .h(px(34.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(move || theme().border)
            .child(page_tab(Page::General, locale.general(), Icon::Settings2))
            .child(page_tab(Page::About, locale.about(), Icon::Info))
    }

    fn about(self, ui: Ui, locale: Locale) -> impl IntoElement {
        view()
            .gap(px(12.))
            .child(
                view()
                    .rounded(px(8.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().sidebar)
                    .child(
                        view()
                            .test_id("about-brand")
                            .h(px(110.))
                            .px(px(20.))
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .bg_linear(deg(105.))
                            .gradient_from(move || theme().chart_2.opacity(0.04))
                            .gradient_to(move || theme().chart_2.opacity(0.20))
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(6.))
                                    .child(
                                        text("Githly")
                                            .truncate()
                                            .text_size(px(30.))
                                            .line_height(px(36.))
                                            .font_weight(FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                text(locale.developer())
                                                    .flex_shrink_0()
                                                    .text_color(move || theme().muted_foreground),
                                            )
                                            .child(text(env!("CARGO_PKG_AUTHORS")).truncate()),
                                    ),
                            )
                            .child(
                                image(super::LOGO.as_str())
                                    .test_id("about-logo")
                                    .size(px(84.))
                                    .flex_shrink_0(),
                            ),
                    )
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap(px(12.))
                            .min_h(px(70.))
                            .px(px(20.))
                            .py(px(12.))
                            .border_t_1()
                            .border_color(move || theme().border)
                            .child(
                                view()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap(px(4.))
                                    .child(
                                        view()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(8.))
                                            .child(
                                                text(locale.current_version())
                                                    .truncate()
                                                    .font_weight(FontWeight::SEMIBOLD),
                                            )
                                            .child(
                                                text(concat!("v", env!("CARGO_PKG_VERSION")))
                                                    .test_id("about-version")
                                                    .flex_shrink_0(),
                                            ),
                                    )
                                    .child(self.updates.check_message()),
                            )
                            .child(self.updates.check_button(ui, locale)),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .gap(px(10.))
                    .child(about_link(
                        Icon::Github,
                        locale.repository_link(),
                        "Hunlongyu/githly",
                        env!("CARGO_PKG_REPOSITORY"),
                    ))
                    .child(about_link(
                        Icon::MessageSquare,
                        locale.feedback(),
                        "GitHub Issues",
                        concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"),
                    )),
            )
    }
}

fn about_link(
    glyph: Icon,
    title: &'static str,
    destination: &'static str,
    url: &'static str,
) -> impl IntoElement {
    link()
        .href(url)
        .title(title)
        .accessibility_label(title)
        .flex_1()
        .min_w(px(0.))
        .h(px(66.))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(12.))
        .border_1()
        .border_color(move || theme().border)
        .rounded(px(8.))
        .bg(move || theme().card)
        .hover(|s| s.bg(theme().accent))
        .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
        .child(icon(glyph, 18.).flex_shrink_0())
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(2.))
                .child(
                    text(title)
                        .truncate()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    text(destination)
                        .truncate()
                        .text_size(px(12.))
                        .text_color(move || theme().muted_foreground),
                ),
        )
        .child(
            icon(Icon::ExternalLink, 12.)
                .flex_shrink_0()
                .text_color(move || theme().muted_foreground),
        )
}

fn external_link(title: &'static str, url: &'static str) -> impl IntoElement {
    link()
        .href(url)
        .accessibility_label(title)
        .child(text(title).underline())
}

fn preference<T: Copy + PartialEq + 'static>(
    ui: Ui,
    glyph: Icon,
    label: &'static str,
    options: [(T, &'static str, Option<bool>); 3],
    read: fn(&Config) -> T,
    write: fn(&mut Config, T),
) -> impl IntoElement {
    let height = if options.iter().any(|o| o.2.is_some()) {
        40.
    } else {
        28.
    };
    let mut group = radio_group()
        .axis(nsh_core::geometry::Axis::Horizontal)
        .accessibility_label(label)
        .flex_row()
        .w(relative(0.66))
        .min_w(px(0.))
        .h(px(height))
        .p(px(2.))
        .gap(px(2.))
        .rounded(px(6.))
        .bg(move || theme().muted);
    for (value, name, sample) in options {
        let mut content = view()
            .flex_row()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .min_w(px(0.));
        if let Some(dark) = sample {
            content = content.child(theme_sample(dark));
        }
        group = group.child(
            radio()
                .accessibility_label(name)
                .checked(move || ui.config.with(read) == value)
                .flex_1()
                .min_w(px(0.))
                .justify_center()
                .rounded(px(4.))
                .border_1()
                .border_color(AdaptiveColor::TRANSPARENT)
                .hover(|s| s.bg(theme().accent))
                .checked_style(|s| s.bg(theme().background).border_color(theme().border))
                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                .child(content.child(text(name).truncate().text_size(px(13.))))
                .on_change(move |_: &bool| {
                    ui.config.update(|config| write(config, value));
                    ui.save();
                }),
        );
    }
    view()
        .flex_row()
        .min_h(px(46.))
        .items_center()
        .justify_between()
        .gap(px(8.))
        .child(
            view()
                .flex_row()
                .items_center()
                .min_w(px(0.))
                .gap(px(8.))
                .child(icon(glyph, 16.).text_color(move || theme().muted_foreground))
                .child(
                    text(label)
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(14.)),
                ),
        )
        .child(group)
}

fn theme_sample(dark: bool) -> View {
    let (surface, sidebar, line) = if dark {
        (0x191a1b, 0x383a3c, 0x929599)
    } else {
        (0xffffff, 0xe1e3e6, 0x747a81)
    };
    view()
        .accessible(false)
        .w(px(31.))
        .h(px(20.))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .rounded(px(3.))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(line))
        .bg(rgb(surface))
        .child(view().w(px(7.)).h_full().bg(rgb(sidebar)))
        .child(
            view()
                .pl(px(3.))
                .gap(px(3.))
                .child(view().w(px(12.)).h(px(2.)).bg(rgb(line)))
                .child(view().w(px(7.)).h(px(2.)).bg(rgb(line))),
        )
}

fn settings_panel() -> View {
    view()
        .rounded(px(8.))
        .border_1()
        .border_color(move || theme().border)
        .bg(move || theme().sidebar)
        .px(px(16.))
}

fn general(ui: Ui, locale: Locale) -> impl IntoElement {
    let divider = || view().h(px(1.)).bg(move || theme().border);
    let preferences = settings_panel()
        .py(px(4.))
        .child(preference(
            ui,
            Icon::Palette,
            locale.appearance(),
            [
                (Appearance::System, locale.system(), None),
                (Appearance::Light, locale.light(), Some(false)),
                (Appearance::Dark, locale.dark(), Some(true)),
            ],
            |c| c.appearance,
            |c, v| c.appearance = v,
        ))
        .child(divider())
        .child(preference(
            ui,
            Icon::Globe,
            locale.language(),
            [
                (Language::System, locale.system(), None),
                (Language::Chinese, "简体中文", None),
                (Language::English, "English", None),
            ],
            |c| c.language,
            |c, v| {
                crate::i18n::set_language(v);
                c.language = v;
            },
        ))
        .child(divider())
        .child(preference(
            ui,
            Icon::Play,
            locale.motion(),
            [
                (MotionPreference::System, locale.system(), None),
                (MotionPreference::Subtle, locale.subtle(), None),
                (MotionPreference::Off, locale.off(), None),
            ],
            |c| c.motion,
            |c, v| c.motion = v,
        ));
    view()
        .w_full()
        .gap(px(12.))
        .child(preferences)
        .child(git_settings(ui, locale))
        .child(history_settings(ui, locale))
        .child(
            settings_panel()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .py(px(8.))
                .child(
                    text(locale.recent_projects())
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(dynamic(move || {
                    if ui.config.with(|c| c.recent_projects.is_empty()) {
                        text(locale.no_recent())
                            .text_size(px(12.))
                            .text_color(move || theme().muted_foreground)
                            .into_element()
                    } else {
                        action(locale.clear_recent(), move || {
                            ui.config.update(|c| c.recent_projects.clear());
                            ui.save();
                            ui.notice(messages().recent_cleared().to_owned());
                        })
                        .into_element()
                    }
                })),
        )
}

fn git_settings(ui: Ui, locale: Locale) -> impl IntoElement {
    use super::title_bar::{hint, hint_text};
    use nsh_base::button;

    fn detect_action(
        ui: Ui,
        name: &'static str,
        callback: impl Fn() + 'static,
    ) -> impl IntoElement {
        button()
            .accessibility_label(name)
            .disabled(move || ui.detecting.get())
            .disabled_style(|s| s.opacity(0.5))
            .h(px(28.))
            .px(px(10.))
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .border_1()
            .border_color(move || theme().border)
            .bg(move || theme().background)
            .hover(|s| s.bg(theme().accent))
            .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
            .child(text(name).text_size(px(13.)))
            .on_press(callback)
    }
    settings_panel()
        .py(px(12.))
        .gap(px(8.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(8.))
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(icon(Icon::SquareTerminal, 16.))
                        .child(text("Git").font_weight(FontWeight::SEMIBOLD)),
                )
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .gap(px(6.))
                        .child(view().size(px(6.)).rounded_full().bg(move || {
                            if ui.detecting.get() {
                                theme().muted_foreground
                            } else if ui.git.with(Option::is_some) {
                                AdaptiveColor::rgb(0x33754b, 0x72c892)
                            } else {
                                AdaptiveColor::rgb(0x895503, 0xe5ba7d)
                            }
                        }))
                        .child(
                            text(move || {
                                if ui.detecting.get() {
                                    return locale.detecting().to_owned();
                                }
                                ui.git.with(|g| {
                                    g.as_ref().map_or_else(
                                        || locale.git_missing().to_owned(),
                                        |g| g.version.trim_start_matches("git version ").to_owned(),
                                    )
                                })
                            })
                            .text_size(px(12.)),
                        ),
                ),
        )
        .child(dynamic(move || {
            ui.git.with(|git| {
                git.as_ref().map(|git| {
                    let path = git.executable.display().to_string();
                    text(path.clone())
                        .test_id("git-executable-path")
                        .truncate()
                        .w_full()
                        .min_w(px(0.))
                        .text_size(px(12.))
                        .text_color(move || theme().muted_foreground)
                        .tooltip(hint(hint_text(path)))
                })
            })
        }))
        .child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap(px(8.))
                .child(detect_action(ui, locale.detect_again(), move || {
                    ui.detect(ui.config.with(|c| c.git_path.clone()), false)
                }))
                .child(detect_action(ui, locale.choose_git(), move || {
                    ui.choose_git()
                }))
                .child(
                    view()
                        .h(px(28.))
                        .px(px(6.))
                        .justify_center()
                        .text_size(px(13.))
                        .child(external_link(
                            locale.git_website(),
                            "https://git-scm.com/install/",
                        )),
                ),
        )
        .child(when(
            move || ui.config.with(|c| c.git_path.is_some()),
            move || {
                view()
                    .flex_row()
                    .child(detect_action(ui, locale.use_system_path(), move || {
                        ui.detect(None, true)
                    }))
            },
        ))
        .child(dynamic(move || {
            ui.git_error.get().map(|error| {
                text(error)
                    .text_size(px(12.))
                    .text_color(move || theme().destructive)
            })
        }))
}

fn history_settings(ui: Ui, locale: Locale) -> impl IntoElement {
    type HistoryOption = (
        &'static str,
        fn(&HistoryDisplay) -> bool,
        fn(&mut HistoryDisplay, bool),
    );
    let fields: [HistoryOption; 5] = [
        (locale.graph(), |d| d.graph, |d, v| d.graph = v),
        (locale.show_hash(), |d| d.hash, |d, v| d.hash = v),
        (
            locale.show_branches(),
            |d| d.branches,
            |d, v| d.branches = v,
        ),
        (locale.show_tags(), |d| d.tags, |d, v| d.tags = v),
        (
            locale.metadata_after(),
            |d| d.metadata_after,
            |d, v| d.metadata_after = v,
        ),
    ];
    let mut options = view().flex_row().flex_wrap();
    for (index, (name, read, write)) in fields.into_iter().enumerate() {
        options = options.child(
            switch()
                .accessibility_label(name)
                .checked(move || ui.config.with(|c| read(&c.history_display)))
                .w(relative(if index == 4 { 1. } else { 0.5 }))
                .min_w(px(0.))
                .min_h(px(28.))
                .flex_row()
                .items_center()
                .gap(px(8.))
                .rounded(px(4.))
                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                .track_class("w-8 h-4 shrink-0 rounded-full bg-border checked:bg-primary")
                .thumb_class("w-4 h-4 rounded-full bg-background checked:translate-x-4")
                .child(text(name).text_size(px(13.)).min_w(px(0.)))
                .on_change(move |value: &bool| {
                    ui.config.update(|c| write(&mut c.history_display, *value));
                    ui.save();
                }),
        );
    }
    settings_panel()
        .py(px(8.))
        .gap(px(4.))
        .child(heading(locale.history_display()))
        .child(options)
}

fn heading(label: &'static str) -> impl IntoElement {
    text(label).mt(px(6.)).font_weight(FontWeight::SEMIBOLD)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;
    use std::time::Duration;

    #[component]
    fn PreferencesWindow() -> impl IntoElement {
        let ui = super::super::test_ui();
        ui.config.update(|config| {
            config.language = match messages() {
                Locale::Chinese => Language::English,
                Locale::English => Language::Chinese,
            };
            config.appearance = Appearance::System;
            config.history_display.hash = false;
        });
        view()
            .flex_1()
            .child(action("Open preferences", move || ui.settings.show()))
            .child(text(move || {
                ui.config
                    .with(|c| format!("{:?}/{}", c.appearance, c.history_display.hash))
            }))
            .child(ui.settings.view(ui))
    }

    #[test]
    fn preferences_change_language_appearance_and_history_then_open_about() {
        let locale = messages();
        let first = match locale {
            Locale::Chinese => Locale::English,
            Locale::English => Locale::Chinese,
        };
        let mut config = EngineConfig::new(nsh_testing::windowed_root::<PreferencesWindow>());
        config.environment.os = nsh_core::platform::Os::Windows;
        config.viewport = size(px(1000.), px(760.));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:Open preferences").unwrap();
        app.press("text:Open preferences").unwrap();
        app.wait_for(&format!("role:dialog[{}]", first.settings()))
            .unwrap();
        app.press(if locale == Locale::Chinese {
            "text:简体中文"
        } else {
            "text:English"
        })
        .unwrap();
        app.wait_for(&format!("role:dialog[{}]", locale.settings()))
            .unwrap();
        let bounds =
            |app: &Headless, selector: &str| app.screen().layout(selector).unwrap().unwrap().bounds;
        let panel = bounds(&app, "id:settings-panel");
        let viewport = bounds(&app, "id:settings-scroll");
        let footer = bounds(&app, "id:settings-footer");
        assert_eq!(panel.size.width, px(596.));
        assert_eq!(bounds(&app, "id:settings-pages").size.height, px(34.));
        assert_eq!(viewport.size.height, px(280.));
        assert!(footer.origin.y >= viewport.bottom());
        let done = format!("role:button[{}]", locale.done());
        let primary = bounds(&app, &done);
        assert!(primary.size.width >= px(76.) && footer.contains(&primary.center()));

        let group = |name| bounds(&app, &format!("role:radiogroup[{name}]"));
        let appearance = group(locale.appearance());
        for controls in [group(locale.language()), group(locale.motion())] {
            assert_eq!(controls.origin.x, appearance.origin.x);
            assert_eq!(controls.size.width, appearance.size.width);
        }
        for choice in [locale.light(), locale.dark()] {
            let radio = format!("role:radio[{choice}]");
            app.press(&radio).unwrap();
            assert!(app.screen().accessibility_state(&radio).unwrap().selected);
        }

        let hash = format!("role:switch[{}]", locale.show_hash());
        let before = bounds(&app, &hash).center();
        assert!(!viewport.contains(&before));
        app.scroll("id:settings-scroll", before.y - viewport.center().y)
            .unwrap();
        let after = bounds(&app, &hash).center();
        assert!(after.y < before.y && viewport.contains(&after));
        assert_eq!(bounds(&app, "id:settings-footer"), footer);
        app.press(&hash).unwrap();
        app.press(&format!("role:tab[{}]", locale.about())).unwrap();
        app.wait_for("id:check-update").unwrap();
        app.wait_for(&format!("role:link[{}]", locale.feedback()))
            .unwrap();
        let brand = bounds(&app, "id:about-brand");
        let logo = bounds(&app, "id:about-logo");
        assert_eq!(brand.size.height, px(110.));
        assert_eq!(logo.size, size(px(84.), px(84.)));
        assert!(brand.contains(&logo.center()) && logo.center().x > brand.center().x);
        app.press(&done).unwrap();
        app.wait_for_gone("role:dialog", Duration::from_secs(4))
            .unwrap();
        app.wait_for("text:Dark/true").unwrap();
    }
}
