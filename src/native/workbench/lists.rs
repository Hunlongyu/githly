use super::*;
use crate::{
    config::HistoryDisplay,
    git::{ChangedFile, Commit, is_conflict_status},
    graph::GraphRow,
    native::{
        title_bar::{Icon, icon},
        tr,
    },
};
use bstr::ByteSlice;
use nsh_base::{
    OpenChangeReason, SelectValue, TooltipEvent, TreeEntry, TreeItem, button, input, theme,
    tooltip, tree,
};
use std::collections::HashMap;

const FILE_ROW_HEIGHT: f32 = 28.;
const ADDED: AdaptiveColor = AdaptiveColor::rgb(0x587c0c, 0x72c892);
const REMOVED: AdaptiveColor = AdaptiveColor::rgb(0xad0707, 0xf28772);
const MODIFIED: AdaptiveColor = AdaptiveColor::rgb(0x895503, 0xe5ba7d);

fn file_id(file: &ChangedFile) -> String {
    format!("file:{}", file.path.escape_bytes())
}

const GROUP_IDS: [&str; 2] = ["/tracked", "/untracked"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pin {
    Top,
    BelowTracked,
    Bottom,
}

// Tree owns its scroll view. Only the two group headers observe that viewport.
// A region counts as visible when it shows at least one file row's height.
fn group_region(visible: Signal<bool>, offset: f32, height: f32) -> impl IntoElement {
    cleanup(move || {
        visible.try_set(false);
    });
    list(1_usize, move |_| view().h(px(height)))
        .viewport(ListViewport::Parent)
        .estimated_item_size(px(height))
        .viewability(Viewability {
            item_visible_threshold: Some(Percentage(0.995 * FILE_ROW_HEIGHT / height)),
            ..Default::default()
        })
        .on_viewable_items_change(move |rows: &ViewableItems| visible.set(rows.viewable.is_some()))
        .absolute()
        .top(px(offset))
        .left(px(0.))
        .w(px(1.))
        .h(px(height))
        .pointer_events(PointerEvents::None)
        .accessible(false)
}

fn group_pins(visible: [bool; 4]) -> [Option<Pin>; 2] {
    let [tracked_header, tracked, untracked_header, untracked] = visible;
    let first = (!tracked_header).then_some(Pin::Top);
    let second = if first.is_some() && !tracked && (untracked || untracked_header) {
        Some(Pin::BelowTracked)
    } else if !untracked_header && !untracked {
        Some(Pin::Bottom)
    } else {
        None
    };
    [first, second]
}

fn group_label(group: usize) -> &'static str {
    if group == 0 {
        messages().tracked()
    } else {
        messages().untracked()
    }
}

// Tree owns its scroll view. Follow the hovered row outside that viewport so scrollbar
// drags, keyboard navigation and programmatic scrolling can dismiss pending hints too.
fn watch_hovered_row(hovered: Signal<Option<ElementRef>>) -> impl IntoElement {
    dynamic(move || {
        let row = hovered.get()?;
        let previous = stored(None);
        Some(
            view()
                .absolute()
                .top(px(0.))
                .size(px(0.))
                .pointer_events(PointerEvents::None)
                .accessible(false)
                .follow(Some(row))
                .on_layout(move |frame: &Bounds<Points>| {
                    let extent = (frame.origin.y, frame.size.height);
                    if previous
                        .replace(Some(extent))
                        .is_some_and(|old| old != extent)
                        && hovered.get_untracked() == Some(row)
                    {
                        hovered.set(None);
                    }
                }),
        )
    })
}

pub(in crate::native) fn file_status_badge(
    status: impl Fn() -> String + 'static,
) -> impl IntoElement {
    let mark = computed(move || {
        let status = status();
        match status.as_str() {
            "??" => ('U', ADDED),
            s if is_conflict_status(s) => ('!', REMOVED),
            s if s.contains('D') => ('D', REMOVED),
            s if s.contains('A') => ('A', ADDED),
            s => (s.trim().chars().next().unwrap_or(' '), MODIFIED),
        }
    });
    text(move || mark.get().0.to_string())
        .w(px(22.))
        .flex_shrink_0()
        .text_center()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(12.))
        .text_color(move || mark.get().1)
}

impl Workbench {
    fn file_group(self, group: usize, count: usize) -> View {
        view()
            .h(px(FILE_ROW_HEIGHT))
            .w_full()
            .px(px(12.))
            .gap(px(8.))
            .flex_row()
            .items_center()
            .bg(move || theme().muted)
            .hover(|s| s.bg(theme().sidebar_accent))
            .border_b_1()
            .border_color(move || theme().border)
            .child(dynamic(move || {
                let glyph = if self.collapsed.get()[group] {
                    Icon::ChevronRight
                } else {
                    Icon::ChevronDown
                };
                icon(glyph, 16.)
            }))
            .child(
                text(group_label(group))
                    .flex_1()
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(move || theme().foreground),
            )
            .child(
                text(count.to_string())
                    .min_w(px(22.))
                    .px(px(6.))
                    .rounded_full()
                    .text_center()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(move || theme().sidebar_accent)
                    .text_color(move || theme().sidebar_accent_foreground),
            )
    }

