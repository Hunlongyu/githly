use super::*;
use crate::git::history_tests::{command, fixture};
use nsh_engine::EngineConfig;
use nsh_testing::Headless;

#[test]
fn quiet_worktrees_back_off_to_one_refresh_per_minute() {
    assert_eq!(refresh_interval(0).as_secs(), 3);
    assert_eq!(refresh_interval(2).as_secs(), 12);
    assert_eq!(refresh_interval(5).as_secs(), 60);
    assert_eq!(refresh_interval(u8::MAX).as_secs(), 60);
}

#[test]
fn unchanged_file_metadata_expires_for_line_statistics() {
    let at = Instant::now();
    assert_eq!(
        reusable_stats_stamp(Some(1), Some(at), at + Duration::from_secs(899)),
        Some(1)
    );
    assert_eq!(
        reusable_stats_stamp(Some(1), Some(at), at + Duration::from_secs(900)),
        None
    );
}

#[derive(Clone, PartialEq, Props)]
struct RepoProps {
    root: String,
    git_path: String,
}

#[component]
fn WorkbenchPreview(props: RepoProps) -> impl IntoElement {
    let ui = crate::native::test_ui();
    let git = Git {
        executable: props.git_path.into(),
        version: String::new(),
    };
    ui.workbench.open(ui, git, props.root.into());
    // Follow the window's normal mounting order: workbench is created after
    // the first repository snapshot, and stays mounted during later reads.
    when(
        move || ui.workbench.has_repo(),
        move || {
            view()
                .flex_1()
                .child(
                    view()
                        .h(px(crate::native::title_bar::HEIGHT))
                        .flex_row()
                        .items_center()
                        .child(ui.workbench.title_controls(ui)),
                )
                .child(ui.workbench.view(ui))
        },
    )
}

#[test]
fn lists_recycle_and_search_keeps_the_selected_git_object() {
    let (directory, git) = fixture(140);
    let root = directory.path();
    command(&git, root, &["branch", "review", "HEAD~120"]);
    for n in 0..128 {
        std::fs::write(
            root.join(format!("file-{n:03}.txt")),
            format!("file content {n}\n"),
        )
        .unwrap();
    }
    let props = RepoProps {
        root: root.display().to_string(),
        git_path: git.executable.display().to_string(),
    };
    let mut config = EngineConfig::new(nsh_testing::windowed_root_with::<WorkbenchPreview>(
        move || props.clone(),
    ));
    config.environment.os = nsh_core::platform::Os::Windows;
    config.viewport = size(px(1024.), px(620.));
    let mut app = Headless::start(config).unwrap();
    app.wait_for("text:commit 140").unwrap();
    app.wait_for("text:file-000.txt").unwrap();
    let screen = app.screen();
    let tools = screen.layout("id:history-tools").unwrap().unwrap().bounds;
    let columns = screen.layout("id:history-columns").unwrap().unwrap().bounds;
    let search = screen.layout("id:history-filter").unwrap().unwrap().bounds;
    let rows = screen.layout("id:commit-list").unwrap().unwrap().bounds;
    assert_eq!(tools.size.height, px(40.));
    assert_eq!(tools.origin.y, px(crate::native::title_bar::HEIGHT));
    assert_eq!(columns.size.height, px(28.));
    assert_eq!(columns.origin.y, tools.origin.y + tools.size.height);
    assert_eq!(rows.origin.y, columns.origin.y + columns.size.height);
    assert!(rows.origin.y + rows.size.height >= px(619.));
    assert!(search.size.width > px(170.) && search.size.width <= px(225.));
    assert!(
        !app.shows("file-127.txt"),
        "offscreen file rows should be recycled"
    );
    app.press("id:history-display").unwrap();
    let hash_option = format!("role:menuitemcheckbox[{}]", messages().show_hash());
    app.wait_for(&hash_option).unwrap();
    app.press(&hash_option).unwrap();
    app.press("text:file-000.txt").unwrap();
    app.wait_for("text:file content 0").unwrap();
    app.press_key("down").unwrap();
    app.wait_for("text:file content 1").unwrap();
    app.press_key("end").unwrap();
    app.wait_for("text:file content 127").unwrap();
    app.wait_for("text:file-127.txt").unwrap();
    app.press_key("home").unwrap();
    app.press_key("down").unwrap();
    app.wait_for("text:file content 0").unwrap();
    app.type_text("id:file-filter", "127").unwrap();
    app.wait_for("text:file-127.txt").unwrap();
    app.press("text:file-127.txt").unwrap();
    app.wait_for("text:file content 127").unwrap();
    app.press(&format!("role:button[{}]", messages().close_details()))
        .unwrap();
    app.type_text("id:history-filter", "commit 139").unwrap();
    app.clear("id:history-filter").unwrap();
    app.type_text("id:history-filter", "commit 132").unwrap();
    app.wait_for("text:commit 132").unwrap();
    app.wait_for_gone("text:commit 140", Duration::from_secs(5))
        .unwrap();
    assert!(!app.shows("commit 139"));
    app.press(&format!(
        "role:button[{}]",
        crate::native::tr("清空搜索", "Clear search")
    ))
    .unwrap();
    app.wait_for("text:commit 140").unwrap();
    app.press("text:commit 140").unwrap();
    app.press_key("end").unwrap();
    let first_page = initial_history_limit(620.);
    app.wait_for(&format!("text:commit {}", 141 - first_page))
        .unwrap();
    app.press_key("home").unwrap();
    app.wait_for("text:commit 140").unwrap();
    app.press(&format!("role:button[{}]", messages().close_details()))
        .unwrap();
    app.wait_until("second history page", Duration::from_secs(8), |screen| {
        screen
            .texts()
            .iter()
            .any(|t| t.contains(&messages().shown_commits(first_page + 100, "")))
    })
    .unwrap();
    // The list prefetches beyond its render window. The loaded tail is
    // still over one viewport away, beyond the near-end fallback.
    let loaded_height = (first_page + 100) as f32 * COMMIT_ROW_HEIGHT;
    let offset = loaded_height - 2. * rows.size.height.0 - 3. * COMMIT_ROW_HEIGHT;
    app.scroll("id:commit-list", px(offset)).unwrap();
    app.wait_until("history continuation", Duration::from_secs(8), |screen| {
        screen
            .texts()
            .iter()
            .any(|t| t.contains("140") && t.contains(messages().end_of_history()))
    })
    .unwrap();
    app.press("id:branch-selector").unwrap();
    app.wait_for("role:option[review]").unwrap();
    app.press("role:option[review]").unwrap();
    app.wait_for(&format!("text:{}", messages().history_scope("review")))
        .unwrap();
    app.wait_for("text:commit 20").unwrap();
    app.press("id:branch-selector").unwrap();
    app.press(&format!("role:option[{}]", messages().all_branches()))
        .unwrap();
    app.wait_for(&format!(
        "text:{}",
        messages().history_scope(messages().all_branches())
    ))
    .unwrap();
    app.wait_for("text:commit 140").unwrap();
    assert_eq!(
        command(&git, root, &["branch", "--show-current"]),
        b"main\n"
    );
}

