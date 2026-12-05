#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod config;
mod git;
mod graph;
mod i18n;
mod native;
#[cfg(windows)]
mod single_instance;
#[cfg(unix)]
mod unix_instance;
mod update;

use nsh_core::element::desktop;
use nsh_core::prelude::*;
#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(windows)]
use nsh_platform_windows as platform;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Mutex;

const APP_ID: &str = "com.hunlongyu.githly";

struct Startup {
    store: config::ConfigStore,
    config: config::Config,
    error: Option<String>,
    project: Option<PathBuf>,
    #[cfg(windows)]
    launches: single_instance::Launches,
    #[cfg(unix)]
    instance: unix_instance::Instance,
}

// The platform creates the Rust root on its engine thread.
static STARTUP: Mutex<Option<Startup>> = Mutex::new(None);

#[component]
fn Githly() -> impl IntoElement {
    desktop::on_last_window_closed(desktop::quit);
    desktop::window()
        .id("main")
        .title("Githly")
        .attributes(window_attributes())
        .default_size(size(px(1280.), px(820.)))
        .content(|| native::root(STARTUP.lock().unwrap().take().expect("main window startup")))
}

fn window_attributes() -> nsh_core::desktop::WindowAttributes {
    let mut attributes = nsh_core::desktop::WindowAttributes::default();
    attributes.min_size = Some(Some(size(px(900.), px(600.))));
    #[cfg(windows)]
    {
        let mut bar = nsh_core::desktop::TitleBarOptions::default();
        bar.style = nsh_core::desktop::TitleBarStyle::Hidden;
        bar.height = Some(px(native::TITLE_BAR_HEIGHT));
        attributes.title_bar = Some(bar);
    }
    attributes
}

fn main() -> anyhow::Result<ExitCode> {
    let project = std::env::args_os().nth(1).map(PathBuf::from);
    #[cfg(windows)]
    let Some(instance) = single_instance::claim_or_forward(project.as_deref())? else {
        return Ok(ExitCode::SUCCESS);
    };
    #[cfg(unix)]
    let Some(instance) = unix_instance::claim_or_forward(project.as_deref())? else {
        return Ok(ExitCode::SUCCESS);
    };
    let store = config::ConfigStore::for_app()?;
    let (config, error) = match store.load() {
        Ok(config) => (config, None),
        Err(error) => (config::Config::default(), Some(format!("{error:#}"))),
    };
    i18n::set_language(config.language);
    let appearance = native::appearance(config.appearance);
    *STARTUP.lock().unwrap() = Some(Startup {
        store,
        config,
        error,
        project,
        #[cfg(windows)]
        launches: instance.launches(),
        #[cfg(unix)]
        instance,
    });
    let mut launch = nsh_core::desktop::MainWindowOptions::default();
    launch.attributes = window_attributes();
    launch.default_size = Some(size(px(1280.), px(820.)));
    let root = platform::Root::of::<Githly>()
        .app_id(APP_ID)
        .main_window(launch)
        .tokens(
            nsh_base::tokens_of(Some(include_str!("native/theme.json")))
                .map_err(anyhow::Error::msg)?,
        );
    // Rust constructs controls by type. Only theme tokens need a registry.
    // The Windows release script also removes the host's unused fallback registry.
    #[cfg(windows)]
    platform::set_ui_sets(vec![nsh_base::registry_of([])]);
    let exit = platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: "Githly".into(),
            app_id: APP_ID.into(),
            appearance,
            ..Default::default()
        },
    );
    #[cfg(target_os = "linux")]
    let exit = ExitCode::from(exit);
    Ok(exit)
}