    pub(super) fn files(self, ui: Ui) -> impl IntoElement {
        let search_field = element_ref();
        let files = computed(move || {
            self.repository
                .with(|r| r.as_ref().map(|r| r.changes.clone()).unwrap_or_default())
        });
        let indices = computed(move || {
            files.with(|files| {
                files
                    .iter()
                    .enumerate()
                    .map(|(index, f)| (file_id(f), index))
                    .collect::<HashMap<_, _>>()
            })
        });
        let cursor = signal(None::<SharedString>);
        let choose = move |id: &SharedString| {
            cursor.set(Some(id.clone()));
            let index = indices.with_untracked(|ids| ids.get(id.as_str()).copied());
            if let Some(index) = index
                && let Some((git, repo)) = self.data()
                && let Some(f) = repo.changes.get(index)
            {
                self.selected.set(Some(Selection::File(f.path.clone())));
                ui.detail.change(git, repo, index);
            }
        };
        // A Tree owns disclosure, virtualization, roving keyboard focus and revealing
        // the selected row. File IDs encode Git's path bytes and survive status reordering.
        let groups = computed(move || {
            let query = self.file_query.get().to_lowercase();
            let mut groups = [Vec::new(), Vec::new()];
            files.with(|files| {
                for f in files.iter() {
                    let name = f.display_path();
                    if query.is_empty() || name.to_lowercase().contains(&query) {
                        groups[usize::from(f.status == "??")]
                            .push(TreeItem::new(file_id(f), name.into_owned()));
                    }
                }
            });
            groups
        });
        let counts = computed(move || groups.with(|groups| [groups[0].len(), groups[1].len()]));
        let tree_root = element_ref();
        let hovered_row = signal(None::<ElementRef>);
        let pointer = stored(None::<Point<Points>>);
        let regions = [(); 4].map(|_| signal(false));
        let boundary_mounted = signal(false);
        let untracked_mounted = signal(0_usize);
        let pins = computed(move || {
            let mut seen = regions.map(|region| region.get());
            // Outside the overscan window the second header and its probes
            // are recycled. All mounted file rows then belong to one group.
            if !boundary_mounted.get() {
                seen[3] = untracked_mounted.get() > 0;
                seen[1] = !seen[3];
            }
            group_pins(seen)
        });
        let file_list = tree()
            .element_ref(&tree_root)

            .items(move || {
                if counts.get() == [0, 0] { return Vec::new(); }
                groups.get()
                    .into_iter()
                    .enumerate()
                    .map(|(group, items)| {
                        let label = group_label(group);
                        TreeItem::new(GROUP_IDS[group], format!("{label} {}", items.len()))
                            .expandable(true)
                            .disabled(items.is_empty())
                            .children(items)
                    })
                    .collect::<Vec<_>>()
            })
            .expanded(move || {
                Some(
                    GROUP_IDS
                        .iter()
                        .zip(self.collapsed.get())
                        .filter(|(_, closed)| !closed)
                        .map(|(&id, _)| id.into())
                        .collect::<Vec<SharedString>>(),
                )
            })
            .on_expanded_change(move |ids: &Vec<SharedString>| {
                self.collapsed
                    .set(GROUP_IDS.map(|id| !ids.iter().any(|s| s.as_str() == id)))
            })
            .selected(move || {
                let id = cursor.get();
                if id.as_ref().is_some_and(|id| id.starts_with('/'))
                    || (ui.detail.open()
                        && self
                            .selected
                            .with(|s| matches!(s, Some(Selection::File(_)))))
                {
                    SelectValue::Controlled(id)
                } else {
                    SelectValue::Controlled(None)
                }
            })
            .on_selected_change(choose)
            .on_action(choose)
            .accessibility_label(messages().local_changes())
            .item_class(
                "group h-7 justify-center hover:bg-accent/60 selected:bg-accent focus:bg-accent",
            )
            .render_item(move |entry: &TreeEntry| {
                let label = entry.label.clone();
                if entry.depth == 0 {
                    let group = usize::from(entry.id.as_str() == GROUP_IDS[1]);
                    let mut header = self.file_group(group, counts.get()[group])
                        .child(group_region(regions[group * 2], 0., FILE_ROW_HEIGHT));
                    if group == 1 {
                        boundary_mounted.set(true);
                        cleanup(move || { boundary_mounted.try_set(false); });
                        header = header.child(dynamic(move || {
                            let counts = counts.get();
                            let collapsed = self.collapsed.get();
                            let mut probes = view().absolute().top(px(0.)).left(px(0.)).size(px(0.))
                                .pointer_events(PointerEvents::None).accessible(false);
                            for side in 0..2 {
                                if !collapsed[side] && counts[side] > 0 {
                                    let height = counts[side] as f32 * FILE_ROW_HEIGHT;
                                    let offset = if side == 0 { -height } else { FILE_ROW_HEIGHT };
                                    probes = probes.child(group_region(regions[side * 2 + 1], offset, height));
                                }
                            }
                            probes
                        }));
                    }
                    return header
                        .opacity(move || if pins.get()[group].is_some() { 0_f32 } else { 1_f32 })
                        .into_element();
                }
                let id = entry.id.clone();
                let file = indices
                    .with_untracked(|ids| ids.get(id.as_str()).copied())
                    .and_then(|i| files.with_untracked(|files| files.get(i).cloned()));
                let Some(f) = file else {
                    return text(label).into_element();
                };
                let (parent, name) = label.rsplit_once('/').unwrap_or(("/", &label));
                let status = computed(move || {
                    indices
                        .with(|ids| ids.get(id.as_str()).copied())
                        .and_then(|i| files.with(|files| files.get(i).map(|f| f.status.clone())))
                        .unwrap_or_default()
                });
                let display_path = self.repository.with_untracked(|repo| {
                    repo.as_ref().map_or_else(
                        || label.to_string(),
                        |repo| repo.root.join(label.as_str()).display().to_string(),
                    )
                });
                let selected_path = f.path.clone();
                if f.status == "??" {
                    untracked_mounted.update(|count| *count += 1);
                    cleanup(move || {
                        if let Some(count) = untracked_mounted.try_get() {
                            untracked_mounted.try_set(count - 1);
                        }
                    });
                }
                let row = element_ref();
                let hint_request = signal(None::<OpenChangeReason>);
                let tip = tooltip()
                    .open(move || Some(match hint_request.get() {
                        Some(OpenChangeReason::Hover) => hovered_row.get() == Some(row),
                        reason => reason.is_some(),
                    }))
                    .on_open_change(move |event: &TooltipEvent| {
                        if let TooltipEvent::OpenChange(open, reason) = event {
                            hint_request.set(open.then_some(*reason));
                        }
                    })
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().popover)
                    .child(text(move || {
                        status.with(|s| {
                            if s == "MM" {
                                format!(
                                    "{display_path}\nMM  {}",
                                    tr("有已暂存和未暂存的修改", "Staged and unstaged changes"),
                                )
                            } else if is_conflict_status(s) {
                                format!("{display_path}\n{s}  {}", tr("合并冲突", "Merge conflict"))
                            } else if s.len() == 2 && s != "??" {
                                format!(
                                    "{display_path}\n{}  {}",
                                    s.replace(' ', "·"),
                                    tr(
                                        "左位为暂存区状态，右位为工作区状态",
                                        "Left: index status. Right: working tree status.",
                                    ),
                                )
                            } else {
                                display_path.clone()
                            }
                        })
                    })
                    .text_size(px(12.))
                    .text_color(move || theme().popover_foreground));
                view()
                    .element_ref(&row)
                    .on_mouse_move(move |event: &MouseEvent| {
                        let point = Some(event.page_position);
                        // Scrolling can put a new row under a completely stationary pointer.
                        if pointer.replace(point) != point && event.pressed_button.is_none() {
                            hovered_row.set(Some(row));
                        }
                    })
                    .on_mouse_leave(move |event: &MouseEvent| {
                        if hovered_row.get_untracked() == Some(row) {
                            hovered_row.set(None);
                        }
                        if pointer.get().is_some_and(|last| last != event.page_position) {
                            pointer.replace(None);
                        }
                        if hint_request.get_untracked() == Some(OpenChangeReason::Hover) {
                            hint_request.set(None);
                        }
                    })
                    .flex_row()
                    .w_full()
                    .h(px(FILE_ROW_HEIGHT))
                    .px(px(12.))
                    .gap(px(8.))
                    .items_center()
                    .overflow_hidden()
                    .border_l(px(2.))
                    .border_l_color(move || {
                        if ui.detail.open()
                            && self.selected.with(|s| matches!(s, Some(Selection::File(path)) if *path == selected_path))
                        {
                            theme().ring
                        } else {
                            AdaptiveColor::TRANSPARENT
                        }
                    })
                    .tooltip(tip)
                    .child(file_status_badge(move || status.get()))
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(8.))
                            .overflow_hidden()
                            .child(
                                text(name.to_owned())
                                    .max_w(relative(0.65))
                                    .flex_shrink_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(move || theme().foreground),
                            )
                            .child(
                                text(parent.to_owned())
                                    .min_w(px(0.))
                                    .flex_1()
                                    .truncate()
                                    .text_size(px(12.))
                                    .text_color(move || theme().muted_foreground),
                            ),
                    )
                    .child(dynamic(move || {
                        self.stats.with(|s| {
                            let mut counts = view().flex_row().flex_shrink_0().gap(px(4.));
                            if let Some((added, removed)) = s
                                .as_ref()
                                .and_then(|s| s.files.get(&f.path))
                                .copied()
                                .flatten()
                            {
                                counts = counts
                                    .child(
                                        text(format!("+{added}"))
                                            .text_size(px(12.))
                                            .text_color(ADDED),
                                    )
                                    .child(
                                        text(format!("−{removed}"))
                                            .text_size(px(12.))
                                            .text_color(REMOVED),
                                    );
                            } else {
                                let pending = s.is_none() && self.statistics_error.get().is_empty();
                                counts = counts.child(
                                    text(if pending { "…" } else { "—" })
                                        .text_size(px(12.))
                                        .text_color(move || theme().muted_foreground),
                                );
                            }
                            counts
                        })
                    }))
                    .into_element()
            })
            .empty(
                text(move || {
                    if self.file_query.get().is_empty() {
                        messages().clean_worktree().to_owned()
                    } else {
                        tr("没有匹配的文件", "No matching files")
                    }
                })
                .p(px(8.))
                .text_size(px(12.))
                .text_color(move || theme().muted_foreground),
            )
            .flex_1()
            .min_h(px(0.));
        view()
            .flex_1()
            .min_h(px(0.))
            .child(
                view()
                    .h(px(28.))
                    .flex_shrink_0()
                    .flex_row()
                    .items_center()
                    .gap(px(5.))
                    .mx(px(8.))
                    .my(px(6.))
                    .px(px(6.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(move || theme().border)
                    .bg(move || theme().card)
                    .child(icon(Icon::Search, 14.))
                    .child(
                        input()
                            .test_id("file-filter")
                            .element_ref(&search_field)
                            .h_full()
                            .min_w(px(0.))
                            .flex_1()
                            .text_color(move || theme().foreground)
                            .placeholder_color(move || color(theme().muted_foreground))
                            .text_size(px(12.))
                            .placeholder(messages().filter_paths().to_owned())
                            .value(self.file_query)
                            .on_change(move |s: &str| self.file_query.set(s.to_owned())),
                    )
                    .child(when(
                        move || !self.file_query.get().is_empty(),
                        move || {
                            let label = tr("清除路径筛选", "Clear path filter");
                            button()
                                .size(px(18.))
                                .flex_shrink_0()
                                .items_center()
                                .justify_center()
                                .accessibility_label(label.clone())
                                .tooltip(
                                    tooltip()
                                        .rounded(px(4.))
                                        .border_1()
                                        .border_color(move || theme().border)
                                        .bg(move || theme().popover)
                                        .px(px(8.))
                                        .py(px(4.))
                                        .child(
                                            text(label)
                                                .text_size(px(12.))
                                                .text_color(move || theme().popover_foreground),
                                        ),
                                )
                                .child(icon(Icon::Close, 12.))
                                .on_press(move |_: &()| {
                                    self.file_query.set(String::new());
                                    search_field.focus();
                                })
                        },
                    )),
            )
            .child(dynamic(move || {
                if files.with(|files| files.is_empty()) {
                    return None;
                }
                let summary = self.stats.with(|s| match s {
                    Some(s) if s.added == 0 && s.removed == 0 => s
                        .incomplete
                        .then(|| tr("部分文件无文本统计", "Some files have no line counts")),
                    Some(s) => Some(format!(
                        "+{} −{}{}",
                        s.added,
                        s.removed,
                        if s.incomplete {
                            messages().partial_stats_suffix()
                        } else {
                            ""
                        }
                    )),
                    None if self.statistics_error.get().is_empty() => {
                        Some(messages().calculating_stats().into())
                    }
                    None => Some(messages().stats_unavailable().into()),
                })?;
                Some(
                    text(summary)
                        .px(px(12.))
                        .pb(px(4.))
                        .flex_shrink_0()
                        .text_size(px(12.))
                        .text_color(move || theme().muted_foreground),
                )
            }))
            .child({
                let mut area = view()
                    .test_id("file-tree-area")
                    // Observe the wheel outside Tree so its native scroll view keeps the event.
                    .on_wheel(move |event: &WheelEvent| {
                        pointer.replace(Some(event.page_position));
                        hovered_row.set(None);
                    })
                    .on_mouse_leave(move |_: &MouseEvent| {
                        pointer.replace(None);
                        hovered_row.set(None);
                    })
                    .relative()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_hidden()
                    .child(file_list)
                    .child(watch_hovered_row(hovered_row));
                for group in 0..2 {
                    area = area.child(dynamic(move || {
                        if counts.get() == [0, 0] {
                            return None;
                        }
                        let pin = pins.get()[group]?;
                        let count = counts.get()[group];
                        let mut header = button()
                            .test_id(if group == 0 {
                                "pinned-tracked"
                            } else {
                                "pinned-untracked"
                            })
                            .accessibility_label(format!("{} {count}", group_label(group)))
                            .disabled(count == 0)
                            .absolute()
                            .left(px(0.))
                            .right(px(0.))
                            .h(px(FILE_ROW_HEIGHT))
                            .child(self.file_group(group, count))
                            .on_press(move |_: &()| {
                                cursor.set(Some(GROUP_IDS[group].into()));
                                self.collapsed
                                    .update(|groups| groups[group] = !groups[group]);
                                tree_root.focus();
                            });
                        header = match pin {
                            Pin::Top => header.top(px(0.)),
                            Pin::BelowTracked => header.top(px(FILE_ROW_HEIGHT)),
                            Pin::Bottom => header.bottom(px(0.)),
                        };
                        Some(header)
                    }));
                }
                area
            })
    }

    pub(super) fn stashes(self, ui: Ui) -> impl IntoElement {
        let count = computed(move || {
            self.repository
                .with(|r| r.as_ref().map_or(0, |r| r.stashes.len()))
        });
        view()
            .flex_1()
            .min_h(px(0.))
            .child(when(
                move || count.get() == 0,
                || {
                    view()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .child(
                            icon(Icon::Archive, 22.).text_color(move || theme().muted_foreground),
                        )
                        .child(
                            text(messages().no_stashes())
                                .text_size(px(14.))
                                .text_color(move || theme().muted_foreground),
                        )
                },
            ))
            .child(when(
                move || count.get() > 0,
                move || {
                    list(count, move |at| {
                        dynamic(move || {
                            let repo = self.repository.get()?;
                            let s = repo.stashes.get(at.index())?;
                            let key = Selection::Stash(s.id.clone());
                            let id = s.id.clone();
                            let selected = key.clone();
                            Some(
                                button()
                                    .h(px(48.))
                                    .px(px(8.))
                                    .justify_center()
                                    .bg(move || {
                                        if ui.detail.open()
                                            && self.selected.with(|s| s.as_ref() == Some(&selected))
                                        {
                                            theme().accent
                                        } else {
                                            theme().background
                                        }
                                    })
                                    .child(
                                        text(s.subject.clone())
                                            .truncate()
                                            .text_size(px(13.))
                                            .text_color(move || theme().foreground),
                                    )
                                    .child(
                                        text(format!("{}  {}", s.selector, s.date))
                                            .truncate()
                                            .text_size(px(11.))
                                            .text_color(move || theme().muted_foreground),
                                    )
                                    .on_press(move |_: &()| {
                                        if let Some(git) = self.git.get() {
                                            self.selected.set(Some(key.clone()));
                                            ui.detail.stash(git, repo.root.clone(), id.clone());
                                        }
                                    }),
                            )
                        })
                    })
                    .flex_1()
                    .estimated_item_size(px(48.))
                },
            ))
    }

    pub(super) fn commits(self, ui: Ui) -> impl IntoElement {
        let focus = element_ref();
        let focused = signal(false);
        let cursor = stored(None::<(usize, String)>);
        effect(move || {
            if !focused.get() {
                return;
            }
            for key in ["up", "down", "home", "end"] {
                on_key_with(
                    key,
                    KeyOptions {
                        when: nsh_core::keymap::When::NotEditing,
                        for_focus: true,
                        repeat: true,
                        ..Default::default()
                    },
                    move |_| {
                        let Some((git, repo)) = self.data() else {
                            return;
                        };
                        let filtered = untracked(|| self.filtered());
                        let count = filtered.as_ref().map_or(repo.commits.len(), |v| v.len());
                        if count == 0 {
                            return;
                        }
                        let current = cursor.with(|p| {
                            p.as_ref().and_then(|(index, id)| {
                                let at = if repo.commits.get(*index).is_some_and(|c| c.id == *id) {
                                    *index
                                } else {
                                    repo.commits.iter().position(|c| c.id == *id)?
                                };
                                filtered
                                    .as_ref()
                                    .map_or(Some(at), |v| v.binary_search(&at).ok())
                            })
                        });
                        let target = match key {
                            "home" => 0,
                            "end" => count - 1,
                            "up" => current.unwrap_or(0).saturating_sub(1),
                            _ => current.map_or(0, |i| (i + 1).min(count - 1)),
                        };
                        let index = filtered.as_ref().map_or(target, |v| v[target]);
                        let Some(commit) = repo.commits.get(index) else {
                            return;
                        };
                        cursor.replace(Some((index, commit.id.clone())));
                        self.selected
                            .set(Some(Selection::Commit(commit.id.clone())));
                        ui.detail.commit(git, repo.root.clone(), commit.clone());
                        let viewport = self.reader.with(|r| r.viewport);
                        if viewport.is_none_or(|(start, end)| target < start || target > end) {
                            let align = if viewport.is_some_and(|(_, end)| target > end) {
                                1.
                            } else {
                                0.
                            };
                            self.history_list.scroll_to_index(
                                target as u32,
                                Percentage(align),
                                px(0.),
                                false,
                            );
                        }
                    },
                );
            }
        });
        let list = list(
            move || match self.filtered() {
                Some(indices) => indices.len(),
                None => self
                    .repository
                    .with(|r| r.as_ref().map_or(0, |r| r.commits.len())),
            },
            move |at| {
                dynamic(move || {
                    let repo = self.repository.get()?;
                    let row = at.index();
                    let i = self.filtered().map_or(Some(row), |f| f.get(row).copied())?;
                    let commit = repo.commits.get(i)?.clone();
                    let options = ui.config.with(|config| config.history_display.clone());
                    let mut row = button()
                        .h(px(COMMIT_ROW_HEIGHT))
                        .w_full()
                        .px(px(12.))
                        .flex_row()
                        .items_center()
                        .overflow_hidden();
                    if options.graph && self.history_query.with(String::is_empty) {
                        let mut slot = view()
                            .w(px(graph_slot_width(repo.graph_width)))
                            .h_full()
                            .flex_shrink_0()
                            .overflow_hidden();
                        if let Some(graph) = repo.graph.get(i) {
                            slot = slot.child(graph_cell(graph));
                        }
                        row = row.child(slot);
                    }
                    let key = Selection::Commit(commit.id.clone());
                    let selected_id = commit.id.clone();
                    let selected = computed(move || {
                        ui.detail.open()
                            && self.selected.with(
                                |s| matches!(s, Some(Selection::Commit(id)) if *id == selected_id),
                            )
                    });
                    Some(
                        row.bg(move || {
                            if selected.get() {
                                theme().accent
                            } else {
                                theme().background
                            }
                        })
                        .hover(move |s| {
                            s.bg(move || {
                                if selected.get() {
                                    theme().accent
                                } else {
                                    theme().muted
                                }
                            })
                        })
                        .child(commit_title(&commit, &options))
                        .child(
                            text(commit.author.clone())
                                .w(px(100.))
                                .flex_shrink_0()
                                .mr(px(12.))
                                .truncate()
                                .text_size(px(11.))
                                .text_color(move || theme().muted_foreground),
                        )
                        .child(
                            text(commit.date.clone())
                                .w(px(130.))
                                .flex_shrink_0()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(move || theme().muted_foreground),
                        )
                        .on_press(move |_: &()| {
                            if let Some(git) = self.git.get() {
                                focus.focus();
                                cursor.replace(Some((i, commit.id.clone())));
                                self.selected.set(Some(key.clone()));
                                ui.detail.commit(git, repo.root.clone(), commit.clone());
                            }
                        }),
                    )
                })
            },
        )
        .test_id("commit-list")
        .element_ref(&self.history_list)
        .on_viewable_items_change(move |event: &ViewableItems| {
            self.reader.with(|r| r.viewport = event.viewable);
        })
        .on_prefetch(move |rows: &std::ops::RangeInclusive<usize>| {
            if self.repository.with_untracked(|r| {
                r.as_ref()
                    .is_some_and(|r| r.commits.len().checked_sub(1) == Some(*rows.end()))
            }) {
                self.request_history_page();
            }
        })
        // A direct jump can put the end inside the rendered window, leaving
        // no rows beyond it for the prefetch event.
        .load_more_threshold(0.5)
        .on_load_more(move || self.request_history_page())
        .estimated_item_size(px(COMMIT_ROW_HEIGHT))
        .flex_1()
        .empty(
            text(move || {
                if self.history_query.get().is_empty() {
                    tr("暂无提交", "No commits")
                } else {
                    tr("没有匹配的提交", "No matching commits")
                }
            })
            .p(px(8.))
            .text_size(px(12.))
            .text_color(move || theme().muted_foreground),
        );
        view()
            .flex_1()
            .min_h(px(0.))
            .element_ref(&focus)
            .focusable(true)
            .on_focus(move || focused.set(true))
            .on_blur(move || focused.set(false))
            .child(list)
    }
}

