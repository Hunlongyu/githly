use super::{Icon, file_toolbar, split_patch, toolbar_icon};
use crate::native::tr;
use nsh_base::theme;
use nsh_core::prelude::*;
use std::sync::Arc;

// DiffView eagerly lays out both sides of the entire patch. The plain unified
// presentation bounds the amount of text laid out when displaying generated files.
const SPLIT_ROWS: usize = 4000;
const SPLIT_LINE_BYTES: usize = 4096;
const SPLIT_BYTES: usize = 256 * 1024;
const PAGE_ROWS: usize = 100;
const PAGE_BYTES: usize = 8 * 1024;

#[derive(PartialEq)]
pub(super) struct Pages {
    patch: String,
    starts: Vec<usize>,
    header: Option<usize>,
}

impl Pages {
    pub(super) fn needed(text: &str) -> bool {
        text.len() > SPLIT_BYTES
            || text
                .lines()
                .enumerate()
                .any(|(i, line)| i >= SPLIT_ROWS || line.len() > SPLIT_LINE_BYTES)
    }

    pub(super) fn new(patch: String) -> Self {
        if let Some((header, starts)) = hunk_pages(&patch) {
            return Self {
                patch,
                starts,
                header: Some(header),
            };
        }
        let mut starts = vec![0];
        let mut start = 0;
        while start < patch.len() {
            let bound =
                patch.floor_char_boundary(start.saturating_add(PAGE_BYTES).min(patch.len()));
            let slice = &patch[start..bound];
            let mut newlines = slice.match_indices('\n');
            let end = if let Some((i, _)) = newlines.nth(PAGE_ROWS - 1) {
                start + i + 1
            } else if bound != patch.len()
                && let Some(i) = slice.rfind('\n')
            {
                start + i + 1
            } else {
                bound
            };
            starts.push(end);
            start = end;
        }
        Self {
            patch,
            starts,
            header: None,
        }
    }

    fn len(&self) -> usize {
        self.starts.len() - 1
    }

    fn text(&self, index: usize) -> &str {
        &self.patch[self.starts[index]..self.starts[index + 1]]
    }
}

// A complete unified hunk can be passed straight to NSH with its original file
// header and line numbers. Fragments of a giant hunk are only valid as raw text.
fn hunk_pages(patch: &str) -> Option<(usize, Vec<usize>)> {
    if patch
        .lines()
        .filter(|line| line.starts_with("diff --git "))
        .take(2)
        .count()
        != 1
        || patch.lines().any(|line| line.len() > SPLIT_LINE_BYTES)
    {
        return None;
    }
    let mut hunks = patch.match_indices("\n@@ ").map(|(i, _)| i + 1).peekable();
    let header = *hunks.peek()?;
    if header > PAGE_BYTES {
        return None;
    }
    let mut starts = vec![0];
    let mut rows = 0;
    while let Some(start) = hunks.next() {
        let end = hunks.peek().copied().unwrap_or(patch.len());
        let hunk_rows = patch[start..end].lines().count();
        if end - start + header > PAGE_BYTES || hunk_rows > PAGE_ROWS {
            return None;
        }
        let stored_header = if starts.len() == 1 { 0 } else { header };
        if rows > 0
            && (rows + hunk_rows > PAGE_ROWS || end - starts.last()? + stored_header > PAGE_BYTES)
        {
            starts.push(start);
            rows = 0;
        }
        rows += hunk_rows;
    }
    starts.push(patch.len());
    Some((header, starts))
}

