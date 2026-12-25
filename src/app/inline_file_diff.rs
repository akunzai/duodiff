//! The Inline panel (`GLOSSARY.md`): File Diff below the Directory Tree's
//! panes, on the session full-screen File Diff shares (ADR-0008).
//!
//! The panel decides how that session follows the selected row (ADR-0009):
//! `App` hands it [`Facts`] and carries out what it answers — open, close,
//! keep, ask before leaving staged edits, reload after a scan, or report a
//! failed load. The panel never holds the session itself.
//!
//! It also keeps its own state: the enabled toggle, whether it wants
//! keyboard focus and the row a focus request is waiting on, whether it fits
//! the terminal, the failed open it reports against a row, and a selection
//! the user declined to leave staged edits for.

use std::path::{Path, PathBuf};

/// What the inline File Diff panel shows for the selected Directory Tree row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineFileDiffState<'a> {
    /// No panel: disabled, a directory row, nothing selected, or a different
    /// screen.
    Hidden,
    Loading,
    /// The selected file could not be opened in the built-in diff.
    Unsupported(&'a str),
    /// The shared `FileDiffSession` is open on the selected row.
    Ready,
}

/// The selected Directory Tree row, as the panel needs it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SelectedRow<'a> {
    pub(crate) path: &'a Path,
    pub(crate) is_dir: bool,
}

impl<'a> From<&'a super::FlatRow> for SelectedRow<'a> {
    fn from(row: &'a super::FlatRow) -> Self {
        Self {
            path: &row.relative_path,
            is_dir: row.is_dir(),
        }
    }
}

/// The one thing keeping the panel off the Directory Tree's screen, the first
/// the user has to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Obstacle {
    /// The panel is switched off.
    Disabled,
    /// No row is selected, or a directory is.
    NoFile,
    /// The terminal is too short for it.
    NoRoom,
}

/// What the panel decides on: the Screen, the selection, and the shared
/// session, read by `App` at the moment of asking.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Facts<'a> {
    /// The Directory Tree is the Screen shown.
    pub(crate) on_tree: bool,
    /// Full-screen File Diff is open above the Directory Tree.
    pub(crate) file_diff_above_tree: bool,
    /// The session compares a file pair named on the command line, which has
    /// no Directory Tree (ADR-0004).
    pub(crate) file_pair: bool,
    /// The filter is being typed.
    pub(crate) filtering: bool,
    pub(crate) selected: Option<SelectedRow<'a>>,
    /// The row the session is open on.
    pub(crate) opened: Option<&'a Path>,
    /// The session holds staged edits not written yet.
    pub(crate) dirty: bool,
    /// A load is in flight.
    pub(crate) loading: bool,
    /// The load in flight re-reads what is already shown.
    pub(crate) reloading: bool,
}

impl Facts<'_> {
    /// Staged edits on a Directory Tree row, which the panel must not drop
    /// without asking.
    pub(crate) fn staged(&self) -> bool {
        !self.file_pair && self.opened.is_some() && self.dirty
    }

    fn selected_path(&self) -> Option<&Path> {
        self.selected.map(|row| row.path)
    }

    fn opened_on_selection(&self) -> bool {
        self.opened.is_some() && self.opened == self.selected_path()
    }
}

/// How the session follows the selection, once per event-loop pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Follow {
    /// Nothing to do.
    Keep,
    /// Open the session on the selected file.
    Open,
    /// Close the session: the selection is a directory or nothing.
    Close,
    /// The selection left the row with staged edits: ask what to do with
    /// them before following it (a Commands confirmation, ADR-0003).
    AskBeforeLeaving,
}

/// What a finished scan does to the session the panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AfterScan {
    /// Leave it: unwritten edits stay, and a save checks them against disk.
    Keep,
    /// Read the shown row again, keeping its diff on screen meanwhile.
    Reload,
    /// Close it; the next pass reopens whatever is selected.
    Close,
}

