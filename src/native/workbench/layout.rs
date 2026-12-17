use super::*;
use crate::native::{
    title_bar::{Icon, hint, hint_text, icon},
    tr,
};
use nsh_base::{
    SelectEvent, SelectItem, SelectValue, h_resizable, input, menu, menu_item, resizable_panel,
    select, tab, tabs, theme, v_resizable,
};

fn selector_popup_width(maximum: f32) -> impl Fn() -> Points + Clone {
    let window_ref = nsh_core::element::desktop::current_window();
    move || {
        let width = window_ref
            .state()
            .map_or_else(|| window().width, |state| state.content_bounds.size.width);
        let insets = safe_area();
        px((width.0 - insets.left.0 - insets.right.0 - 16.).clamp(0., maximum))
    }
}

impl Workbench {
    pub(in crate::native) fn view(self, ui: Ui) -> impl IntoElement {
        let config = ui.config.get_untracked();
        view()
            .flex_1()
            .min_h(px(0.))
            .min_w(px(0.))
            .bg(move || theme().background)
            .child(
                h_resizable()
                    .flex_1()
                    .min_h(px(0.))
                    .handle_class("w-px bg-border group-active:bg-primary")
                    .child(
                        resizable_panel()
                            .size(px(config.file_panel_width.clamp(200., 460.)))
                            .size_range(px(200.)..px(460.))
                            .fixed(true)
                            .on_resize(move |width: &Points| {
                                ui.config.update(|c| c.file_panel_width = width.0);
                                ui.save();
                            })
                            .child(self.sidebar(ui)),
                    )
                    .child(
                        resizable_panel().min_size(px(220.)).child(
                            v_resizable()
                                .flex_1()
                                .handle_class("h-px bg-border group-active:bg-primary")
                                .child(resizable_panel().min_size(px(90.)).child(self.history(ui)))
                                .child(
                                    resizable_panel()
                                        .visible(move || ui.detail.open())
                                        .size(px(config.detail_panel_height))
                                        .min_size(px(130.))
                                        .on_resize(move |height: &Points| {
                                            ui.config.update(|c| c.detail_panel_height = height.0);
                                            ui.save();
                                        })
                                        .child(when(
                                            move || ui.detail.open(),
                                            move || ui.detail.view(),
                                        )),
                                ),
                        ),
                    ),
            )
    }

    fn history_summary(self) -> String {
        let Some(repo) = self.repository.get() else {
            return String::new();
        };
        let note = if !self.history_query.get().is_empty() {
            messages().search_loaded()
        } else if repo.history_pending {
            messages().new_history()
        } else if repo.history_complete {
            messages().end_of_history()
        } else {
            ""
        };
        let count = self.filtered().map_or(repo.commits.len(), |f| f.len());
        messages().shown_commits(count, note)
    }