pub(super) fn view_pages(path: String, pages: Arc<Pages>) -> impl IntoElement {
    let page = signal(0_usize);
    let count = pages.len();
    view()
        .size_full()
        .child(
            file_toolbar(path)
                .child(
                    text(move || {
                        let number = page.get() + 1;
                        tr(
                            &format!("差异 · 第 {number} / {count} 页"),
                            &format!("Diff · page {number} / {count}"),
                        )
                    })
                    .text_size(px(11.))
                    .text_color(move || theme().muted_foreground),
                )
                .child(
                    toolbar_icon(
                        tr("上一页", "Previous page"),
                        Icon::ChevronUp,
                        move || page.update(|i| *i = i.saturating_sub(1)),
                    )
                    .test_id("previous-patch-page"),
                )
                .child(
                    toolbar_icon(tr("下一页", "Next page"), Icon::ChevronDown, move || {
                        page.update(|i| *i = (*i + 1).min(count - 1))
                    })
                    .test_id("next-patch-page"),
                ),
        )
        .child(dynamic(move || {
            let index = page.get();
            let slice = pages.text(index);
            if let Some(header) = pages.header {
                let body = if index == 0 {
                    slice.to_owned()
                } else {
                    format!("{}{slice}", &pages.patch[..header])
                };
                return split_patch(body.into()).into_element();
            }
            scroll()
                .test_id("paged-diff")
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .child(
                    view().selectable(true).p(px(8.)).child(
                        text(slice.to_owned())
                            .font_family("monospace")
                            .text_size(px(12.))
                            .text_color(move || theme().foreground),
                    ),
                )
                .into_element()
        }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn LargeFile() -> impl IntoElement {
        let patch = format!("{}last line", "sample\n".repeat(200));
        view_pages("sample.txt".into(), Arc::new(Pages::new(patch)))
    }

    #[test]
    fn paging_shows_the_last_line_and_returns_to_the_first_page() {
        let mut app = nsh_testing::Headless::start(nsh_engine::EngineConfig::new(
            nsh_testing::windowed_root::<LargeFile>(),
        ))
        .unwrap();
        app.wait_for("id:paged-diff").unwrap();
        let last = |app: &nsh_testing::Headless| {
            app.screen().texts().iter().any(|s| s.contains("last line"))
        };
        assert!(!last(&app));
        let next = format!("role:button[{}]", tr("下一页", "Next page"));
        let prev = format!("role:button[{}]", tr("上一页", "Previous page"));
        app.press(&next).unwrap();
        app.press(&next).unwrap();
        app.wait_for("text:last line").unwrap();
        app.press(&prev).unwrap();
        assert!(!last(&app));
    }

    #[test]
    fn pages_preserve_long_and_multibyte_lines_and_bound_layout() {
        for patch in [
            "+x\n".repeat(200_000),
            format!("+{}\n", "x".repeat(250)).repeat(1500),
            format!("heading\r\n{}\ntrailer", "字🙂".repeat(20_000)),
        ] {
            assert!(Pages::needed(&patch));
            let pages = Pages::new(patch.clone());
            let chunks: Vec<_> = (0..pages.len()).map(|i| pages.text(i)).collect();
            assert!(
                chunks.iter().all(|p| !p.is_empty()
                    && p.len() <= PAGE_BYTES
                    && p.lines().count() <= PAGE_ROWS)
            );
            assert_eq!(chunks.concat(), patch);
        }
        assert!(!Pages::needed("@@ -1 +1 @@\n-old\n+new\n"));
    }

    #[test]
    fn complete_hunks_keep_their_file_header_and_original_line_numbers() {
        let header = "diff --git a/x b/x\n--- a/x\n+++ b/x\n";
        let hunk = "@@ -1234 +1234 @@\n-old\n+new\n";
        let patch = format!("{header}{}", hunk.repeat(1500));
        let pages = Pages::new(patch.clone());
        assert_eq!(pages.header, Some(header.len()));
        assert!(pages.len() > 1);
        assert!(pages.text(0).starts_with(header));
        assert!((1..pages.len()).all(|i| pages.text(i).starts_with("@@ -1234 +1234 @@\n")));
        assert_eq!(
            (0..pages.len()).map(|i| pages.text(i)).collect::<String>(),
            patch
        );
    }
}