#[derive(Default)]
pub(crate) struct InlineFileDiffPanel {
    /// Whether the panel feature is enabled. Starts disabled; toggled
    /// through the `ToggleInlinePanel` Command (`i` by default). Enabling it
    /// does not by itself paint the panel — that still follows the selected
    /// row and the terminal's size.
    enabled: bool,
    /// Whether keyboard focus belongs to the panel rather than a tree pane.
    /// It takes effect only while the panel is shown
    /// (`App::inline_panel_focused`), so a panel that disappears under the
    /// keyboard hands it back without anything resetting this.
    focused: bool,
    /// The selection a focus request was left waiting on because the panel
    /// was not shown for it (`None` inside: no selection). Moving the
    /// selection anywhere else forgets the request; `J`/`K` ask again.
    waiting_on: Option<Option<PathBuf>>,
    /// Whether the last frame had room for the panel beside the tree, read
    /// from the layout while frame preparation sizes the viewports.
    fits: bool,
    /// A background open that failed, for the panel to report against its
    /// row: `FileDiffSession` forgets the row once an open fails (ADR-0007),
    /// so this is captured before that happens.
    error: Option<(PathBuf, String)>,
    /// A selection the user chose to stay on rather than leave staged edits
    /// for, when their row could not be selected again (`None` inside: no
    /// selection). Not asked about again until the session closes.
    declined: Option<Option<PathBuf>>,
}