    pub(in crate::native) fn title_controls(self, ui: Ui) -> impl IntoElement {
        let branch_items = move || {
            let mut list = vec![
                SelectItem::new("HEAD", messages().current_branch()),
                SelectItem::new("ALL", messages().all_branches()),
            ];
            if let Some(repo) = self.repository.get() {
                if let HistoryScope::Branch(reference) = &repo.history_scope
                    && let Some(name) = reference.strip_prefix("refs/heads/")
                    && name != repo.branch
                {
                    list.push(SelectItem::new(
                        format!("checkout:{name}"),
                        format!("{} {name}", messages().switch()),
                    ));
                }
                list.extend(repo.branches.iter().map(|b| {
                    let (prefix, group) = if b.remote {
                        ("refs/remotes/", messages().remote_branches())
                    } else {
                        ("refs/heads/", messages().local_branches())
                    };
                    SelectItem::new(format!("{prefix}{}", b.name), b.name.clone()).group(group)
                }));
            }
            list
        };
        let branch_name = move || {
            self.repository.with(|r| {
                r.as_ref()
                    .map_or_else(String::new, |r| r.branch_label().to_owned())
            })
        };
        let popup_width = selector_popup_width(340.);
        let branch = select()
            .items(branch_items)
            .searchable(true)
            .search_placeholder(messages().search_branches())
            .accessibility_label(move || Some(SharedString::from(branch_name())))
            .open(move || Some(self.branches_open.get()))
            .on_open_change(move |e: &SelectEvent| {
                if let SelectEvent::OpenChange(open, _) = e {
                    self.branches_open.set(*open);
                }
            })
            .margin(px(8.))
            .popup_class("bg-popover border border-border rounded-md p-1")
            // Select sets the popup width to its trigger. Matching limits keep
            // the menu wide enough for labels and inside the window on resize.
            .popup_style(move |s| s.min_w(popup_width.clone()).max_w(popup_width))
            .item_class("text-foreground text-sm px-2 py-1 focus:bg-accent selected:bg-muted")
            .render_item(|entry: &nsh_base::SelectEntry| text(entry.title.clone()).truncate())
            .group_class("text-muted-foreground text-xs px-2")
            .search_class("h-8 text-foreground px-2")
            .value(move || {
                let val = self.repository.with(|r| {
                    r.as_ref()
                        .map_or("HEAD".into(), |r| match &r.history_scope {
                            HistoryScope::Head => "HEAD".into(),
                            HistoryScope::All => "ALL".into(),
                            HistoryScope::Branch(b) => b.clone(),
                        })
                });
                SelectValue::from(val)
            })
            .trigger(
                view()
                    .test_id("branch-selector")
                    .h(px(28.))
                    .max_w(px(185.))
                    .px(px(8.))
                    .gap(px(5.))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .hover(|s| s.bg(theme().accent))
                    .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                    .tooltip(hint(
                        text(branch_name)
                            .text_size(px(12.))
                            .text_color(move || theme().popover_foreground),
                    ))
                    .child(icon(Icon::Branch, 15.))
                    .child(
                        text(branch_name)
                            .truncate()
                            .text_size(px(13.))
                            .text_color(move || theme().foreground),
                    )
                    .child(icon(Icon::ChevronDown, 12.)),
            )
            .on_change(move |value: &Option<SharedString>| {
                if let Some(value) = value {
                    if let Some(name) = value.strip_prefix("checkout:") {
                        self.switch(ui, name.to_owned());
                        return;
                    }
                    let scope = match value.as_str() {
                        "HEAD" => HistoryScope::Head,
                        "ALL" => HistoryScope::All,
                        b => HistoryScope::Branch(b.to_owned()),
                    };
                    self.browse(ui, scope);
                }
            });
        view()
            .flex_row()
            .items_center()
            .gap(px(10.))
            .min_w(px(0.))
            .window_drag(false)
            .child(when(
                move || {
                    self.repository
                        .with(|r| r.as_ref().is_some_and(|r| r.has_other_worktrees))
                },
                move || self.worktree_selector(ui),
            ))
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .h(px(28.))
                    .min_w(px(0.))
                    .overflow_hidden()
                    .rounded(px(4.))
                    .bg(move || theme().muted)
                    .child(branch)
                    .child(
                        text(move || {
                            self.repository.with(|r| {
                                let Some(repo) = r else { return String::new() };
                                match &repo.tracking {
                                    Some(upstream) => match upstream.counts {
                                        Some((ahead, behind)) => {
                                            format!("{}  ↑{} ↓{}", upstream.upstream, ahead, behind)
                                        }
                                        None => format!("{}  ↑— ↓—", upstream.upstream),
                                    },
                                    None => tr("未设置上游", "No upstream"),
                                }
                            })
                        })
                        .max_w(px(260.))
                        .px(px(8.))
                        .border_l_1()
                        .border_color(move || theme().border)
                        .tooltip(
                            nsh_base::tooltip()
                                .bg(move || theme().popover)
                                .rounded(px(4.))
                                .p(px(6.))
                                .child(
                                    text(move || {
                                        self.repository.with(|r| {
                                            match r.as_ref().and_then(|r| r.tracking.as_ref()) {
                                                Some(t) if t.counts.is_none() => {
                                                    messages().upstream_missing().to_owned()
                                                }
                                                Some(t) => t.upstream.clone(),
                                                None => tr(
                                                    "当前分支没有上游跟踪关系",
                                                    "This branch has no upstream",
                                                ),
                                            }
                                        })
                                    })
                                    .text_size(px(12.))
                                    .text_color(move || theme().popover_foreground),
                                ),
                        )
                        .truncate()
                        .text_size(px(12.))
                        .text_color(move || theme().muted_foreground),
                    ),
            )
    }
    fn worktree_selector(self, ui: Ui) -> impl IntoElement {
        // Paths are the option identities across asynchronous status refreshes.
        // Git may return a path whose bytes cannot be used as its display label.
        fn key(path: &std::path::Path) -> String {
            use bstr::ByteSlice;
            path.as_os_str()
                .as_encoded_bytes()
                .escape_bytes()
                .to_string()
        }
        let current = computed(move || self.project_root());
        let popup_width = selector_popup_width(520.);
        select()
            .items(move || {
                self.worktrees.with(|trees| {
                    trees.iter().map(|tree| {
                        SelectItem::new(key(&tree.path), tree.path.display().to_string())
                            .disabled(!tree.available)
                    }).collect::<Vec<_>>()
                })
            })
            .value(move || {
                let selected = current.with(|path| {
                    self.worktrees.with(|trees| {
                        trees.iter()
                            .find(|tree| Some(&tree.path) == path.as_ref())
                            .map(|tree| key(&tree.path).into())
                    })
                });
                SelectValue::Controlled(selected)
            })
            .open(move || Some(self.worktrees_open.get()))
            .on_open_change(move |event: &SelectEvent| {
                if let SelectEvent::OpenChange(open, _) = event {
                    self.set_worktree_menu(ui, *open);
                }
            })
            .accessibility_label(messages().worktrees())
            .trigger(
                view()
                    .test_id("worktree-selector")
                    .h(px(28.))
                    .px(px(8.))
                    .gap(px(5.))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .rounded(px(4.))
                    .bg(move || theme().muted)
                    .hover(|s| s.bg(theme().accent))
                    .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                    .child(text(messages().worktrees()).text_size(px(13.)).text_color(move || theme().foreground))
                    .child(icon(Icon::ChevronDown, 12.)),
            )
            .align(Align::Start)
            .offset(px(4.))
            .margin(px(8.))
            .popup_class("bg-popover border border-border rounded-md p-1")
            .popup_style(move |s| s.min_w(popup_width.clone()).max_w(popup_width))
            .item_class("h-11 px-2 justify-center rounded focus:bg-accent selected:bg-muted disabled:opacity-50")
            .render_item(move |entry: &nsh_base::SelectEntry| {
                let index = entry.index as usize;
                let title = entry.title.clone();
                let status = self.worktrees.with_untracked(|trees| {
                    trees.get(index).map(|tree| self.worktree_row_status(tree))
                }).unwrap_or_else(|| signal(None));
                let checked = move || current.with(|path| {
                    self.worktrees.with(|trees| {
                        trees.get(index).is_some_and(|tree| Some(&tree.path) == path.as_ref())
                    })
                });
                let description = move || self.worktrees.with(|trees| {
                    trees.get(index).map_or_else(String::new, |tree| {
                        format!("{} · {}", tree.branch, tree.status_label(status.get().as_ref()))
                    })
                });
                view()
                    .test_id(&format!("worktree-row-{index}"))
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .w_full()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .tooltip(hint(hint_text(title.to_string())))
                    .child(icon(Icon::Check, 14.).opacity(move || if checked() { 1_f32 } else { 0_f32 }))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .child(
                                text(title)
                                    .test_id(&format!("worktree-path-{index}"))
                                    .truncate()
                                    .text_size(px(14.))
                                    .text_color(move || theme().foreground),
                            )
                            .child(
                                text(description)
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(move || theme().muted_foreground),
                            ),
                    )
            })
            .on_change(move |value: &Option<SharedString>| {
                let Some(value) = value else { return };
                let path = self.worktrees.with_untracked(|trees| {
                    trees.iter()
                        .find(|tree| tree.available && key(&tree.path) == value.as_str())
                        .map(|tree| tree.path.clone())
                });
                if let Some(path) = path {
                    ui.open_path(path);
                }
            })
    }

    fn sidebar(self, ui: Ui) -> impl IntoElement {
        let section = move |stash: bool| {
            segmented_tab(
                move || {
                    self.repository.with(|r| {
                        if stash {
                            messages().stash_tab(r.as_ref().map_or(0, |r| r.stashes.len()))
                        } else {
                            messages().changes_tab(r.as_ref().map_or(0, |r| r.changes.len()))
                        }
                    })
                },
                move || self.stash_tab.get() == stash,
                move || self.stash_tab.set(stash),
            )
        };
        view()
            .flex_1()
            .min_h(px(0.))
            .bg(move || theme().sidebar)
            .child(
                view()
                    .h(px(40.))
                    .flex_shrink_0()
                    .px(px(8.))
                    .justify_center()
                    .border_b_1()
                    .border_color(move || theme().border)
                    .child(
                        tabs()
                            .flex_row()
                            .h(px(28.))
                            .w(px(190.))
                            .p(px(2.))
                            .rounded(px(4.))
                            .bg(move || theme().muted)
                            .child(section(false))
                            .child(section(true)),
                    ),
            )
            .child(dynamic(move || {
                let repo = self.repository.get()?;
                let mut messages: Vec<_> = repo
                    .operation_states
                    .iter()
                    .map(ToString::to_string)
                    .collect();
                if let Some(error) = &repo.worktree_error {
                    messages.push(error.to_string());
                }
                (!messages.is_empty()).then(|| {
                    text(messages.join(" · "))
                        .text_size(px(12.))
                        .px(px(8.))
                        .py(px(4.))
                        .text_color(move || theme().destructive)
                })
            }))
            .child(when(move || !self.stash_tab.get(), move || self.files(ui)))
            .child(when(move || self.stash_tab.get(), move || self.stashes(ui)))
    }

    pub(super) fn history(self, ui: Ui) -> impl IntoElement {
        let mut options = menu()
            .trigger(
                view()
                    .test_id("history-display")
                    .role(AccessibilityRole::Button)
                    .label(messages().history_display())
                    .size(px(28.))
                    .rounded(px(4.))
                    .hover(|s| s.bg(theme().accent))
                    .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                    .tooltip(hint(hint_text(messages().history_display())))
                    .items_center()
                    .justify_center()
                    .child(icon(Icon::More, 16.)),
            )
            .offset(px(4.))
            .popup_class(
                "bg-popover text-popover-foreground border border-border rounded-md p-1 shadow-md",
            );
        use crate::config::HistoryDisplay;
        type HistoryOption = (
            &'static str,
            fn(&HistoryDisplay) -> bool,
            fn(&mut HistoryDisplay),
        );
        let toggles: [HistoryOption; 4] = [
            (messages().show_hash(), |d| d.hash, |d| d.hash = !d.hash),
            (messages().show_tags(), |d| d.tags, |d| d.tags = !d.tags),
            (
                messages().show_branches(),
                |d| d.branches,
                |d| d.branches = !d.branches,
            ),
            (
                messages().metadata_after(),
                |d| d.metadata_after,
                |d| d.metadata_after = !d.metadata_after,
            ),
        ];
        for (label, checked, toggle) in toggles {
            options = options.child(
                menu_item()
                    .accessibility_label(label)
                    .checked(move || Some(ui.config.with(|c| checked(&c.history_display))))
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .rounded(px(4.))
                    .px_2()
                    .py_1()
                    .hover(|s| s.bg(theme().accent))
                    .focus(|s| s.bg(theme().accent))
                    .indicator_style(|s| s.size(px(14.)).opacity(0.).checked(|s| s.opacity(1.)))
                    .indicator(icon(Icon::Check, 14.))
                    .child(text(label).text_size(px(13.)))
                    .on_select(move || {
                        ui.config.update(|c| toggle(&mut c.history_display));
                        ui.save();
                    }),
            );
        }
        let mode = move |graph: bool| {
            segmented_tab(
                move || {
                    if graph {
                        messages().graph().to_owned()
                    } else {
                        tr("列表", "List")
                    }
                },
                move || ui.config.with(|c| c.history_display.graph == graph),
                move || {
                    if ui
                        .config
                        .with_untracked(|c| c.history_display.graph != graph)
                    {
                        ui.config.update(|c| c.history_display.graph = graph);
                        ui.save();
                    }
                },
            )
        };
        let header_label = |s: String| {
            text(s)
                .truncate()
                .text_size(px(11.))
                .text_color(move || theme().muted_foreground)
        };
        let graph_slot = move || {
            if ui.config.with(|c| c.history_display.graph) && self.history_query.get().is_empty() {
                self.repository.with(|r| {
                    r.as_ref()
                        .map_or(0., |r| super::lists::graph_slot_width(r.graph_width))
                })
            } else {
                0.
            }
        };
        view()
            .flex_1()
            .min_h(px(0.))
            .child(
                view()
                    .test_id("history-tools")
                    .h(px(40.))
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .px(px(12.))
                    .gap(px(8.))
                    .bg(move || theme().sidebar)
                    .border_b_1()
                    .border_color(move || theme().border)
                    .child(
                        text(move || {
                            self.repository.with(|r| {
                                r.as_ref().map_or_else(String::new, |r| {
                                    messages().history_scope(r.history_scope.label())
                                })
                            })
                        })
                        .max_w(px(230.))
                        .min_w(px(0.))
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || theme().foreground),
                    )
                    .child(
                        text(move || self.history_summary())
                            .flex_1()
                            .min_w(px(0.))
                            .truncate()
                            .text_size(px(11.))
                            .text_color(move || theme().muted_foreground),
                    )
                    .child(
                        tabs()
                            .flex_row()
                            .h(px(28.))
                            .w(px(138.))
                            .flex_shrink_0()
                            .p(px(2.))
                            .rounded(px(4.))
                            .bg(move || theme().muted)
                            .child(mode(true))
                            .child(mode(false)),
                    )
                    .child(options)
                    .child(
                        view()
                            .h(px(28.))
                            .w(px(225.))
                            .min_w(px(68.))
                            .flex_row()
                            .items_center()
                            .gap(px(5.))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(move || theme().border)
                            .bg(move || theme().card)
                            .px(px(6.))
                            .child(icon(Icon::Search, 14.))
                            .child(
                                input()
                                    .test_id("history-filter")
                                    .element_ref(&self.history_field)
                                    .flex_1()
                                    .min_w(px(0.))
                                    .h_full()
                                    .text_color(move || theme().foreground)
                                    .placeholder_color(move || color(theme().muted_foreground))
                                    .text_size(px(12.))
                                    .placeholder(messages().search_history().to_owned())
                                    .value(self.history_query)
                                    .on_change(move |s: &str| self.search_history(s)),
                            )
                            .child(when(
                                move || !self.history_query.get().is_empty(),
                                move || {
                                    view()
                                        .tooltip(hint(hint_text(tr("清空搜索", "Clear search"))))
                                        .child(
                                            nsh_base::button()
                                                .accessibility_label(tr("清空搜索", "Clear search"))
                                                .size(px(18.))
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(3.))
                                                .hover(|s| s.bg(theme().accent))
                                                .focus_visible(|s| {
                                                    s.outline(px(2.)).outline_color(theme().ring)
                                                })
                                                .child(icon(Icon::Close, 12.))
                                                .on_press(move || {
                                                    self.search_history("");
                                                    self.history_field.focus();
                                                }),
                                        )
                                },
                            )),
                    ),
            )
            .child(when(
                move || !self.status.get().is_empty(),
                move || {
                    text(move || self.status.get())
                        .role(AccessibilityRole::Status)
                        .text_size(px(12.))
                        .px(px(12.))
                        .py(px(4.))
                        .text_color(move || theme().muted_foreground)
                },
            ))
            .child(
                view()
                    .test_id("history-columns")
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .px(px(12.))
                    .border_b_1()
                    .border_color(move || theme().border)
                    .child(view().w(move || px(graph_slot())).flex_shrink_0())
                    .child(
                        header_label(messages().commit_message().to_owned())
                            .flex_1()
                            .min_w(px(0.))
                            .mr(px(12.)),
                    )
                    .child(
                        header_label(tr("作者", "Author"))
                            .w(px(100.))
                            .flex_shrink_0()
                            .mr(px(12.)),
                    )
                    .child(
                        header_label(tr("提交时间", "Commit time"))
                            .w(px(130.))
                            .flex_shrink_0(),
                    ),
            )
            .child(self.commits(ui))
    }

    fn search_history(self, query: &str) {
        self.history_query.set(query.to_owned());
        if !query.is_empty() {
            self.reader.with(|r| r.history_requested = false);
        }
        self.history_list
            .scroll_to_index(0, Percentage(0.), px(0.), false);
    }
}

