use super::{
    ActiveRead,
    title_bar::{Icon, toolbar_icon},
    worker,
};
use crate::{
    git::{ChangedFile, Commit, DiffTarget, Git, Repository, StashDetail},
    i18n::{Locale, LocalizedText, messages},
};
use anyhow::{Context as _, Result};
use bstr::{BString, ByteSlice};
use futures_util::future::{AbortHandle, Abortable};
use image::{GenericImageView, ImageReader, RgbaImage};
use nsh_base::{DiffIndicators, DiffLayout, DiffView, DiffViewApi, diff_view, theme};
use nsh_core::{element::ImageSrc, prelude::*};
use std::{collections::HashSet, future::Future, io::Cursor, path::PathBuf, sync::Arc};

mod large_patch;

// A synchronous decoder can finish its current image after the user changes
// selection. Waiting selections can be cancelled before reading either blob.
static IMAGE_PREVIEW: futures_util::lock::Mutex<()> = futures_util::lock::Mutex::new(());

async fn image_preview<T>(read: impl Future<Output = T>) -> T {
    let _permit = IMAGE_PREVIEW.lock().await;
    read.await
}

struct Source {
    git: Git,
    root: PathBuf,
    old: Option<String>,
    new: Option<String>,
    untracked: Option<String>,
    untracked_paths: HashSet<BString>,
}

#[derive(Clone, PartialEq)]
enum Content {
    Message(LocalizedText),
    Patch(SharedString),
    PagedPatch(Arc<large_patch::Pages>),
    Images([ImageSide; 2]),
}

#[derive(Clone, PartialEq)]
enum CommitMessage {
    Unavailable,
    Ready,
    Loading,
    Loaded(LocalizedText),
}

#[derive(Clone, PartialEq)]
enum ImageSide {
    Ready {
        source: ImageSrc,
        width: u32,
        height: u32,
        bytes: usize,
        first_frame: bool,
    },
    Missing,
    Error(LocalizedText),
}

#[derive(Clone, Copy)]
pub(super) struct Detail {
    visible: Signal<bool>,
    generation: Signal<u64>,
    source: Stored<Option<Source>>,
    reading: Stored<ActiveRead>,
    heading: Signal<Option<Commit>>,
    body: Signal<CommitMessage>,
    message_read: Stored<ActiveRead>,
    files: Signal<Arc<[ChangedFile]>>,
    selected: Signal<Option<usize>>,
    content: Signal<Content>,
}

impl Detail {
    pub(super) fn new() -> Self {
        Self {
            visible: signal(false),
            generation: signal(0),
            source: stored(None),
            reading: stored(ActiveRead::default()),
            heading: signal(None),
            body: signal(CommitMessage::Unavailable),
            message_read: stored(ActiveRead::default()),
            files: signal(Arc::from([])),
            selected: signal(None),
            content: signal(Content::Message("".into())),
        }
    }

    pub(super) fn open(self) -> bool {
        self.visible.get()
    }

    fn cancel(self) {
        self.generation
            .update(|generation| *generation = generation.wrapping_add(1));
        self.reading.with(|slot| *slot = ActiveRead::default());
    }

    pub(super) fn close(self) {
        self.cancel();
        self.visible.set(false);
        self.source.with(|slot| *slot = None);
        self.heading.set(None);
        self.message_read.replace(ActiveRead::default());
        self.body.set(CommitMessage::Unavailable);
        self.files.set(Arc::from([]));
        self.selected.set(None);
        self.content.set(Content::Message("".into()));
    }

