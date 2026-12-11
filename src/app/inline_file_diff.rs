//! The inline File Diff panel's own state: its enabled toggle, whether it
//! wants keyboard focus, whether it fits the terminal, and the background-open
//! error it tracks against the selected row.
//!
//! Owned by [`App::inline_panel`](super::App::inline_panel)/
//! [`App::inline_panel_mut`](super::App::inline_panel_mut); production code
//! reaches it only through the `App` methods that wrap these.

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

    pub(crate) fn set_focus(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub(crate) fn fits(&self) -> bool {
        self.fits
    }

    pub(crate) fn set_fits(&mut self, fits: bool) {
        self.fits = fits;
    }

    /// The background-open error held against `path`, if any.
    pub(crate) fn error_for(&self, path: &Path) -> Option<&str> {
        self.error
            .as_ref()
            .and_then(|(p, message)| (p == path).then_some(message.as_str()))
    }

    pub(crate) fn set_error(&mut self, path: PathBuf, message: String) {
        self.error = Some((path, message));
    }

    pub(crate) fn clear_error(&mut self) {
        self.error = None;
    }

    pub(crate) fn declined(&self, selected: Option<&Path>) -> bool {
        self.declined
            .as_ref()
            .is_some_and(|declined| declined.as_deref() == selected)
    }

    pub(crate) fn decline(&mut self, selected: Option<PathBuf>) {
        self.declined = Some(selected);
    }

    pub(crate) fn clear_declined(&mut self) {
        self.declined = None;
    }
}