fn segmented_tab(
    label: impl Fn() -> String + 'static,
    selected: impl Fn() -> bool + Copy + 'static,
    choose: impl Fn() + 'static,
) -> impl IntoElement {
    tab()
        .selected(selected)
        .on_press(choose)
        .flex_1()
        .h_full()
        .items_center()
        .justify_center()
        .rounded(px(3.))
        .bg(move || {
            if selected() {
                let palette = theme();
                palette.color("tab-active").unwrap_or(palette.accent)
            } else {
                theme().muted
            }
        })
        .child(text(label).text_size(px(12.)).text_color(move || {
            if selected() {
                theme().foreground
            } else {
                theme().muted_foreground
            }
        }))
}

#[cfg(test)]
mod worktree_tests {
    use super::*;
    use crate::git::history_tests::{command, fixture};
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;

    #[derive(Clone, PartialEq, Props)]
    struct Fixture {
        root: String,
        git: String,
    }

    #[component]
    fn WorktreePicker(props: Fixture) -> impl IntoElement {
        let ui = crate::native::test_ui();
        let git = Git {
            executable: props.git.into(),
            version: String::new(),
        };
        ui.git.mutate(git.clone());
        ui.workbench.open(ui, git, props.root.into());
        when(
            move || ui.workbench.has_repo(),
            move || {
                view()
                    .flex_1()
                    .child(view().flex_row().child(ui.workbench.worktree_selector(ui)))
                    .child(text(move || {
                        ui.workbench
                            .project_root()
                            .map_or_else(String::new, |p| format!("opened {}", p.display()))
                    }))
            },
        )
    }