fn commit_title(commit: &Commit, options: &HistoryDisplay) -> impl IntoElement + use<> {
    let mut metadata = view()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .min_w(px(0.))
        .max_w(px(270.))
        .overflow_hidden();
    let mut has_metadata = options.hash;
    for name in &commit.references {
        let label = if let Some(tag) = name.strip_prefix("tag: ") {
            if !options.tags {
                continue;
            }
            format!("{}{tag}", tr("标签：", "tag: "))
        } else {
            if !options.branches {
                continue;
            }
            name.trim_start_matches("HEAD -> ").to_owned()
        };
        has_metadata = true;
        metadata = metadata.child(
            text(label)
                .px(px(4.))
                .rounded(px(3.))
                .min_w(px(0.))
                .bg(move || theme().muted)
                .text_color(move || theme().muted_foreground)
                .truncate()
                .text_size(px(10.)),
        );
    }
    if options.hash {
        metadata = metadata.child(
            text(commit.short_id.clone())
                .flex_shrink_0()
                .text_size(px(11.))
                .text_color(move || theme().muted_foreground),
        );
    }
    let subject = text(commit.subject.clone())
        .flex_1()
        .min_w(px(0.))
        .truncate()
        .text_size(px(13.))
        .text_color(move || theme().foreground);
    let title = view()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w(px(0.))
        .mr(px(12.))
        .gap(px(8.))
        .overflow_hidden();
    if !has_metadata {
        title.child(subject)
    } else if options.metadata_after {
        title.child(subject).child(metadata)
    } else {
        title.child(metadata).child(subject)
    }
}

