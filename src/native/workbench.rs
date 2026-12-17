use super::{ActiveRead, Ui, worker};
use crate::git::{
    Commit, DiffTarget, Git, History, HistoryScope, HistoryStream, LineStatistics, Repository,
    Worktree,
};
use crate::i18n::{LocalizedText, messages};
use futures_util::future::{AbortHandle, Abortable};
use nsh_core::{element::async_computed, prelude::*};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

mod layout;
mod lists;
pub(super) use lists::file_status_badge;
#[cfg(test)]
mod tests;

const COMMIT_ROW_HEIGHT: f32 = 32.;
const WORKTREE_CACHE_TTL: Duration = Duration::from_secs(30);

// Worktree refreshes reuse the same commit history. Compare its identity
// without walking every loaded commit on the UI thread.
#[derive(Clone)]
struct SearchHistory(Arc<History<Commit>>);

impl PartialEq for SearchHistory {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

fn history_matches(
    repository: Signal<Option<Arc<Repository>>>,
    query: Signal<String>,
) -> Resource<Arc<Vec<usize>>, ()> {
    let history = computed(move || {
        repository.with(|repo| repo.as_ref().map(|r| SearchHistory(r.commits.clone())))
    });
    async_computed(move || {
        let query = query.with(|q| q.to_lowercase());
        let history = (!query.is_empty()).then(|| history.get()).flatten();
        async move {
            let Some(SearchHistory(history)) = history else {
                return Ok(Arc::default());
            };
            async_io::Timer::after(Duration::from_millis(130)).await;
            // Cancelling the resource also stops a scan already on a worker.
            let (handle, _) = AbortHandle::new_pair();
            let _cancel = ActiveRead(Some(handle.clone()));
            Ok(blocking::unblock(move || {
                let mut indices = Vec::new();
                for (index, commit) in history.iter().enumerate() {
                    if index % 256 == 0 && handle.is_aborted() {
                        break;
                    }
                    if commit.id.contains(&query)
                        || commit.author.to_lowercase().contains(&query)
                        || commit.subject.to_lowercase().contains(&query)
                    {
                        indices.push(index);
                    }
                }
                Arc::new(indices)
            })
            .await)
        }
    })
}

#[derive(Default)]
struct WorktreeCache {
    listed: Option<Instant>,
    listing: ActiveRead,
    statuses: HashMap<PathBuf, (Instant, LocalizedText)>,
}

// At most two mounted options run Git status concurrently, including while
// the menu is dismissed or a virtualized option scrolls out of view.
struct WorktreePermit(async_channel::Receiver<()>);

impl Drop for WorktreePermit {
    fn drop(&mut self) {
        let _ = self.0.try_recv();
    }
}

fn initial_history_limit(height: f32) -> usize {
    // With details closed only the title, toolbar and column labels sit above the rows.
    let available = height - super::title_bar::HEIGHT - 40. - 28.;
    2 * (available / COMMIT_ROW_HEIGHT).ceil().max(1.) as usize
}

#[derive(Default)]
struct Reader {
    epoch: u64,
    busy: bool,
    stream: Option<HistoryStream>,
    viewport: Option<(usize, usize)>,
    history_requested: bool,
    last_lists: Option<Instant>,
    last_refresh: Option<Instant>,
    idle_polls: u8,
    refresh_requested: bool,
    last_stats: Option<Instant>,
    last_stats_count: Option<Instant>,
    stats_stamp: Option<u64>,
    stats_requested: bool,
    retry_history: Option<Instant>,
    stats_pending: bool,
    task_id: u64,
    tasks: Vec<(u64, AbortHandle)>,
}

fn refresh_interval(idle_polls: u8) -> Duration {
    Duration::from_secs((3_u64 << idle_polls.min(5)).min(60))
}

fn reusable_stats_stamp(
    stamp: Option<u64>,
    last_count: Option<Instant>,
    now: Instant,
) -> Option<u64> {
    // Files on a coarse timestamp filesystem can change contents without changing
    // size or mtime. Periodically recount even when the metadata looks identical.
    last_count
        .filter(|at| now.duration_since(*at) < Duration::from_secs(900))
        .and(stamp)
}

impl Drop for Reader {
    fn drop(&mut self) {
        for (_, task) in self.tasks.drain(..) {
            task.abort();
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Workbench {
    repository: Signal<Option<Arc<Repository>>>,
    git: Stored<Option<Git>>,
    reader: Stored<Reader>,
    pub(super) poll_interval: Signal<Duration>,
    opening: Stored<ActiveRead>,
    status: Signal<String>,
    last_read_label: Signal<String>,
    stats: Signal<Option<Arc<LineStatistics>>>,
    statistics_error: Signal<String>,
    history_query: Signal<String>,
    matches: Resource<Arc<Vec<usize>>, ()>,
    file_query: Signal<String>,
    collapsed: Signal<[bool; 2]>,
    stash_tab: Signal<bool>,
    history_field: ElementRef,
    history_list: ElementRef,
    branches_open: Signal<bool>,
    worktrees: Signal<Vec<Worktree>>,
    worktrees_open: Signal<bool>,
    worktree_cache: Stored<WorktreeCache>,
    worktree_slots: Stored<(async_channel::Sender<()>, async_channel::Receiver<()>)>,
    selected: Signal<Option<Selection>>,
    switching: Stored<bool>,
}

#[derive(Clone, PartialEq)]
enum Selection {
    File(bstr::BString),
    Commit(String),
    Stash(String),
}

impl Workbench {
    pub(super) fn new() -> Self {
        let repository = signal_with(None, SignalEquals::Never);
        let history_query = signal(String::new());
        Self {
            repository,
            git: stored(None),
            reader: stored(Reader::default()),
            poll_interval: signal(refresh_interval(0)),
            opening: stored(ActiveRead::default()),
            status: signal(String::new()),
            last_read_label: signal(String::new()),
            stats: signal_with(None, SignalEquals::Never),
            statistics_error: signal(String::new()),
            history_query,
            matches: history_matches(repository, history_query),
            file_query: signal(String::new()),
            collapsed: signal([false; 2]),
            stash_tab: signal(false),
            history_field: element_ref(),
            history_list: element_ref(),
            branches_open: signal(false),
            worktrees: signal_with(vec![], SignalEquals::Never),
            worktrees_open: signal(false),
            worktree_cache: stored(WorktreeCache::default()),
            worktree_slots: stored(async_channel::bounded(2)),
            selected: signal(None),
            switching: stored(false),
        }
    }

    pub(super) fn has_repo(self) -> bool {
        self.repository.with(Option::is_some)
    }
    pub(super) fn project_root(self) -> Option<PathBuf> {
        self.repository.with(|r| r.as_ref().map(|r| r.root.clone()))
    }
    pub(super) fn project_tooltip(self) -> String {
        self.project_root().map_or_else(String::new, |root| {
            messages().last_read(root.display(), self.last_read_label.get())
        })
    }
    pub(super) fn status(self) -> String {
        self.status.get()
    }
    pub(super) fn use_git(self, git: Git) {
        self.git.replace(Some(git));
    }
    pub(super) fn focus_history(self) {
        self.history_field.focus();
    }
    pub(super) fn show_branches(self) {
        if self.has_repo() {
            self.branches_open.update(|open| *open = !*open);
        }
    }

    fn reset_reader(self) -> u64 {
        self.poll_interval.set(refresh_interval(0));
        self.reader.with(|reader| {
            let epoch = reader.epoch.wrapping_add(1);
            *reader = Reader::default();
            reader.epoch = epoch;
            epoch
        })
    }

    // Every read belongs to one repository and history scope. Aborting the
    // future drops its Git children (kill_on_drop); checkout is a write and
    // uses the window worker directly so its process can finish.
    fn read<T: Send + 'static>(
        self,
        work: impl Future<Output = T> + Send + 'static,
        done: impl FnOnce(T) + 'static,
    ) {
        let (handle, registration) = AbortHandle::new_pair();
        let (epoch, task) = self.reader.with(|r| {
            r.task_id = r.task_id.wrapping_add(1);
            r.tasks.push((r.task_id, handle));
            (r.epoch, r.task_id)
        });
        worker(Abortable::new(work, registration), move |result| {
            if self.current(epoch) {
                self.reader.with(|r| r.tasks.retain(|(id, _)| *id != task));
                if let Ok(result) = result {
                    done(result);
                }
            }
        });
    }

    fn current(self, epoch: u64) -> bool {
        self.reader
            .try_with(|reader| reader.epoch == epoch)
            .unwrap_or(false)
    }

    pub(super) fn cancel_open(self) {
        if self.opening.replace(ActiveRead::default()).0.is_some() {
            self.status.set(String::new());
        }
    }

    pub(super) fn close(self, ui: Ui) {
        self.cancel_open();
        self.clear_project_state(ui);
        self.git.replace(None);
        self.repository.set(None);
    }

    fn clear_project_state(self, ui: Ui) {
        self.reset_reader();
        self.switching.replace(false);
        self.status.set(String::new());
        self.last_read_label.set(String::new());
        self.stats.set(None);
        self.statistics_error.set(String::new());
        self.history_query.set(String::new());
        self.file_query.set(String::new());
        self.collapsed.set([false; 2]);
        self.stash_tab.set(false);
        self.branches_open.set(false);
        self.worktrees_open.set(false);
        self.worktree_cache.replace(WorktreeCache::default());
        self.worktrees.set(vec![]);
        self.selected.set(None);
        ui.detail.close();
    }

    pub(super) fn open(self, ui: Ui, git: Git, path: PathBuf) {
        // Keep the displayed repository and its reads alive until the new one is ready.
        // Replacing this slot cancels just the previous open request.
        let (request, registration) = AbortHandle::new_pair();
        self.opening.replace(ActiveRead(Some(request.clone())));
        self.status.set(messages().loading_project().into());
        let limit = initial_history_limit(untracked(window).height.0);
        worker(
            Abortable::new(
                async move {
                    let result = git.open(&path, limit).await;
                    (git, result)
                },
                registration,
            ),
            move |result| {
                let Ok((git, result)) = result else { return };
                // A completed Git read may still be queued when another menu item is chosen.
                if request.is_aborted() {
                    return;
                }
                self.opening.with(|slot| slot.0 = None);
                match result {
                    Ok(repo) => {
                        nsh_core::element::batch(|| {
                            self.clear_project_state(ui);
                            self.use_git(git);
                            ui.remember(&repo.root);
                            self.install(repo);
                        });
                        self.statistics(true);
                    }
                    Err(err) => {
                        self.status.set(String::new());
                        ui.notice(format!("{err:#}"));
                    }
                }
            },
        );
    }

    fn install(self, repo: Repository) {
        self.repository.set(Some(Arc::new(repo)));
        self.record_read();
        self.reader.with(|reader| {
            reader.busy = false;
            reader.last_lists = Some(Instant::now());
            reader.last_refresh = reader.last_lists;
        });
        self.status.set(String::new());
    }

    fn record_read(self) {
        self.last_read_label
            .set(chrono::Local::now().format("%H:%M:%S").to_string());
    }

    fn data(self) -> Option<(Git, Arc<Repository>)> {
        Some((self.git.get()?, self.repository.get_untracked()?))
    }

    pub(super) fn on_focus(self) {
        if self.reader.with(|r| {
            r.last_refresh
                .is_none_or(|at| at.elapsed() >= refresh_interval(0))
        }) {
            self.request_refresh();
        }
    }

    fn request_refresh(self) {
        self.reader.with(|r| r.refresh_requested = true);
        self.poll_interval.set(refresh_interval(0));
        self.tick();
    }

    pub(super) fn tick(self) {
        let Some((git, repo)) = self.data() else {
            return;
        };
        let read = self.reader.with(|r| {
            if r.busy {
                return None;
            }
            let forced = std::mem::take(&mut r.refresh_requested);
            r.busy = true;
            Some((
                r.viewport.is_none_or(|(first, _)| first <= 1),
                forced
                    || r.idle_polls >= 5
                    || r.last_lists
                        .is_none_or(|t| t.elapsed() >= Duration::from_secs(60)),
                forced,
            ))
        });
        let Some((top, lists, forced)) = read else {
            return;
        };
        self.reader.with(|r| r.last_refresh = Some(Instant::now()));
        let limit = initial_history_limit(untracked(window).height.0);
        self.read(
            async move { git.refresh(&repo, top, lists, limit).await },
            move |res| {
                let interval = self.reader.with(|r| {
                    r.busy = false;
                    r.idle_polls = if forced || r.refresh_requested || matches!(res, Ok(Some(_))) {
                        0
                    } else {
                        r.idle_polls.saturating_add(1)
                    };
                    if lists && res.is_ok() {
                        r.last_lists = Some(Instant::now());
                    }
                    if res.is_ok() {
                        r.last_refresh = Some(Instant::now());
                    }
                    refresh_interval(r.idle_polls)
                });
                self.poll_interval.set(interval);
                match res {
                    Ok(next) => {
                        self.record_read();
                        self.status.set(String::new());
                        let changed_files = if let Some(next) = next {
                            let (changed_files, history_changed) =
                                self.repository.with_untracked(|previous| {
                                    previous.as_ref().map_or((true, true), |r| {
                                        (
                                            !Arc::ptr_eq(&r.changes, &next.changes)
                                                || r.head != next.head,
                                            !Arc::ptr_eq(&r.commits, &next.commits),
                                        )
                                    })
                                });
                            self.repository.set(Some(Arc::new(next)));
                            if history_changed {
                                self.reader.with(|r| {
                                    r.stream = None;
                                    r.retry_history = None;
                                });
                            }
                            changed_files
                        } else {
                            false
                        };
                        self.statistics(
                            changed_files
                                || (forced && self.reader.with(|r| r.stats_stamp.is_some())),
                        );
                    }
                    Err(err) => self
                        .status
                        .set(messages().refresh_failed(format!("{err:#}"))),
                }
                self.continue_history();
            },
        );
    }

    fn statistics(self, changed: bool) {
        let Some((git, repo)) = self.data() else {
            return;
        };
        let start = self.reader.with(|r| {
            if r.stats_pending {
                r.stats_requested |= changed;
                return None;
            }
            // A bounded metadata check is enough for typical worktrees. For very
            // large changesets use a slower full refresh and still react to new status.
            let period = Duration::from_secs(if r.stats_stamp.is_some() { 30 } else { 300 });
            if !changed && r.last_stats.is_some_and(|t| t.elapsed() < period) {
                return None;
            }
            r.stats_pending = true;
            r.last_stats = Some(Instant::now());
            Some(reusable_stats_stamp(
                r.stats_stamp,
                r.last_stats_count,
                Instant::now(),
            ))
        });
        let Some(previous_stamp) = start else { return };
        self.read(
            async move {
                let stamp = repo.statistics_stamp();
                if stamp.is_some() && stamp == previous_stamp {
                    return anyhow::Ok((stamp, None));
                }
                if repo.changes.is_empty() {
                    return Ok((stamp, Some(LineStatistics::default())));
                }
                git.line_statistics(
                    &repo.root,
                    DiffTarget::WorkingTree {
                        head: repo.head.as_deref(),
                    },
                    &repo.changes,
                )
                .await
                .map(|stats| (stamp, Some(stats)))
            },
            move |result| {
                let pending = self.reader.with(|r| {
                    r.stats_pending = false;
                    std::mem::take(&mut r.stats_requested)
                });
                if pending {
                    self.statistics(true);
                    return;
                }
                match result {
                    Ok((stamp, stats)) => {
                        self.reader.with(|r| r.stats_stamp = stamp);
                        if let Some(stats) = stats {
                            self.reader
                                .with(|r| r.last_stats_count = Some(Instant::now()));
                            self.stats.set(Some(Arc::new(stats)));
                        }
                        self.statistics_error.set(String::new());
                    }
                    Err(err) => {
                        self.reader.with(|r| r.stats_stamp = None);
                        self.stats.set(None);
                        self.statistics_error.set(format!("{err:#}"));
                    }
                }
            },
        );
    }

    fn request_history_page(self) {
        self.reader.with(|r| r.history_requested = true);
        self.continue_history();
    }

    fn continue_history(self) {
        let Some((git, repo)) = self.data() else {
            return;
        };
        if repo.history_complete
            || repo.commits.is_empty()
            || !self.history_query.get_untracked().is_empty()
        {
            self.reader.with(|r| r.history_requested = false);
            return;
        }
        let action = self.reader.with(|r| {
            if !r.history_requested || r.busy || r.retry_history.is_some_and(|t| t > Instant::now())
            {
                return None;
            }
            r.busy = true;
            Some(r.stream.take())
        });
        let Some(stream) = action else {
            return;
        };
        self.read(
            async move {
                let mut stream = match stream {
                    Some(s) => s,
                    None => HistoryStream::start(&git, &repo)?,
                };
                let next = stream.extend(&repo).await?;
                let stream = (!next.history_complete).then_some(stream);
                anyhow::Ok((next, stream))
            },
            move |result| {
                self.reader.with(|r| r.busy = false);
                match result {
                    Ok((next, stream)) => {
                        self.reader.with(|r| {
                            r.stream = stream;
                            r.retry_history = None;
                            r.history_requested = false;
                        });
                        self.repository.set(Some(Arc::new(next)));
                        self.status.set(String::new());
                    }
                    Err(err) => {
                        self.reader.with(|r| {
                            r.retry_history = Some(Instant::now() + Duration::from_secs(60))
                        });
                        self.status
                            .set(messages().history_retry(format!("{err:#}")));
                    }
                }
            },
        );
    }

    fn filtered(self) -> Option<Arc<Vec<usize>>> {
        if self.history_query.with(String::is_empty) {
            return None;
        }
        Some(if self.matches.loading() {
            Arc::default()
        } else {
            self.matches.get().unwrap_or_default()
        })
    }

    fn browse(self, ui: Ui, scope: HistoryScope) {
        let Some((git, repo)) = self.data() else {
            return;
        };
        if self.switching.get() || repo.history_scope == scope {
            return;
        }
        self.reset_reader();
        self.reader.with(|r| r.busy = true);
        self.status.set(messages().loading_project().into());
        let limit = initial_history_limit(untracked(window).height.0);
        self.read(
            async move { git.browse(&repo, scope, limit).await },
            move |result| match result {
                Ok(repo) => {
                    self.history_list
                        .scroll_to_index(0, Percentage(0.), px(0.), false);
                    ui.detail.close();
                    self.install(repo);
                }
                Err(err) => {
                    self.reader.with(|r| r.busy = false);
                    self.status.set(String::new());
                    ui.notice(format!("{err:#}"));
                }
            },
        );
    }

    fn switch(self, ui: Ui, branch: String) {
        let Some((git, repo)) = self.data() else {
            return;
        };
        if self.switching.replace(true) {
            return;
        }
        let epoch = self.reset_reader();
        self.reader.with(|r| r.busy = true);
        self.status.set(messages().switching_branch().into());
        let root = repo.root.clone();
        let refresh_git = git.clone();
        let refresh_root = root.clone();
        worker(
            async move { git.switch_branch(&root, &branch).await },
            move |result| {
                if !self.current(epoch) {
                    return;
                }
                self.switching.replace(false);
                self.reader.with(|r| r.busy = false);
                match result {
                    Ok(()) if self.opening.with(|slot| slot.0.is_some()) => {
                        // Refresh the current checkout without superseding a project selection.
                        self.request_refresh();
                    }
                    Ok(()) => self.open(ui, refresh_git, refresh_root),
                    Err(err) => {
                        self.status.set(String::new());
                        ui.notice(format!("{err:#}"));
                    }
                }
            },
        );
    }

    fn set_worktree_menu(self, ui: Ui, open: bool) {
        self.worktrees_open.set(open);
        if !open {
            self.worktree_cache
                .with(|cache| cache.listing = ActiveRead::default());
            return;
        }
        let fresh = self.worktree_cache.with(|cache| {
            cache.listing.0.is_some()
                || cache
                    .listed
                    .is_some_and(|at| at.elapsed() < WORKTREE_CACHE_TTL)
        });
        if fresh {
            return;
        }
        let Some((git, repo)) = self.data() else {
            return;
        };
        let (cancel, registration) = AbortHandle::new_pair();
        self.worktree_cache
            .with(|cache| cache.listing = ActiveRead(Some(cancel.clone())));
        worker(
            Abortable::new(
                async move { git.worktree_entries(&repo.root).await },
                registration,
            ),
            move |result| {
                let Ok(result) = result else { return };
                if cancel.is_aborted() {
                    return;
                }
                self.worktree_cache
                    .with(|cache| cache.listing = ActiveRead::default());
                match result {
                    Ok(trees) => {
                        self.worktree_cache.with(|cache| {
                            cache.listed = Some(Instant::now());
                            cache
                                .statuses
                                .retain(|_, (at, _)| at.elapsed() < WORKTREE_CACHE_TTL);
                        });
                        self.worktrees.set(trees);
                    }
                    Err(err) => ui.notice(messages().worktrees_failed(err)),
                }
            },
        );
    }

    fn worktree_row_status(self, tree: &Worktree) -> Signal<Option<LocalizedText>> {
        let Some((git, repo)) = self.data() else {
            return signal(None);
        };
        if tree.path == repo.root {
            return signal(Some(Git::worktree_change_count(repo.changes.len())));
        }
        let cached = self
            .worktree_cache
            .with(|cache| cache.statuses.get(&tree.path).cloned());
        let fresh = cached
            .as_ref()
            .is_some_and(|(at, _)| at.elapsed() < WORKTREE_CACHE_TTL);
        let label = signal(cached.map(|(_, label)| label));
        if fresh || !tree.available || !self.worktrees_open.get_untracked() {
            return label;
        }

        let path = tree.path.clone();
        let (sender, receiver) = self.worktree_slots.get();
        let (cancel, registration) = AbortHandle::new_pair();
        let on_close = cancel.clone();
        effect(move || {
            if !self.worktrees_open.get() {
                on_close.abort();
            }
        });
        let on_dispose = cancel.clone();
        cleanup(move || on_dispose.abort());
        // A row waits for a slot on the UI executor. Only active Git reads
        // occupy a worker thread, and recycling the row drops its waiter.
        spawn(async move {
            if sender.send(()).await.is_err() {
                return;
            }
            let permit = WorktreePermit(receiver);
            if cancel.is_aborted() {
                return;
            }
            worker(
                async move {
                    let _permit = permit;
                    Abortable::new(git.worktree_status(&path), registration)
                        .await
                        .map(|status| (path, status))
                },
                move |result| {
                    if let Ok((path, status)) = result
                        && !cancel.is_aborted()
                    {
                        self.worktree_cache.with(|cache| {
                            cache
                                .statuses
                                .insert(path, (Instant::now(), status.clone()));
                        });
                        label.try_set(Some(status));
                    }
                },
            );
        });
        label
    }
}