impl InlineFileDiffPanel {
    /// What keeps the panel off the Directory Tree's screen, if anything.
    /// Steady while the selected row's load runs, so focus does not flicker
    /// with it.
    pub(crate) fn obstacle(&self, selected: Option<SelectedRow<'_>>) -> Option<Obstacle> {
        if !self.enabled {
            Some(Obstacle::Disabled)
        } else if selected.is_none_or(|row| row.is_dir) {
            Some(Obstacle::NoFile)
        } else if !self.fits {
            Some(Obstacle::NoRoom)
        } else {
            None
        }
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Flip the panel on or off, and report the new state.
    pub(crate) fn toggle_enabled(&mut self) -> bool {
        self.enabled = !self.enabled;
        self.enabled
    }

    pub(crate) fn wants_focus(&self) -> bool {
        self.focused
    }

    /// Ask for keyboard focus, or give it up. Either way a fresh start: a
    /// request now is not yet waiting on any row.
    pub(crate) fn set_focus(&mut self, focused: bool) {
        self.focused = focused;
        self.waiting_on = None;
    }

    /// Keep or forget a focus request the panel is not honoring, once per
    /// event-loop pass (ADR-0009), whichever way the selection moved: the
    /// keyboard, the Palette, or the mouse. A request waits on the row it
    /// was left on, and is forgotten as soon as the selection leaves it, so
    /// plain tree movement onto a file never hands focus to the panel.
    /// Other Screens move the selection without the tree, and leave the
    /// request for the return to it.
    pub(crate) fn settle_focus(&mut self, on_tree: bool, selected: Option<SelectedRow<'_>>) {
        if !self.focused || !on_tree {
            return;
        }
        let row = selected.map(|row| row.path);
        let shown = self.obstacle(selected).is_none();
        match &self.waiting_on {
            Some(waiting) if waiting.as_deref() != row => self.set_focus(false),
            _ if shown => self.waiting_on = None,
            _ => self.waiting_on = Some(row.map(Path::to_path_buf)),
        }
    }

    pub(crate) fn set_fits(&mut self, fits: bool) {
        self.fits = fits;
    }

    /// What the panel shows for the selected row.
    pub(crate) fn state(&self, facts: &Facts<'_>) -> InlineFileDiffState<'_> {
        if !self.enabled || !facts.on_tree {
            return InlineFileDiffState::Hidden;
        }
        let Some(row) = facts.selected.filter(|row| !row.is_dir) else {
            return InlineFileDiffState::Hidden;
        };
        if let Some(message) = self.error_for(row.path) {
            return InlineFileDiffState::Unsupported(message);
        }
        if !facts.opened_on_selection() {
            // The session is not (yet) open on this row: the next pass
            // queues a load for it, and showing nothing beats showing a
            // different row's diff.
            return InlineFileDiffState::Hidden;
        }
        // A reload keeps the diff on screen until the new one lands.
        if facts.loading && !facts.reloading {
            InlineFileDiffState::Loading
        } else {
            InlineFileDiffState::Ready
        }
    }

    /// How the session follows the selection this pass.
    pub(crate) fn follow(&self, facts: &Facts<'_>) -> Follow {
        if !facts.on_tree {
            return Follow::Keep;
        }
        // Staged edits are never closed under the user: a row change asks
        // first, except while the filter is typed or for a selection
        // already declined.
        if facts.staged() {
            let leaving = !facts.opened_on_selection()
                && !facts.filtering
                && !self.declined(facts.selected_path());
            return if leaving {
                Follow::AskBeforeLeaving
            } else {
                Follow::Keep
            };
        }
        if !self.enabled {
            return Follow::Keep;
        }
        match facts.selected {
            Some(row) if !row.is_dir => {
                // A failed open stays reported against its row instead of
                // retrying every pass, which would busy-loop a load that
                // only fails again.
                if facts.opened_on_selection() || self.error_for(row.path).is_some() {
                    Follow::Keep
                } else {
                    Follow::Open
                }
            }
            _ if facts.opened.is_some() => Follow::Close,
            _ => Follow::Keep,
        }
    }

    /// A finished scan made the panel's diff describe files as they were.
    /// Says what to do with the session; the caller also forgets the
    /// remembered failure, which may no longer hold.
    pub(crate) fn after_scan(&self, facts: &Facts<'_>) -> AfterScan {
        if facts.dirty {
            AfterScan::Keep
        } else if !facts.loading && facts.opened_on_selection() {
            AfterScan::Reload
        } else {
            AfterScan::Close
        }
    }

    /// Whether leaving full-screen File Diff hands the session back to the
    /// panel, staged edits included, instead of closing it.
    pub(crate) fn keeps_session(&self, facts: &Facts<'_>) -> bool {
        self.enabled && !facts.file_pair && facts.file_diff_above_tree
    }

    /// A load for `row` failed. On the Directory Tree the panel reports it
    /// against the row, whichever presentation started the load, since the
    /// panel is what the user now sees; anywhere else the error comes back
    /// for the caller to raise.
    pub(crate) fn take_failure(
        &mut self,
        on_tree: bool,
        row: Option<PathBuf>,
        error: String,
    ) -> Option<String> {
        match row.filter(|_| on_tree) {
            Some(path) => {
                self.error = Some((path, error));
                None
            }
            None => Some(error),
        }
    }

    /// Forget the failed open held against a row: the session opened, or a
    /// scan read the files again.
    pub(crate) fn forget_failure(&mut self) {
        self.error = None;
    }

    /// The session closed: forget what was held against its rows.
    pub(crate) fn session_closed(&mut self) {
        self.error = None;
        self.declined = None;
    }

    /// Stay on a selection rather than leave staged edits for it, when the
    /// staged row cannot be selected again; it is not asked about again.
    pub(crate) fn decline(&mut self, selected: Option<PathBuf>) {
        self.declined = Some(selected);
    }

    fn error_for(&self, path: &Path) -> Option<&str> {
        self.error
            .as_ref()
            .and_then(|(p, message)| (p == path).then_some(message.as_str()))
    }

    fn declined(&self, selected: Option<&Path>) -> bool {
        self.declined
            .as_ref()
            .is_some_and(|declined| declined.as_deref() == selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str) -> Option<SelectedRow<'_>> {
        Some(SelectedRow {
            path: Path::new(path),
            is_dir: false,
        })
    }

    fn dir(path: &str) -> Option<SelectedRow<'_>> {
        Some(SelectedRow {
            path: Path::new(path),
            is_dir: true,
        })
    }

    fn enabled() -> InlineFileDiffPanel {
        let mut panel = InlineFileDiffPanel::default();
        panel.toggle_enabled();
        panel
    }

    fn focused_and_fitting() -> InlineFileDiffPanel {
        let mut panel = enabled();
        panel.set_fits(true);
        panel.set_focus(true);
        panel
    }

    #[test]
    fn an_obstacle_names_the_first_thing_the_user_has_to_change() {
        let mut panel = InlineFileDiffPanel::default();
        assert_eq!(panel.obstacle(None), Some(Obstacle::Disabled));
        panel.toggle_enabled();
        assert_eq!(panel.obstacle(None), Some(Obstacle::NoFile));
        assert_eq!(panel.obstacle(dir("b")), Some(Obstacle::NoFile));
        assert_eq!(panel.obstacle(file("a")), Some(Obstacle::NoRoom));
        panel.set_fits(true);
        assert_eq!(panel.obstacle(file("a")), None);
    }

    #[test]
    fn staged_edits_count_only_for_a_directory_tree_row() {
        let staged = Facts {
            opened: Some(Path::new("a")),
            dirty: true,
            ..Facts::default()
        };
        assert!(staged.staged());
        for not_staged in [
            Facts {
                dirty: false,
                ..staged
            },
            Facts {
                opened: None,
                ..staged
            },
            Facts {
                file_pair: true,
                ..staged
            },
        ] {
            assert!(!not_staged.staged(), "{not_staged:?}");
        }
    }

    #[test]
    fn a_waiting_focus_request_is_forgotten_once_the_selection_moves_on() {
        let mut panel = focused_and_fitting();
        panel.settle_focus(true, dir("b"));
        panel.settle_focus(true, dir("b"));
        assert!(panel.wants_focus(), "still on the row it waits on");
        panel.settle_focus(true, file("c"));
        assert!(!panel.wants_focus(), "moved on without asking again");
    }

    #[test]
    fn asking_again_on_a_new_row_starts_the_wait_over() {
        let mut panel = focused_and_fitting();
        panel.settle_focus(true, dir("b"));
        panel.set_focus(true);
        panel.settle_focus(true, file("c"));
        assert!(panel.wants_focus());
        panel.settle_focus(true, file("a"));
        assert!(panel.wants_focus(), "honored, so not waiting on any row");
    }

    #[test]
    fn a_request_waits_out_a_panel_that_does_not_fit() {
        let mut panel = focused_and_fitting();
        panel.set_fits(false);
        panel.settle_focus(true, file("a"));
        panel.set_fits(true);
        panel.settle_focus(true, file("a"));
        assert!(panel.wants_focus(), "room again on the same row");
    }

    #[test]
    fn other_screens_leave_a_waiting_request_alone() {
        let mut panel = focused_and_fitting();
        panel.settle_focus(true, dir("b"));
        panel.settle_focus(false, file("c"));
        assert!(panel.wants_focus());
    }

    fn on_tree<'a>(selected: Option<SelectedRow<'a>>, opened: Option<&'a str>) -> Facts<'a> {
        Facts {
            on_tree: true,
            selected,
            opened: opened.map(Path::new),
            ..Facts::default()
        }
    }

    #[test]
    fn follow_opens_a_newly_selected_file_and_keeps_the_open_one() {
        let panel = enabled();
        assert_eq!(panel.follow(&on_tree(file("a"), None)), Follow::Open);
        assert_eq!(panel.follow(&on_tree(file("b"), Some("a"))), Follow::Open);
        assert_eq!(panel.follow(&on_tree(file("a"), Some("a"))), Follow::Keep);
    }

    #[test]
    fn follow_closes_for_a_directory_or_no_selection() {
        let panel = enabled();
        assert_eq!(panel.follow(&on_tree(dir("d"), Some("a"))), Follow::Close);
        assert_eq!(panel.follow(&on_tree(None, Some("a"))), Follow::Close);
        assert_eq!(panel.follow(&on_tree(dir("d"), None)), Follow::Keep);
    }

    #[test]
    fn follow_does_nothing_when_disabled_or_off_the_tree() {
        let panel = InlineFileDiffPanel::default();
        assert_eq!(panel.follow(&on_tree(file("a"), None)), Follow::Keep);
        let panel = enabled();
        let facts = Facts {
            on_tree: false,
            ..on_tree(file("a"), None)
        };
        assert_eq!(panel.follow(&facts), Follow::Keep);
    }

    #[test]
    fn follow_does_not_retry_a_failed_open_on_its_row() {
        let mut panel = enabled();
        assert_eq!(
            panel.take_failure(true, Some("a".into()), "binary".into()),
            None
        );
        assert_eq!(panel.follow(&on_tree(file("a"), None)), Follow::Keep);
        assert_eq!(panel.follow(&on_tree(file("b"), None)), Follow::Open);
    }

    #[test]
    fn follow_asks_before_leaving_staged_edits() {
        let panel = enabled();
        let staged = |selected| Facts {
            dirty: true,
            ..on_tree(selected, Some("a"))
        };
        assert_eq!(panel.follow(&staged(file("b"))), Follow::AskBeforeLeaving);
        assert_eq!(panel.follow(&staged(dir("d"))), Follow::AskBeforeLeaving);
        assert_eq!(panel.follow(&staged(file("a"))), Follow::Keep);
        let typing = Facts {
            filtering: true,
            ..staged(file("b"))
        };
        assert_eq!(panel.follow(&typing), Follow::Keep);
    }

    #[test]
    fn follow_does_not_ask_again_for_a_declined_selection_until_the_session_closes() {
        let mut panel = enabled();
        let staged = Facts {
            dirty: true,
            ..on_tree(file("b"), Some("a"))
        };
        panel.decline(Some("b".into()));
        assert_eq!(panel.follow(&staged), Follow::Keep);
        panel.session_closed();
        assert_eq!(panel.follow(&staged), Follow::AskBeforeLeaving);
    }

    #[test]
    fn staged_edits_of_a_file_pair_are_not_the_panels() {
        let panel = enabled();
        let facts = Facts {
            dirty: true,
            file_pair: true,
            ..on_tree(file("b"), Some("a"))
        };
        assert_eq!(panel.follow(&facts), Follow::Open);
    }

    #[test]
    fn state_shows_loading_until_the_first_read_lands_and_keeps_a_reload_on_screen() {
        let panel = enabled();
        let loading = Facts {
            loading: true,
            ..on_tree(file("a"), Some("a"))
        };
        assert_eq!(panel.state(&loading), InlineFileDiffState::Loading);
        let reloading = Facts {
            reloading: true,
            ..loading
        };
        assert_eq!(panel.state(&reloading), InlineFileDiffState::Ready);
        assert_eq!(
            panel.state(&on_tree(file("a"), Some("a"))),
            InlineFileDiffState::Ready
        );
    }

    #[test]
    fn state_hides_another_rows_diff_and_directories() {
        let panel = enabled();
        assert_eq!(
            panel.state(&on_tree(file("b"), Some("a"))),
            InlineFileDiffState::Hidden
        );
        assert_eq!(
            panel.state(&on_tree(dir("d"), Some("a"))),
            InlineFileDiffState::Hidden
        );
        assert_eq!(
            InlineFileDiffPanel::default().state(&on_tree(file("a"), Some("a"))),
            InlineFileDiffState::Hidden
        );
    }

    #[test]
    fn state_reports_a_failed_open_on_its_row_only() {
        let mut panel = enabled();
        panel.take_failure(true, Some("a".into()), "binary".into());
        assert_eq!(
            panel.state(&on_tree(file("a"), None)),
            InlineFileDiffState::Unsupported("binary")
        );
        assert_eq!(
            panel.state(&on_tree(file("b"), None)),
            InlineFileDiffState::Hidden
        );
        panel.forget_failure();
        assert_eq!(
            panel.state(&on_tree(file("a"), None)),
            InlineFileDiffState::Hidden
        );
    }

    #[test]
    fn a_failure_off_the_tree_comes_back_to_the_caller() {
        let mut panel = enabled();
        assert_eq!(
            panel.take_failure(false, Some("a".into()), "gone".into()),
            Some("gone".into())
        );
        assert_eq!(
            panel.take_failure(true, None, "gone".into()),
            Some("gone".into())
        );
        assert_eq!(
            panel.state(&on_tree(file("a"), None)),
            InlineFileDiffState::Hidden
        );
    }

    #[test]
    fn after_scan_reloads_the_shown_row_keeps_staged_edits_and_closes_the_rest() {
        let panel = enabled();
        assert_eq!(
            panel.after_scan(&on_tree(file("a"), Some("a"))),
            AfterScan::Reload
        );
        let dirty = Facts {
            dirty: true,
            ..on_tree(file("b"), Some("a"))
        };
        assert_eq!(panel.after_scan(&dirty), AfterScan::Keep);
        assert_eq!(
            panel.after_scan(&on_tree(file("b"), Some("a"))),
            AfterScan::Close
        );
        let loading = Facts {
            loading: true,
            ..on_tree(file("a"), Some("a"))
        };
        assert_eq!(panel.after_scan(&loading), AfterScan::Close);
    }

    #[test]
    fn keeps_session_only_when_enabled_and_file_diff_is_above_the_tree() {
        let above = Facts {
            file_diff_above_tree: true,
            ..Facts::default()
        };
        assert!(enabled().keeps_session(&above));
        assert!(!InlineFileDiffPanel::default().keeps_session(&above));
        assert!(!enabled().keeps_session(&Facts::default()));
        let pair = Facts {
            file_pair: true,
            ..above
        };
        assert!(!enabled().keeps_session(&pair));
    }
}