    fn read<T: Send + 'static>(
        self,
        future: impl Future<Output = Result<T>> + Send + 'static,
        apply: impl FnOnce(T) + 'static,
    ) {
        self.cancel();
        let generation = self.generation.get_untracked();
        let (handle, registration) = AbortHandle::new_pair();
        self.reading.with(|slot| slot.0 = Some(handle));
        worker(Abortable::new(future, registration), move |result| {
            if self.generation.try_get() != Some(generation) {
                return;
            }
            self.reading.with(|slot| slot.0 = None);
            match result {
                Ok(Ok(value)) => apply(value),
                Ok(Err(error)) => self
                    .content
                    .set(Content::Message(LocalizedText::diagnostic(error))),
                Err(_) => {}
            }
        });
    }

    pub(super) fn commit(self, git: Git, root: PathBuf, commit: Commit) {
        self.close();
        self.heading.set(Some(commit.clone()));
        self.visible.set(true);
        self.content
            .set(Content::Message(LocalizedText::new(Locale::loading_files)));
        self.read(
            async move {
                let files = git.commit_files(&root, &commit.id).await?;
                Ok((
                    git,
                    root,
                    StashDetail {
                        commit,
                        files,
                        untracked_revision: None,
                        untracked_paths: HashSet::new(),
                    },
                ))
            },
            move |(git, root, detail)| {
                self.show_revision(git, root, detail, Locale::commit_no_diff)
            },
        );
    }

    pub(super) fn stash(self, git: Git, root: PathBuf, id: String) {
        self.close();
        self.visible.set(true);
        self.content
            .set(Content::Message(LocalizedText::new(Locale::loading_stash)));
        self.read(
            async move {
                let detail = git.stash_detail(&root, &id).await?;
                Ok((git, root, detail))
            },
            move |(git, root, detail)| self.show_revision(git, root, detail, Locale::empty_stash),
        );
    }

    fn show_revision(
        self,
        git: Git,
        root: PathBuf,
        detail: StashDetail,
        empty: fn(Locale) -> &'static str,
    ) {
        let StashDetail {
            commit,
            files,
            untracked_revision,
            untracked_paths,
        } = detail;
        self.source.with(|slot| {
            *slot = Some(Source {
                git,
                root,
                old: commit.parents.first().cloned(),
                new: Some(commit.id.clone()),
                untracked: untracked_revision,
                untracked_paths,
            })
        });
        self.heading.set(Some(commit));
        self.body.set(CommitMessage::Ready);
        if files.is_empty() {
            self.content
                .set(Content::Message(LocalizedText::new(empty)));
        } else {
            self.files.set(files.into());
            self.select(0);
        }
    }

    fn show_message(self) {
        let show = |body: LocalizedText| {
            let _answer = nsh_base::alert_dialog()
                .title(messages().commit_message())
                .description(body.to_string())
                .cancel("close", messages().close_details())
                .close_on_escape(true)
                .show();
        };
        match self.body.get_untracked() {
            CommitMessage::Loaded(body) => return show(body),
            CommitMessage::Ready => {}
            CommitMessage::Loading | CommitMessage::Unavailable => return,
        }
        let Some((git, root, id)) = self.source.with(|s| {
            let s = s.as_ref()?;
            Some((s.git.clone(), s.root.clone(), s.new.clone()?))
        }) else {
            return;
        };
        let (handle, registration) = AbortHandle::new_pair();
        self.message_read.replace(ActiveRead(Some(handle.clone())));
        self.body.set(CommitMessage::Loading);
        worker(
            Abortable::new(
                async move { git.commit_body(&root, &id).await },
                registration,
            ),
            move |result| {
                if handle.is_aborted() {
                    return;
                }
                self.message_read.replace(ActiveRead::default());
                match result {
                    Ok(Ok(body)) => {
                        self.body.set(CommitMessage::Loaded(body.clone()));
                        show(body);
                    }
                    Ok(Err(error)) => {
                        self.body.set(CommitMessage::Ready);
                        show(LocalizedText::diagnostic(error));
                    }
                    Err(_) => {}
                }
            },
        );
    }

    pub(super) fn change(self, git: Git, repo: Arc<Repository>, index: usize) {
        let Some(file) = repo.changes.get(index) else {
            return;
        };
        self.close();
        self.source.with(|slot| {
            *slot = Some(Source {
                git,
                root: repo.root.clone(),
                old: repo.head.clone(),
                new: None,
                untracked: None,
                untracked_paths: HashSet::new(),
            })
        });
        self.visible.set(true);
        self.files.set(Arc::from([file.clone()]));
        self.select(0);
    }

    fn select(self, index: usize) {
        let Some(file) = self.files.with_untracked(|files| files.get(index).cloned()) else {
            return;
        };
        let Some((git, root, old, new)) = self.source.with(|source| {
            let source = source.as_ref()?;
            let (old, new) = if source.untracked_paths.contains(&file.path) {
                (None, source.untracked.clone())
            } else {
                (source.old.clone(), source.new.clone())
            };
            Some((source.git.clone(), source.root.clone(), old, new))
        }) else {
            return;
        };
        self.selected.set(Some(index));
        self.content
            .set(Content::Message(LocalizedText::new(Locale::loading_diff)));
        self.read(
            async move {
                let old_path = file.original_path.as_ref().unwrap_or(&file.path);
                if is_image(old_path) || is_image(&file.path) {
                    return image_preview(async {
                        let before = match old {
                            Some(id) => image_side(
                                git.image_file(&root, Some(&id), old_path).await,
                                old_path,
                            ),
                            None => ImageSide::Missing,
                        };
                        // Observe a cancellation made while the first synchronous decode was running.
                        futures_lite::future::yield_now().await;
                        let after = image_side(
                            git.image_file(&root, new.as_deref(), &file.path).await,
                            &file.path,
                        );
                        Ok(Content::Images([before, after]))
                    })
                    .await;
                }
                let target = match new.as_deref() {
                    Some(id) => DiffTarget::Commit(id),
                    None => DiffTarget::WorkingTree {
                        head: old.as_deref(),
                    },
                };
                let patch = git.diff(&root, target, &file).await?;
                Ok(patch_content(patch))
            },
            move |content| self.content.set(content),
        );
    }

    pub(super) fn view(self) -> impl IntoElement {
        let colors = theme();
        view()
            .test_id("detail")
            .size_full()
            .overflow_hidden()
            .bg(colors.background)
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .px(px(12.))
                    .gap(px(12.))
                    .h(px(56.))
                    .flex_shrink_0()
                    .bg(colors.sidebar)
                    .border_b_1()
                    .border_color(colors.border)
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .gap(px(4.))
                            .child(
                                text(move || {
                                    self.heading.with(|c| {
                                        c.as_ref()
                                            .map(|c| c.subject.clone())
                                            .unwrap_or_else(|| messages().local_changes().into())
                                    })
                                })
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM),
                            )
                            .child(
                                text(move || {
                                    let meta = self.heading.with(|commit| match commit {
                                        Some(c) => messages().parent_comparison(
                                            &c.short_id,
                                            &c.author,
                                            &c.date,
                                            c.parents
                                                .first()
                                                .and_then(|id| id.get(..7))
                                                .unwrap_or(messages().empty_tree()),
                                        ),
                                        None => messages().worktree_snapshot().to_owned(),
                                    });
                                    self.files.with(|files| {
                                        messages().detail_file_count(meta, files.len())
                                    })
                                })
                                .text_size(px(11.))
                                .text_color(colors.muted_foreground)
                                .truncate(),
                            ),
                    )
                    .child(when(
                        move || !self.body.with(|v| matches!(v, CommitMessage::Unavailable)),
                        move || {
                            nsh_base::button()
                                .test_id("commit-message")
                                .accessibility_label(messages().full_message())
                                .disabled(move || {
                                    self.body.with(|v| matches!(v, CommitMessage::Loading))
                                })
                                .h(px(28.))
                                .px(px(10.))
                                .flex_shrink_0()
                                .rounded(px(4.))
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(theme().accent))
                                .focus_visible(|s| s.outline(px(2.)).outline_color(theme().ring))
                                .child(text(messages().full_message()).text_size(px(12.)))
                                .on_press(move || self.show_message())
                        },
                    ))
                    .child(
                        toolbar_icon(messages().close_details(), Icon::Close, move || {
                            self.close()
                        })
                        .test_id("close-detail"),
                    ),
            )
            .child(
                view()
                    .flex_row()
                    .flex_1()
                    .min_h(px(0.))
                    .child(when(
                        move || self.heading.with(Option::is_some),
                        move || self.file_list(),
                    ))
                    .child(
                        view()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .child(dynamic(move || {
                                let path = self.files.with(|files| {
                                    self.selected
                                        .get()
                                        .and_then(|i| files.get(i))
                                        .map(|file| file.display_path().into_owned())
                                        .unwrap_or_default()
                                });
                                match self.content.get() {
                                    Content::Message(message) => view()
                                        .size_full()
                                        .child(file_toolbar(path))
                                        .child(
                                            text(message.to_string())
                                                .p(px(16.))
                                                .text_sm()
                                                .text_color(move || theme().muted_foreground),
                                        )
                                        .into_element(),
                                    Content::Patch(patch) => patch_view(path, patch).into_element(),
                                    Content::PagedPatch(pages) => {
                                        large_patch::view_pages(path, pages).into_element()
                                    }
                                    Content::Images([before, after]) => view()
                                        .size_full()
                                        .child(file_toolbar(path))
                                        .child(
                                            view()
                                                .flex_row()
                                                .flex_1()
                                                .min_h(px(0.))
                                                .child(
                                                    before
                                                        .view("image-before", messages().before()),
                                                )
                                                .child(
                                                    after.view("image-after", messages().after()),
                                                ),
                                        )
                                        .into_element(),
                                }
                            })),
                    ),
            )
    }

    fn file_list(self) -> impl IntoElement {
        let colors = theme();
        let list = element_ref();
        virtual_list(
            move || self.files.with(|files| files.len()),
            move |at| {
                let file = computed(move || {
                    self.files.with(|files| {
                        files
                            .get(at.index())
                            .map(|f| (f.status.clone(), f.display_path().into_owned()))
                            .unwrap_or_default()
                    })
                });
                let selected = move || self.selected.get() == Some(at.index());
                nsh_base::button()
                    .selected(selected)
                    .accessibility_label(move || {
                        Some(SharedString::from(
                            file.with(|(status, path)| format!("{}  {path}", status.trim())),
                        ))
                    })
                    .on_press(move || {
                        list.focus();
                        self.select(at.index());
                    })
                    .w_full()
                    .h(px(28.))
                    .px(px(12.))
                    .gap(px(8.))
                    .flex_row()
                    .items_center()
                    .overflow_hidden()
                    .border_l(px(2.))
                    .border_l_color(move || {
                        if selected() {
                            theme().ring
                        } else {
                            transparent_black().into()
                        }
                    })
                    .bg(move || {
                        if selected() {
                            theme().accent
                        } else {
                            theme().sidebar
                        }
                    })
                    .hover(|s| s.bg(theme().accent))
                    .child(
                        text(move || {
                            file.with(|(status, _)| {
                                if status == "??" { "U" } else { status.trim() }.to_owned()
                            })
                        })
                        .w(px(22.))
                        .flex_shrink_0()
                        .text_center()
                        .text_size(px(12.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(move || {
                            file.with(|(status, _)| super::workbench::status_color(status))
                        }),
                    )
                    .child(
                        view()
                            .flex_1()
                            .flex_row()
                            .min_w(px(0.))
                            .gap(px(8.))
                            .items_center()
                            .child(
                                text(move || {
                                    file.with(|(_, path)| {
                                        path.rsplit('/').next().unwrap_or(path).to_owned()
                                    })
                                })
                                .max_w(relative(0.65))
                                .truncate()
                                .text_size(px(13.)),
                            )
                            .child(
                                text(move || {
                                    file.with(|(_, path)| {
                                        path.rsplit_once('/').map_or("/", |(dir, _)| dir).to_owned()
                                    })
                                })
                                .flex_1()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(move || theme().muted_foreground),
                            ),
                    )
            },
        )
        .estimated_item_size(px(28.))
        .w(px(205.))
        .flex_shrink_0()
        .bg(colors.sidebar)
        .h_full()
        .border_r_1()
        .border_color(colors.border)
        .element_ref(&list)
        .focusable(true)
        .on_key_down(move |event: &KeyEvent| {
            let Some(current) = self.selected.get_untracked() else {
                return;
            };
            let last = self
                .files
                .with_untracked(|files| files.len().saturating_sub(1));
            let index = match event.key.as_str() {
                "ArrowUp" => current.saturating_sub(1),
                "ArrowDown" => (current + 1).min(last),
                "Home" => 0,
                "End" => last,
                _ => return,
            };
            if index != current {
                self.select(index);
                list.scroll_to_index(index as u32, percentage(0.5), px(0.), false);
            }
        })
    }
}

fn patch_content(patch: String) -> Content {
    if patch.lines().any(|line| line.starts_with("@@ ")) {
        if large_patch::Pages::needed(&patch) {
            return Content::PagedPatch(Arc::new(large_patch::Pages::new(patch)));
        }
        return Content::Patch(patch.into());
    }
    let message = if patch
        .lines()
        .any(|line| line.starts_with("Binary files ") || line == "GIT binary patch")
    {
        LocalizedText::new(|locale| match locale {
            Locale::Chinese => "二进制文件已更改，无法显示文本差异",
            Locale::English => "Binary file changed. No text diff is available.",
        })
    } else if let (Some(old), Some(new)) = (
        patch.lines().find_map(|l| l.strip_prefix("old mode ")),
        patch.lines().find_map(|l| l.strip_prefix("new mode ")),
    ) {
        LocalizedText::new(|locale| match locale {
            Locale::Chinese => format!("文件模式已更改：{old} → {new}"),
            Locale::English => format!("File mode changed: {old} → {new}"),
        })
    } else {
        LocalizedText::new(Locale::no_text_diff)
    };
    Content::Message(message)
}

fn file_toolbar(path: String) -> nsh_base::ToolbarElement {
    nsh_base::toolbar()
        .test_id("detail-file-toolbar")
        .items_center()
        .px(px(12.))
        .h(px(28.))
        .flex_shrink_0()
        .border_b_1()
        .border_color(move || theme().border)
        .child(
            text(path)
                .flex_1()
                .truncate()
                .text_size(px(11.))
                .text_color(move || theme().muted_foreground),
        )
}

fn patch_view(path: String, patch: SharedString) -> impl IntoElement {
    let diff = component_ref::<DiffView>();
    view()
        .size_full()
        .child(
            file_toolbar(path)
                .child(
                    toolbar_icon(messages().previous_change(), Icon::ChevronUp, move || {
                        if let Some(api) = diff.api::<DiffViewApi>() {
                            api.previous_hunk();
                        }
                    })
                    .test_id("previous-change"),
                )
                .child(
                    toolbar_icon(messages().next_change(), Icon::ChevronDown, move || {
                        if let Some(api) = diff.api::<DiffViewApi>() {
                            api.next_hunk();
                        }
                    })
                    .test_id("next-change"),
                ),
        )
        .child(split_patch(patch).component_ref(&diff))
}

fn split_patch(patch: SharedString) -> nsh_base::DiffViewElement {
    diff_view()
        .patch(patch)
        .language("text")
        .layout(DiffLayout::Split)
        .indicators(DiffIndicators::Classic)
        .soft_wrap(true)
        .test_id("text-diff")
        .flex_1()
        .min_h(px(0.))
        .w_full()
}

impl ImageSide {
    fn view(self, id: &'static str, title: &'static str) -> impl IntoElement {
        let (info, content) = match self {
            Self::Ready {
                source,
                width,
                height,
                bytes,
                first_frame,
            } => {
                let unit = if bytes < 1024 * 1024 {
                    format!("{:.1} KiB", bytes as f64 / 1024.)
                } else {
                    format!("{:.1} MiB", bytes as f64 / 1_048_576.)
                };
                let frame = if first_frame {
                    messages().first_frame()
                } else {
                    ""
                };
                (
                    format!("{title}   {width} × {height} · {unit}{frame}"),
                    view()
                        .relative()
                        .flex_1()
                        .min_h(px(0.))
                        .w_full()
                        .bg(move || theme().background)
                        .child(
                            view()
                                .absolute()
                                .inset_0()
                                .pointer_events(PointerEvents::None)
                                .accessibility_elements_hidden(true)
                                .child(
                                    nsh_base::color_swatch()
                                        .test_id("transparency-grid")
                                        .size_full()
                                        .disabled(true)
                                        .color(transparent_black())
                                        .checkerboard_color(move || {
                                            let color = theme().muted;
                                            if nsh_core::element::dark() {
                                                color.dark
                                            } else {
                                                color.light
                                            }
                                        })
                                        .checkerboard_size(px(12.)),
                                ),
                        )
                        .child(
                            image(source)
                                .test_id("image-preview")
                                .size_full()
                                .object_fit(ResizeMode::Contain),
                        )
                        .into_element(),
                )
            }
            Self::Missing => (
                title.to_owned(),
                text(messages().missing_image()).p(px(10.)).into_element(),
            ),
            Self::Error(message) => (
                title.to_owned(),
                text(message.to_string()).p(px(10.)).into_element(),
            ),
        };
        view()
            .test_id(id)
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .overflow_hidden()
            .border_r_1()
            .border_color(theme().border)
            .child(text(info).p(px(5.)).text_size(px(12.)).truncate())
            .child(content)
    }
}

fn is_image(path: impl AsRef<[u8]>) -> bool {
    path.as_ref()
        .rsplit(|b| *b == b'/')
        .next()
        .and_then(|name| name.rsplit_once_str(b"."))
        .is_some_and(|(_, ext)| {
            [
                b"png".as_slice(),
                b"jpg",
                b"jpeg",
                b"gif",
                b"webp",
                b"bmp",
                b"ico",
                b"tif",
                b"tiff",
                b"svg",
            ]
            .iter()
            .any(|format| ext.eq_ignore_ascii_case(format))
        })
}

fn image_side(bytes: Result<Option<Vec<u8>>>, path: &BString) -> ImageSide {
    match bytes.and_then(|bytes| bytes.map(|bytes| decode(&bytes, path)).transpose()) {
        Ok(Some(image)) => image,
        Ok(None) => ImageSide::Missing,
        Err(error) => ImageSide::Error(LocalizedText::with_error(error, |l, e| {
            l.image_preview_failed(e)
        })),
    }
}

fn decode(bytes: &[u8], path: &BString) -> Result<ImageSide> {
    const EDGE: u32 = 1600;
    let (pixels, width, height, first_frame) = if path
        .as_slice()
        .get(path.len().saturating_sub(4)..)
        .is_some_and(|ext| ext.eq_ignore_ascii_case(b".svg"))
    {
        let (pixels, width, height) = decode_svg(bytes, EDGE)?;
        (pixels, width, height, false)
    } else {
        let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
        let first = matches!(
            reader.format(),
            Some(image::ImageFormat::Gif | image::ImageFormat::WebP)
        );
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(64 * 1024 * 1024);
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        reader.limits(limits);
        let decoded = reader
            .decode()
            .with_context(|| LocalizedText::new(Locale::invalid_image))?;
        let (w, h) = decoded.dimensions();
        let preview = if w > EDGE || h > EDGE {
            decoded.thumbnail(EDGE, EDGE)
        } else {
            decoded
        };
        (preview.into_rgba8(), w, h, first)
    };
    Ok(ImageSide::Ready {
        source: ImageSrc::rgba(pixels.width(), pixels.height(), pixels.into_raw()),
        width,
        height,
        bytes: bytes.len(),
        first_frame,
    })
}

fn decode_svg(bytes: &[u8], edge: u32) -> Result<(RgbaImage, u32, u32)> {
    use nsh_core::svg;
    // NSH's Image decoder accepts inline bitmap resources and ignores external
    // file/URL references. Bound its raster even if the view grows on a HiDPI screen.
    let intrinsic = svg::size(bytes).with_context(|| LocalizedText::new(Locale::parse_svg))?;
    let size = svg::reported_size(intrinsic);
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    let mut raster = svg::rasterize(bytes, width.max(height).min(edge))
        .with_context(|| LocalizedText::new(Locale::svg_size))?;
    // Raster stores premultiplied RGBA, whereas ImageSrc::rgba takes straight RGBA.
    for [r, g, b, a] in raster.pixels.as_chunks_mut::<4>().0 {
        if (1..255).contains(a) {
            let alpha = u16::from(*a);
            for c in [r, g, b] {
                *c = ((u16::from(*c) * 255 + alpha / 2) / alpha) as u8;
            }
        }
    }
    let pixels = RgbaImage::from_raw(raster.width, raster.height, raster.pixels)
        .with_context(|| LocalizedText::new(Locale::svg_pixels))?;
    Ok((pixels, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::history_tests::{NO_HOOKS, command, fixture};
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;
    use std::time::Duration;

    #[derive(Clone, PartialEq, Props)]
    struct RepoProps {
        root: String,
        git: String,
    }

    #[component]
    fn Viewer(props: RepoProps) -> impl IntoElement {
        provide_context(super::super::WindowOwner(Owner::current()));
        let git = Git {
            executable: props.git.into(),
            version: String::new(),
        };
        let root = PathBuf::from(props.root);
        let repo = futures_lite::future::block_on(git.open(&root, 2)).unwrap();
        let detail = Detail::new();
        detail.commit(git, root, repo.commits[0].clone());
        when(move || detail.open(), move || detail.view())
    }

    #[test]
    fn commit_opens_patch_then_image_and_closes_detail() {
        let (directory, git) = fixture(0);
        let root = directory.path();
        std::fs::write(root.join("a.txt"), "old content\n").unwrap();
        std::fs::write(root.join("c.bin"), [2, 0, 3]).unwrap();
        std::fs::write(root.join("d.sh"), "echo identical\n").unwrap();
        RgbaImage::from_pixel(25, 12, image::Rgba([10, 20, 30, 128]))
            .save(root.join("e.png"))
            .unwrap();
        command(&git, root, &["add", "."]);
        command(&git, root, &["-c", NO_HOOKS, "commit", "-m", "initial"]);
        std::fs::write(
            root.join("a.txt"),
            format!("new content\n{}\n", "word ".repeat(65)),
        )
        .unwrap();
        RgbaImage::from_pixel(25, 12, image::Rgba([1, 2, 3, 128]))
            .save(root.join("b.png"))
            .unwrap();
        std::fs::copy(root.join("b.png"), root.join("e.png")).unwrap();
        std::fs::write(root.join("c.bin"), [2, 0, 4]).unwrap();
        command(&git, root, &["add", "."]);
        command(&git, root, &["update-index", "--chmod=+x", "d.sh"]);
        command(
            &git,
            root,
            &[
                "-c",
                NO_HOOKS,
                "commit",
                "-m",
                "review",
                "-m",
                "Review the file changes",
            ],
        );
        let props = RepoProps {
            root: root.display().to_string(),
            git: git.executable.display().to_string(),
        };
        let mut config = EngineConfig::new(nsh_testing::windowed_root_with::<Viewer>(move || {
            props.clone()
        }));
        config.viewport = size(px(720.), px(420.));
        config.environment.os = nsh_core::platform::Os::Linux;
        config.environment.idiom = nsh_core::platform::Idiom::Desktop;
        let mut app = Headless::start(config).unwrap();
        app.wait_for("text:old content").unwrap();
        app.wait_for("text:new content").unwrap();
        app.wait_for(&format!("role:button[{}]", messages().full_message()))
            .unwrap();
        app.answer_dialogs_myself();
        app.press(&format!("role:button[{}]", messages().full_message()))
            .unwrap();
        app.wait_until("full commit message", Duration::from_secs(5), |screen| {
            screen.dialogs().iter().any(|dialog| {
                dialog.message.as_deref() == Some("review\n\nReview the file changes")
            })
        })
        .unwrap();
        app.answer_dialog(nsh_testing::DialogAnswer::Press(
            messages().close_details().into(),
        ))
        .unwrap();
        for label in [
            messages().previous_change(),
            messages().next_change(),
            messages().close_details(),
        ] {
            let button = format!("role:button[{label}]");
            app.wait_for(&button).unwrap();
            assert_eq!(
                app.screen().layout(&button).unwrap().unwrap().bounds.size,
                size(px(28.), px(28.))
            );
            assert!(!app.screen().texts().contains(&label));
        }
        app.press(&format!("role:button[{}]", messages().next_change()))
            .unwrap();
        app.press(&format!("role:button[{}]", messages().previous_change()))
            .unwrap();
        let screen = app.screen();
        let old = screen.layout("text:old content").unwrap().unwrap().bounds;
        let new = screen.layout("text:new content").unwrap().unwrap().bounds;
        assert!(new.origin.x > old.origin.x);
        assert_eq!(screen.in_selectable_view("text:old content"), Ok(true));
        assert_eq!(screen.in_selectable_view("text:new content"), Ok(true));
        app.wait_until("long patch line wraps", Duration::from_secs(5), |screen| {
            screen
                .texts()
                .iter()
                .filter(|line| line.trim().starts_with("word word"))
                .count()
                > 1
        })
        .unwrap();
        app.press("role:button[A  b.png]").unwrap();
        app.wait_for("id:image-preview").unwrap();
        app.wait_for("id:transparency-grid").unwrap();
        app.wait_for(&format!("text:{}", messages().missing_image()))
            .unwrap();
        let preview = app
            .screen()
            .layout("id:image-preview")
            .unwrap()
            .unwrap()
            .bounds;
        assert!(preview.size.width > px(10.) && preview.size.height > px(10.));
        assert!(!app.shows("new content"));
        app.press_key("down").unwrap();
        let binary = match messages() {
            Locale::Chinese => "二进制文件已更改，无法显示文本差异",
            Locale::English => "Binary file changed. No text diff is available.",
        };
        app.wait_for(&format!("text:{binary}")).unwrap();
        app.press_key("end").unwrap();
        app.wait_for("text:e.png").unwrap();
        app.wait_for("id:image-before").unwrap();
        let screen = app.screen();
        let old = screen.layout("id:image-before").unwrap().unwrap().bounds;
        let new = screen.layout("id:image-after").unwrap().unwrap().bounds;
        assert!((old.size.width.0 - new.size.width.0).abs() <= 1.);
        assert!((old.origin.x.0 + old.size.width.0 - new.origin.x.0).abs() <= 1.);
        app.press_key("up").unwrap();
        let mode = match messages() {
            Locale::Chinese => "文件模式已更改：100644 → 100755",
            Locale::English => "File mode changed: 100644 → 100755",
        };
        app.wait_for(&format!("text:{mode}")).unwrap();
        app.press_key("home").unwrap();
        app.wait_for("text:new content").unwrap();
        app.press(&format!("role:button[{}]", messages().close_details()))
            .unwrap();
        app.wait_for_gone("id:detail", Duration::from_secs(5))
            .unwrap();
    }

    #[test]
    fn only_the_latest_queued_image_selection_decodes() {
        futures_lite::future::block_on(async {
            let active = IMAGE_PREVIEW.lock().await;
            let (obsolete, registration) = AbortHandle::new_pair();
            let mut previous = std::pin::pin!(Abortable::new(
                image_preview(async {
                    panic!("superseded selection started decoding");
                }),
                registration
            ));
            let mut latest = std::pin::pin!(image_preview(async { 42 }));
            assert!(
                futures_lite::future::poll_once(&mut previous)
                    .await
                    .is_none()
            );
            assert!(futures_lite::future::poll_once(&mut latest).await.is_none());
            obsolete.abort();
            drop(active);
            assert!(previous.await.is_err());
            assert_eq!(latest.await, 42);
        });
    }

    #[test]
    fn disposing_the_window_owner_cancels_outstanding_diff_reads() {
        #[component]
        fn Teardown() -> impl IntoElement {
            let (cancel, _) = AbortHandle::new_pair();
            let (owner, ()) = nsh_core::element::create_root(|| {
                let detail = Detail::new();
                detail.reading.with(|slot| slot.0 = Some(cancel.clone()));
            });
            owner.dispose();
            text(if cancel.is_aborted() {
                "cancelled"
            } else {
                "still running"
            })
        }
        let mut app =
            Headless::start(EngineConfig::new(nsh_testing::windowed_root::<Teardown>())).unwrap();
        app.wait_for("text:cancelled").unwrap();
    }

    #[test]
    fn svg_and_raster_decoders_enforce_preview_limits_and_preserve_transparency() {
        let (rgba, width, height) = decode_svg(br##"<svg xmlns="http://www.w3.org/2000/svg" width="3200" height="1600"><rect width="3200" height="1600" fill="#ff0000" opacity="0.5"/></svg>"##, 1600).unwrap();
        assert_eq!((width, height), (3200, 1600));
        assert_eq!(rgba.dimensions(), (1600, 800));
        let [r, g, b, a] = rgba.get_pixel(0, 0).0;
        assert_eq!([r, g, b], [255, 0, 0]);
        assert!((a as i16 - 128).abs() <= 1);
        let path = BString::from("large.PNG");
        assert!(is_image(&path));
        let mut data = Cursor::new(Vec::new());
        RgbaImage::new(16385, 2)
            .write_to(&mut data, image::ImageFormat::Png)
            .unwrap();
        assert!(matches!(
            image_side(Ok(Some(data.into_inner())), &path),
            ImageSide::Error(_)
        ));
        assert!(matches!(image_side(Ok(None), &path), ImageSide::Missing));
    }

    #[test]
    fn svg_preview_keeps_its_intrinsic_size_and_ignores_external_images() {
        let directory = tempfile::tempdir().unwrap();
        let external = directory.path().join("opaque.png");
        RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .save(&external)
            .unwrap();
        let href = external
            .display()
            .to_string()
            .replace('&', "&amp;")
            .replace('"', "&quot;");
        let document = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 4 4"><image xlink:href="{href}" width="4" height="4"/></svg>"#
        );
        let (preview, width, height) = decode_svg(document.as_bytes(), 1600).unwrap();
        assert_eq!((width, height), (4, 4));
        assert_eq!(preview.dimensions(), (4, 4));
        assert!(preview.pixels().all(|p| p.0[3] == 0));
        assert!(matches!(
            image_side(Ok(Some(b"<svg>".to_vec())), &BString::from("broken.svg")),
            ImageSide::Error(_)
        ));
    }
}
