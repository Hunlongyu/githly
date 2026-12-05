use super::{Preference, Ui, messages, tr};
use nsh_base::{button, menu, menu_item, menu_separator, theme, title_bar, tooltip};
use nsh_core::element::{ImageSrc, Svg, view as row};
use nsh_core::prelude::*;
use std::path::PathBuf;
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

pub(super) const HEIGHT: f32 = 40.;

#[derive(Clone, Copy)]
pub(super) enum Icon {
    Branch,
    ChevronDown,
    ChevronRight,
    Search,
    More,
    Check,
    Folder,
    Update,
    Sun,
    Moon,
    Settings,
    Close,
    ChevronUp,
    Archive,
    ListX,
    FolderOpen,
    RefreshCw,
    Settings2,
    Info,
    Palette,
    Globe,
    Play,
    SquareTerminal,
    Github,
    MessageSquare,
    ExternalLink,
}

pub(super) fn icon(which: Icon, size: f32) -> Svg {
    macro_rules! asset {
        ($name:literal) => {{
            static SOURCE: LazyLock<ImageSrc> = LazyLock::new(|| {
                ImageSrc::svg_markup(include_str!(concat!("../../assets/icons/", $name, ".svg")))
            });
            SOURCE.clone()
        }};
    }
    let source = match which {
        Icon::Branch => asset!("network"),
        Icon::ChevronDown => asset!("chevron-down"),
        Icon::ChevronRight => asset!("chevron-right"),
        Icon::Search => asset!("search"),
        Icon::More => asset!("ellipsis"),
        Icon::Check => asset!("check"),
        Icon::Folder => asset!("folder"),
        Icon::Update => asset!("cloud-download"),
        Icon::Sun => asset!("sun"),
        Icon::Moon => asset!("moon"),
        Icon::Settings => asset!("settings"),
        Icon::Close => asset!("close"),
        Icon::ChevronUp => asset!("chevron-up"),
        Icon::Archive => asset!("archive"),
        Icon::ListX => asset!("list-x"),
        Icon::FolderOpen => asset!("folder-open"),
        Icon::RefreshCw => asset!("refresh-cw"),
        Icon::Settings2 => asset!("settings-2"),
        Icon::Info => asset!("info"),
        Icon::Palette => asset!("palette"),
        Icon::Globe => asset!("globe"),
        Icon::Play => asset!("play"),
        Icon::SquareTerminal => asset!("square-terminal"),
        Icon::Github => asset!("github"),
        Icon::MessageSquare => asset!("message-square"),
        Icon::ExternalLink => asset!("external-link"),
    };
    svg(source).size(px(size)).flex_shrink_0()
}

pub(super) fn name_label(name: &str) -> String {
    match name.grapheme_indices(true).nth(32) {
        Some((end, _)) => format!("{}…", &name[..end]),
        None => name.to_owned(),
    }
}

pub(super) fn hint(content: impl IntoElement) -> impl IntoElement + nsh_core::element::IntoTooltip {
    tooltip()
        .bg(move || theme().popover)
        .border_1()
        .border_color(move || theme().border)
        .rounded(px(4.))
        .px(px(8.))
        .py(px(4.))
        .child(content)
}

pub(super) fn hint_text(label: impl Into<String>) -> Text {
    text(label.into())
        .text_size(px(12.))
        .text_color(move || theme().popover_foreground)
}

fn icon_button(
    label: impl Into<String>,
    tip: impl Into<String>,
    icon: impl IntoElement,
    press: impl Fn() + 'static,
) -> View {
    row()
        .window_drag(false)
        .tooltip(hint(hint_text(tip)))
        .child(
            button()
                .accessibility_label(label.into())
                .size(px(28.))
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .hover(|s| s.bg(theme().accent))
                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                .on_press(press)
                .child(icon),
        )
}

pub(super) fn toolbar_icon(
    label: impl Into<String>,
    which: Icon,
    press: impl Fn() + 'static,
) -> View {
    let label = label.into();
    icon_button(label.clone(), label, icon(which, 14.), press)
}

fn project_action(label: &'static str, action: impl Fn() + 'static) -> impl IntoElement {
    menu_item()
        .accessibility_label(label)
        .rounded(px(4.))
        .px_2()
        .py_1()
        .focus(|s| s.bg(theme().accent))
        .hover(|s| s.bg(theme().accent))
        .on_select(action)
        .child(text(label).text_size(px(13.)))
}