#[component]
fn ReplacedRepository(props: RepoProps) -> impl IntoElement {
    let ui = crate::native::test_ui();
    let (permit, stopped) = async_channel::bounded::<()>(1);
    let (started, running) = async_channel::bounded(1);
    let read_status = signal("starting");
    ui.workbench.read(
        async move {
            started.send(()).await.unwrap();
            let _permit = permit;
            futures_lite::future::pending::<()>().await;
        },
        |_| panic!("retired read published a result"),
    );
    spawn(async move {
        running.recv().await.unwrap();
        let git = Git {
            executable: props.git_path.into(),
            version: String::new(),
        };
        ui.workbench.open(ui, git, props.root.into());
        if stopped.recv().await.is_err() {
            read_status.set("old read dropped");
        }
    });
    view()
        .child(text(move || read_status.get()))
        .child(text(move || {
            if ui.workbench.has_repo() {
                "replacement opened"
            } else {
                "opening"
            }
        }))
}

#[test]
fn opening_another_project_drops_an_inflight_read() {
    let (directory, git) = fixture(1);
    let props = RepoProps {
        root: directory.path().display().to_string(),
        git_path: git.executable.display().to_string(),
    };
    let config = EngineConfig::new(nsh_testing::windowed_root_with::<ReplacedRepository>(
        move || props.clone(),
    ));
    let mut app = Headless::start(config).unwrap();
    app.wait_for("text:old read dropped").unwrap();
    app.wait_for("text:replacement opened").unwrap();
}

#[derive(Clone, PartialEq, Props)]
struct SwitchProps {
    initial: String,
    recent: Vec<String>,
    git: String,
}

#[component]
fn SwitchPreview(props: SwitchProps) -> impl IntoElement {
    let ui = crate::native::test_ui();
    ui.config.update(|c| {
        c.git_path = Some(props.git.into());
        c.recent_projects = props.recent.into_iter().map(PathBuf::from).collect();
    });
    ui.open_path(props.initial.into());
    let has_repo = computed(move || ui.workbench.has_repo());
    let seen_repository = stored(false);
    let returns_to_welcome = signal(0);
    effect(move || {
        if has_repo.get() {
            seen_repository.replace(true);
        } else if seen_repository.get() {
            returns_to_welcome.update(|n| *n += 1);
        }
    });
    let last_request = stored(None::<AbortHandle>);
    let cancelled = signal(false);
    effect(move || {
        ui.workbench.status();
        if let Some(handle) = ui.workbench.opening.with(|slot| slot.0.clone()) {
            last_request.replace(Some(handle));
        }
        cancelled.set(last_request.with(|last| last.as_ref().is_some_and(AbortHandle::is_aborted)));
    });
    view()
        .flex_1()
        .child(crate::native::title_bar::view(ui))
        .child(ui.project_content())
        .child(when(cancelled, || text("Pending open cancelled")))
        .child(text(move || {
            format!("Returns to welcome: {}", returns_to_welcome.get())
        }))
        .child(ui.notice_view())
}