    #[test]
    fn worktree_paths_stay_in_two_lines_and_keyboard_switches_worktrees() {
        let (dir, git) = fixture(1);
        let extra = tempfile::tempdir().unwrap();
        let linked = extra
            .path()
            .join("linked-long-worktree-directory-".repeat(3));
        command(
            &git,
            dir.path(),
            &["worktree", "add", "-b", "review", linked.to_str().unwrap()],
        );
        let unavailable = extra.path().join("z-missing");
        command(
            &git,
            dir.path(),
            &["worktree", "add", "--detach", unavailable.to_str().unwrap()],
        );
        std::fs::rename(&unavailable, extra.path().join("offline")).unwrap();
        let entries = futures_lite::future::block_on(git.worktree_entries(dir.path())).unwrap();
        let other = entries
            .iter()
            .position(|t| t.branch.to_string() == "review")
            .expect("linked worktree on the review branch");
        let other_path = entries[other].path.display().to_string();
        let current = format!("role:option[{}]", entries[0].path.display());
        let missing = entries.iter().find(|t| !t.available).unwrap();
        let missing = format!("role:option[{}]", missing.path.display());
        let props = Fixture {
            root: dir.path().display().to_string(),
            git: git.executable.display().to_string(),
        };
        let mut config = EngineConfig::new(nsh_testing::windowed_root_with::<WorktreePicker>(
            move || props.clone(),
        ));
        config.environment.os = nsh_core::platform::Os::Windows;
        config.viewport = size(px(960.), px(580.));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("id:worktree-selector").unwrap();
        app.press("id:worktree-selector").unwrap();
        let row = format!("id:worktree-row-{other}");
        let path = format!("id:worktree-path-{other}");
        app.wait_for(&row).unwrap();
        let clean = format!("text:review · {}", messages().clean_worktree());
        app.wait_for(&clean).unwrap();
        app.press_key("escape").unwrap();
        app.wait_for_gone(&row, Duration::from_secs(4)).unwrap();
        std::fs::write(linked.join("new.txt"), "changed after first scan").unwrap();
        app.press("id:worktree-selector").unwrap();
        app.wait_for(&row).unwrap();
        // Reopening the menu reuses the status from the previous opening.
        app.wait_for(&clean).unwrap();
        assert!(app.screen().selected(&current).unwrap());
        assert!(!app.screen().enabled(&missing).unwrap());
        let bounds = |app: &Headless, id| app.screen().layout(id).unwrap().unwrap().bounds;
        let trigger = bounds(&app, "id:worktree-selector");
        let wide = bounds(&app, &row);
        let line = bounds(&app, &path);
        assert!(
            wide.size.width >= px(370.) && wide.size.width <= px(520.),
            "unexpected worktree row width {:?}, trigger width {:?}",
            wide.size.width,
            trigger.size.width
        );
        assert!(wide.size.width > trigger.size.width * 2.);
        assert!(wide.size.height <= px(44.) && line.size.height <= px(22.));
        app.set_viewport(size(px(354.), px(500.))).unwrap();
        let narrow = bounds(&app, &row);
        assert!(
            narrow.size.width < wide.size.width && narrow.size.width >= px(290.),
            "worktree row width after resizing: {:?}, previously {:?}",
            narrow.size.width,
            wide.size.width
        );
        assert!(narrow.origin.x >= px(0.) && narrow.origin.x + narrow.size.width <= px(354.));
        assert!(bounds(&app, &path).size.height <= px(22.));
        app.press_key("end").unwrap();
        app.press_key("enter").unwrap();
        app.wait_for(&format!("text:opened {other_path}")).unwrap();
    }
}