fn separator() -> impl IntoElement {
    menu_separator()
        .h(px(1.))
        .my(px(3.))
        .bg(move || theme().border)
}

fn project_menu(ui: Ui, root: PathBuf, recent: Vec<PathBuf>) -> impl IntoElement {
    let window_ref = nsh_core::element::desktop::current_window();
    let name = root
        .file_name()
        .unwrap_or(root.as_os_str())
        .to_string_lossy();
    let trigger = row()
        .test_id("project-menu")
        .window_drag(false)
        .label(name.to_string())
        .role(AccessibilityRole::Button)
        .flex_row()
        .items_center()
        .gap(px(6.))
        .px(px(8.))
        .h(px(28.))
        .rounded(px(4.))
        .min_w(px(0.))
        .max_w(move || {
            let width = window_ref
                .state()
                .map_or_else(|| window().width, |state| state.content_bounds.size.width);
            px(width.0 * 0.3)
        })
        .bg(move || theme().muted)
        .hover(|s| s.bg(theme().accent))
        .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
        .tooltip(hint(
            text(move || ui.workbench.project_tooltip()).text_size(px(12.)),
        ))
        .child(icon(Icon::Folder, 15.))
        .child(text(name_label(&name)).truncate().text_size(px(13.)))
        .child(icon(Icon::ChevronDown, 12.));
    let mut menu = menu()
        .trigger(trigger)
        .offset(px(4.))
        .popup_class("bg-popover text-popover-foreground border border-border rounded-md p-1 min-w-52 max-w-[460px] shadow-md")
        .child(text(messages().recent_projects()).text_size(px(12.)).px_2().py_1().text_color(move || theme().muted_foreground));
    for path in recent {
        let current = path == root;
        let label = path.display().to_string();
        let item = menu_item()
            .checked(Some(current))
            .accessibility_label(label.clone())
            .flex_row()
            .items_center()
            .gap_2()
            .rounded(px(4.))
            .px_2()
            .py_1()
            .focus(|s| s.bg(theme().accent))
            .hover(|s| s.bg(theme().accent))
            .indicator_style(|s| s.size(px(14.)).opacity(0.).checked(|s| s.opacity(1.)))
            .indicator(icon(Icon::Check, 14.))
            .on_select(move || ui.open_path(path.clone()))
            .child(text(label).truncate().text_size(px(13.)));
        menu = menu.child(item);
    }
    menu.child(separator())
        .child(project_action(messages().open_another(), move || {
            ui.pick(false)
        }))
        .child(project_action(messages().clear_recent(), move || {
            ui.config.update(|c| c.recent_projects.clear());
            ui.save();
            ui.notice(messages().recent_cleared().into());
        }))
        .child(separator())
        .child(project_action(messages().close_project(), move || {
            ui.workbench.close(ui)
        }))
}