#[test]
fn project_menu_keeps_the_current_workspace_until_replacement_succeeds_or_it_is_closed() {
    let (first, git) = fixture(1);
    let (second, _) = fixture(2);
    let invalid = tempfile::tempdir().unwrap();
    // Stop Git from discovering a parent repository when TEMP is inside a checkout.
    std::fs::write(invalid.path().join(".git"), "gitdir: missing\n").unwrap();
    let hook = second.path().join(".git/hooks/switch-test-monitor");
    let started = second.path().join(".git/switch-started");
    let release = second.path().join(".git/switch-release");
    // Git for Windows also runs its shell hooks under /bin/sh. Hold
    // this one repository's status read so the pending UI can be observed.
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(
        &hook,
        br"#!/bin/sh
: > .git/switch-started
n=0
while test -e .git/switch-started && test ! -e .git/switch-release && test $n -lt 120; do
    sleep 0.1
    n=$((n+1))
done
printf 'test-token\0/\0'
",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    command(
        &git,
        second.path(),
        &["config", "core.fsmonitor", ".git/hooks/switch-test-monitor"],
    );
    command(
        &git,
        second.path(),
        &["config", "core.fsmonitorHookVersion", "2"],
    );
    let args = SwitchProps {
        initial: first.path().display().to_string(),
        recent: vec![
            second.path().display().to_string(),
            invalid.path().display().to_string(),
        ],
        git: git.executable.display().to_string(),
    };
    let mut config = EngineConfig::new(nsh_testing::windowed_root_with::<SwitchPreview>(
        move || args.clone(),
    ));
    config.environment.os = nsh_core::platform::Os::Windows;
    config.viewport = size(px(1000.), px(620.));
    let mut app = Headless::start(config).unwrap();
    let choose = |app: &mut Headless, path: &std::path::Path| {
        app.press("id:project-menu").unwrap();
        // Git may expand an 8.3 temp path when it remembers the repository.
        let expected = path.canonicalize().unwrap();
        let label = app
            .screen()
            .texts()
            .into_iter()
            .find(|name| {
                let candidate = std::path::Path::new(name);
                candidate.is_absolute() && candidate.canonicalize().is_ok_and(|p| p == expected)
            })
            .expect("recent project in the menu");
        app.press(&format!("role:menuitemcheckbox[{label}]"))
            .unwrap();
    };
    app.wait_for("text:commit 1").unwrap();
    choose(&mut app, second.path());
    app.wait_for(&format!("text:{}", messages().loading_project()))
        .unwrap();
    let wait_for_hook = || {
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        while !started.exists() {
            assert!(
                std::time::Instant::now() < deadline,
                "Git did not enter the test hook"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for_hook();
    // Always release the child before checking assertions, even on a regression.
    let pending = app.screen();
    std::fs::write(&release, []).unwrap();
    assert!(pending.shows("commit 1"));
    assert!(pending.shows(&first.path().file_name().unwrap().to_string_lossy()));
    assert!(pending.shows("Returns to welcome: 0"));
    assert!(!pending.shows(messages().welcome()));
    app.wait_for("text:commit 2").unwrap();
    choose(&mut app, invalid.path());
    app.wait_for("role:alert").unwrap();
    assert!(app.shows("commit 2"));
    assert!(app.shows(&second.path().file_name().unwrap().to_string_lossy()));
    assert!(app.shows("Returns to welcome: 0"));
    choose(&mut app, first.path());
    let original_title = format!(
        "role:button[{}]",
        first.path().file_name().unwrap().to_string_lossy()
    );
    app.wait_for(&original_title).unwrap();
    std::fs::remove_file(&started).unwrap();
    std::fs::remove_file(&release).unwrap();
    choose(&mut app, second.path());
    app.wait_for(&format!("text:{}", messages().loading_project()))
        .unwrap();
    wait_for_hook();
    app.press("id:project-menu").unwrap();
    app.press(&format!("text:{}", messages().close_project()))
        .unwrap();
    std::fs::write(&release, []).unwrap();
    app.wait_for("text:Pending open cancelled").unwrap();
    app.wait_for(&format!("text:{}", messages().welcome()))
        .unwrap();
    app.wait_for("text:Returns to welcome: 1").unwrap();
    app.wait_for_gone("id:project-menu", Duration::from_secs(2))
        .unwrap();
}