pub(super) fn graph_slot_width(lanes: usize) -> f32 {
    (lanes as f32 * 14. + 16.).max(40.) + 12.
}

// The commit DAG uses Git's existing lane layout. Its lines are the only drawing
// inside the list; NSH owns row recycling, scrolling, focus and hit testing.
fn graph_cell(row: &GraphRow) -> impl IntoElement + use<> {
    let x = |lane: usize| 8. + lane as f32 * 14.;
    let palette = theme();
    let colors = [
        palette.chart_1,
        palette.chart_2,
        palette.chart_3,
        palette.chart_4,
        palette.chart_5,
    ]
    .map(color);
    let mut p = Painter::new().line_width(1.5);
    for lane in 0..row.incoming {
        p = p
            .stroke_color(colors[lane % colors.len()])
            .begin_path()
            .move_to(x(lane), 0.)
            .line_to(x(lane), 16.)
            .stroke();
    }
    for &(from, to) in &row.edges {
        p = p
            .stroke_color(colors[from % colors.len()])
            .begin_path()
            .move_to(x(from), 16.)
            .line_to(x(to), 32.)
            .stroke();
    }
    p = p
        .fill_color(colors[row.node % colors.len()])
        .begin_path()
        .arc(x(row.node), 16., 3.5, 0., std::f32::consts::TAU)
        .fill();
    canvas(p).w_full().h(px(COMMIT_ROW_HEIGHT)).flex_shrink_0()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::history_tests::{command, fixture};
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;

    #[derive(Clone, PartialEq, Props)]
    struct GroupProps {
        root: String,
        git: String,
    }

    #[component]
    fn FileGroups(props: GroupProps) -> impl IntoElement {
        let ui = crate::native::test_ui();
        let git = Git {
            executable: props.git.into(),
            version: String::new(),
        };
        ui.workbench.open(ui, git, props.root.into());
        when(
            move || ui.workbench.has_repo(),
            move || ui.workbench.files(ui),
        )
    }

    #[test]
    fn file_groups_remain_reachable_at_both_ends_of_one_tree() {
        let (dir, git) = fixture(1);
        for i in 0..32 {
            std::fs::write(dir.path().join(format!("tracked-{i:02}")), "x").unwrap();
        }
        command(&git, dir.path(), &["add", "--", "."]);
        for i in 0..32 {
            std::fs::write(dir.path().join(format!("untracked-{i:02}")), "y").unwrap();
        }
        let props = GroupProps {
            root: dir.path().display().to_string(),
            git: git.executable.display().to_string(),
        };
        let mut config =
            EngineConfig::new(nsh_testing::windowed_root_with::<FileGroups>(move || {
                props.clone()
            }));
        config.environment.os = nsh_core::platform::Os::Windows;
        config.viewport = size(px(310.), px(280.));
        let mut app = Headless::start(config).unwrap();
        app.wait_for("id:pinned-untracked").unwrap();
        app.wait_for("text:tracked-00").unwrap();
        let bounds = |app: &Headless, id| app.screen().layout(id).unwrap().unwrap().bounds;
        let area = bounds(&app, "id:file-tree-area");
        let bottom = bounds(&app, "id:pinned-untracked");
        assert_eq!(
            bottom.origin.y + bottom.size.height,
            area.origin.y + area.size.height
        );
        app.press("id:pinned-untracked").unwrap();
        app.press("id:pinned-untracked").unwrap();
        app.press_key("end").unwrap();
        app.wait_for("text:untracked-31").unwrap();
        app.wait_for("id:pinned-tracked").unwrap();
        let top = bounds(&app, "id:pinned-tracked");
        let next = bounds(&app, "id:pinned-untracked");
        assert_eq!(top.origin.y, area.origin.y);
        assert_eq!(next.origin.y, top.origin.y + top.size.height);
        app.press("id:pinned-tracked").unwrap();
        app.type_text("id:file-filter", "untracked-31").unwrap();
        app.wait_for("text:untracked-31").unwrap();
        app.wait_for_gone("id:pinned-untracked", Duration::from_secs(4))
            .unwrap();
        let empty_group = format!("role:treeitem[{} 0]", group_label(0));
        app.wait_for(&empty_group).unwrap();
        let state = app.screen().accessibility_state(&empty_group).unwrap();
        assert!(state.disabled);
        assert_eq!(state.expanded, Some(false));
    }

    #[test]
    fn partially_staged_file_shows_one_m_and_keeps_both_statuses_in_its_tooltip() {
        let (dir, git) = fixture(1);
        let root = dir.path();
        let path = root.join("messages.ts");
        std::fs::write(&path, "original\n").unwrap();
        command(&git, root, &["add", "--", "messages.ts"]);
        command(&git, root, &["commit", "-m", "add messages"]);
        std::fs::write(&path, "staged\n").unwrap();
        command(&git, root, &["add", "--", "messages.ts"]);
        std::fs::write(&path, "working tree\n").unwrap();

        let props = GroupProps {
            root: root.display().to_string(),
            git: git.executable.display().to_string(),
        };
        let mut config =
            EngineConfig::new(nsh_testing::windowed_root_with::<FileGroups>(move || {
                props.clone()
            }));
        config.environment.os = nsh_core::platform::Os::Windows;
        config.viewport = size(px(300.), px(280.));
        config.clock = nsh_core::time::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:messages.ts").unwrap();
        let screen = app.screen();
        let texts = screen.texts();
        assert!(texts.contains(&"M"));
        assert!(!texts.contains(&"MM"));
        let badge = screen.layout("text:M").unwrap().unwrap().bounds;
        let filename = screen.layout("text:messages.ts").unwrap().unwrap().bounds;
        assert!(badge.size.height <= filename.size.height);

        app.hover("text:messages.ts").unwrap();
        app.run_for(Duration::from_millis(750)).unwrap();
        assert!(app.screen().texts().iter().any(|text| {
            text.contains("messages.ts") && text.lines().any(|line| line.starts_with("MM "))
        }));
    }

    #[test]
    fn scrolling_the_file_tree_dismisses_path_tooltips_until_the_pointer_moves() {
        let (dir, git) = fixture(1);
        for i in 0..32 {
            std::fs::write(dir.path().join(format!("file-{i:02}")), "x").unwrap();
        }
        let props = GroupProps {
            root: dir.path().display().to_string(),
            git: git.executable.display().to_string(),
        };
        let mut config =
            EngineConfig::new(nsh_testing::windowed_root_with::<FileGroups>(move || {
                props.clone()
            }));
        config.environment.os = nsh_core::platform::Os::Windows;
        config.viewport = size(px(340.), px(370.));
        config.clock = nsh_core::time::Clock::manual(std::time::SystemTime::UNIX_EPOCH);
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:file-03").unwrap();
        // Git can expand the Windows short path used by the temporary directory.
        let root = dir.path().canonicalize().unwrap();
        let visible_tip = |app: &Headless| {
            app.screen()
                .texts()
                .into_iter()
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .filter_map(|p| p.canonicalize().ok())
                .find(|p| p.parent() == Some(root.as_path()))
        };
        let center =
            |app: &Headless, row| app.screen().layout(row).unwrap().unwrap().bounds.center();
        assert_eq!(visible_tip(&app), None);
        app.hover("text:file-03").unwrap();
        let stationary = center(&app, "text:file-03");
        app.run_for(Duration::from_millis(150)).unwrap();
        assert_eq!(visible_tip(&app), None);
        app.scroll("text:file-03", px(6.)).unwrap();
        let shifted = app.screen().layout("text:file-03").unwrap().unwrap().bounds;
        assert_eq!(stationary.y - shifted.center().y, px(6.));
        assert!(shifted.contains(&stationary));
        app.run_for(Duration::from_secs(2)).unwrap();
        assert_eq!(visible_tip(&app), None, "scrolling cancels a pending hint");
        // The pointer remains inside this row, then intentionally moves to its new center.
        app.hover("text:file-03").unwrap();
        app.run_for(Duration::from_millis(750)).unwrap();
        assert_eq!(visible_tip(&app), Some(root.join("file-03")));
        for (drag, original, replacement, next) in [
            (true, "text:file-03", "text:file-04", "file-05"),
            (false, "text:file-05", "text:file-06", "file-07"),
        ] {
            let before = center(&app, original);
            if drag {
                // Headless resolves the row's enclosing Scroll and drags it without a wheel event.
                app.scroll(original, px(FILE_ROW_HEIGHT)).unwrap();
            } else {
                app.wheel(original, point(px(0.), px(FILE_ROW_HEIGHT)))
                    .unwrap();
            }
            assert_eq!(center(&app, replacement), before);
            assert!(center(&app, original).y < before.y);
            assert_eq!(visible_tip(&app), None, "the old row is still mounted");
            // Windows may hit-test once more at the same screen coordinate after scrolling.
            app.hover(replacement).unwrap();
            app.run_for(Duration::from_secs(2)).unwrap();
            assert_eq!(visible_tip(&app), None);
            app.hover(&format!("text:{next}")).unwrap();
            app.run_for(Duration::from_millis(750)).unwrap();
            assert_eq!(visible_tip(&app), Some(root.join(next)));
        }
    }

    #[component]
    fn CommitTitlePreview() -> impl IntoElement {
        let mode = signal(0);
        let commit = Commit {
            id: "0abcdef123456".into(),
            short_id: "0abcdef".into(),
            author: String::new(),
            date: String::new(),
            subject: "Commit subject".into(),
            parents: Vec::new(),
            references: vec!["HEAD -> main".into(), "tag: v1".into()],
        };
        view()
            .child(
                view()
                    .w(px(480.))
                    .h(px(COMMIT_ROW_HEIGHT))
                    .flex_row()
                    .child(dynamic(move || {
                        let options = HistoryDisplay {
                            branches: mode.get() != 2,
                            tags: mode.get() != 2,
                            metadata_after: mode.get() == 1,
                            hash: true,
                            ..Default::default()
                        };
                        commit_title(&commit, &options)
                    })),
            )
            .child(
                button()
                    .on_press(move |_: &()| mode.update(|n| *n += 1))
                    .child(text("Change display")),
            )
    }

    #[test]
    fn reference_badges_follow_the_history_display_settings() {
        let config = EngineConfig::new(nsh_testing::windowed_root::<CommitTitlePreview>());
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:main").unwrap();
        let tag = format!("text:{}v1", tr("标签：", "tag: "));
        app.wait_for(&tag).unwrap();
        let x = |app: &Headless, label: &str| {
            app.screen().layout(label).unwrap().unwrap().bounds.origin.x
        };
        assert!(x(&app, "text:main") < x(&app, "text:0abcdef"));
        assert!(x(&app, "text:0abcdef") < x(&app, "text:Commit subject"));
        app.press("text:Change display").unwrap();
        assert!(x(&app, "text:Commit subject") < x(&app, "text:main"));
        app.press("text:Change display").unwrap();
        assert!(app.screen().layout(&tag).unwrap().is_none());
        assert!(app.screen().layout("text:main").unwrap().is_none());
        assert!(app.shows("0abcdef"));
    }
}