pub(super) fn view(ui: Ui) -> impl IntoElement {
    // Keep menus mounted across background Git refreshes and ordinary config saves.
    let root = computed(move || ui.workbench.project_root());
    let recent = computed(move || ui.config.with(|c| c.recent_projects.clone()));
    // TitleBar reserves the platform caption buttons and owns hit-testing for
    // the background, including double click, resize edges and Windows Snap.
    title_bar()
        .test_id("window-title-bar")
        .h(px(HEIGHT))
        .w_full()
        .border_b_1()
        .border_color(move || theme().border)
        .bg(move || theme().sidebar)
        .text_color(move || theme().foreground)
        .child(
            row()
                .flex_row()
                .items_center()
                .min_w(px(0.))
                .flex_1()
                .h_full()
                .pl(px(12.))
                .pr(px(5.))
                .gap(px(6.))
                .child(
                    text("Githly")
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .mr(px(7.))
                        .flex_shrink_0(),
                )
                .child(dynamic(move || {
                    root.get().map(|path| project_menu(ui, path, recent.get()))
                }))
                .child(dynamic(move || {
                    root.get()
                        .map(|_| untracked(|| ui.workbench.title_controls(ui)))
                }))
                .child(
                    row()
                        .test_id("title-drag-region")
                        .flex_1()
                        .h_full()
                        .window_drag(true),
                )
                .child(when(
                    move || ui.settings.available_version().is_some(),
                    move || {
                        icon_button(
                            messages().update_available_tip(),
                            messages().update_available_tip(),
                            icon(Icon::Update, 16.).text_color(rgb(0x279657)),
                            move || ui.settings.show_update(),
                        )
                    },
                ))
                .child(dynamic(move || {
                    let (glyph, tip, next) = if dark() {
                        (
                            Icon::Sun,
                            tr("切换到浅色主题", "Switch to light theme"),
                            Preference::Light,
                        )
                    } else {
                        (
                            Icon::Moon,
                            tr("切换到深色主题", "Switch to dark theme"),
                            Preference::Dark,
                        )
                    };
                    icon_button(
                        messages().toggle_theme(),
                        tip,
                        icon(glyph, 16.),
                        move || {
                            ui.config.update(|c| c.appearance = next);
                            ui.save();
                        },
                    )
                }))
                .child(icon_button(
                    messages().settings(),
                    format!(
                        "{}  {}",
                        messages().settings(),
                        if cfg!(target_os = "macos") {
                            "⌘,"
                        } else {
                            "Ctrl+,"
                        }
                    ),
                    icon(Icon::Settings, 16.),
                    move || ui.settings.show(),
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{Git, history_tests::fixture};
    use nsh_core::{EventKind, EventPayload, desktop::WindowEvent, geometry::Edges};
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;
    use std::time::Duration;

    #[derive(Clone, PartialEq, Props)]
    struct PreviewProps {
        directory: String,
        executable: String,
    }

    #[component]
    fn TitlePreview(props: PreviewProps) -> impl IntoElement {
        let ui = crate::native::test_ui();
        let git = Git {
            executable: props.executable.into(),
            version: String::new(),
        };
        ui.workbench.open(ui, git, props.directory.into());
        row().flex_1().child(view(ui)).child(ui.settings.view(ui))
    }

    #[test]
    fn caption_reserves_native_controls_and_project_menu_handles_its_own_presses() {
        let (directory, git) = fixture(1);
        let args = PreviewProps {
            directory: directory.path().display().to_string(),
            executable: git.executable.display().to_string(),
        };
        let mut config =
            EngineConfig::new(nsh_testing::windowed_root_with::<TitlePreview>(move || {
                args.clone()
            }));
        config.environment.os = nsh_core::platform::Os::Windows;
        config.viewport = size(px(1000.), px(600.));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("id:project-menu").unwrap();
        let bar = app
            .screen()
            .layout("id:window-title-bar")
            .unwrap()
            .unwrap()
            .bounds;
        assert_eq!(bar.size.height, px(HEIGHT));
        let settings = format!("role:button[{}]", messages().settings());
        // The Win32 backend reports this area after reading the HWND's DPI
        // and the three caption buttons. Headless has no non-client area.
        let window = app
            .screen()
            .layout_nodes()
            .into_iter()
            .find(|n| n.parent == nsh_core::ROOT_ID)
            .unwrap()
            .id;
        app.engine().control().dispatch_event(
            window,
            EventKind::Window,
            EventPayload::Window(Box::new(WindowEvent::TitleBar(Edges {
                top: px(HEIGHT),
                right: px(138.),
                ..Default::default()
            }))),
        );
        app.wait_until(
            "reserve native caption buttons",
            Duration::from_secs(5),
            |screen| {
                screen.layout(&settings).ok().flatten().is_some_and(|s| {
                    let right = s.bounds.origin.x + s.bounds.size.width;
                    (bar.size.width.0 - right.0 - 138.).abs() <= 8.
                })
            },
        )
        .unwrap();
        app.press("id:project-menu").unwrap();
        app.wait_for(&format!("text:{}", messages().open_another()))
            .unwrap();
        app.press(&format!("text:{}", messages().close_project()))
            .unwrap();
        app.wait_for_gone("id:project-menu", Duration::from_secs(5))
            .unwrap();
        app.press(&settings).unwrap();
        app.wait_for(&format!("text:{}", messages().general()))
            .unwrap();
    }

    #[test]
    fn project_label_counts_complete_graphemes() {
        let at_limit = format!("{}👩‍💻", "项".repeat(31));
        assert_eq!(name_label(&at_limit), at_limit);
        assert_eq!(name_label(&format!("{at_limit}目")), format!("{at_limit}…"));
    }
}
