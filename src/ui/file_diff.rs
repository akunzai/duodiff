//! File Diff's painting: the identical notice, the info bar, the pane titles,
//! and each pane's lines — gutter, markers, intraline highlights, and the
//! hunk and cursor backgrounds. Shared by full-screen File Diff and the
//! Inline panel (ADR-0008); geometry comes from `layout`, content from the
//! borrowed `DiffView` (ADR-0001).

use super::*;
use crate::diff_view::gutter::{diff_gutter, DiffGutter};
use crate::diff_view::{DiffLine, DiffRow};
use crate::side::Pair;
use similar::{ChangeTag, TextDiff};

/// Format a `SystemTime` as a relative time string (e.g. "3d ago", "1y ago").
fn format_relative_time(t: &SystemTime) -> String {
    let now = SystemTime::now();
    match now.duration_since(*t) {
        Ok(dur) => {
            let secs = dur.as_secs();
            if secs < 60 {
                "just now".to_string()
            } else if secs < 3600 {
                format!("{}m ago", secs / 60)
            } else if secs < 86400 {
                format!("{}h ago", secs / 3600)
            } else if secs < 2_592_000 {
                format!("{}d ago", secs / 86400)
            } else if secs < 31_536_000 {
                format!("{}mo ago", secs / 2_592_000)
            } else {
                format!("{}y ago", secs / 31_536_000)
            }
        }
        Err(_) => format_system_time(t),
    }
}

/// Extract the visible portion of `text` starting at `h_scroll` display columns.
fn scrolled_text(text: &str, h_scroll: usize, width: usize) -> String {
    scrolled_text_with_mask(text, &[], h_scroll, width).0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffLineHighlight {
    None,
    /// Any row that belongs to a differing (mergeable) hunk.
    ChangeHunk,
    /// The hunk under the current scroll position (target for `[` / `]`).
    ActiveHunk,
    /// The physical row at `diff_scroll`.
    Cursor,
}

fn diff_line_highlight(
    in_change_hunk: bool,
    in_active_hunk: bool,
    is_cursor: bool,
) -> DiffLineHighlight {
    if is_cursor {
        DiffLineHighlight::Cursor
    } else if in_active_hunk {
        DiffLineHighlight::ActiveHunk
    } else if in_change_hunk {
        DiffLineHighlight::ChangeHunk
    } else {
        DiffLineHighlight::None
    }
}

fn apply_diff_line_highlight(style: Style, highlight: DiffLineHighlight, theme: Theme) -> Style {
    match highlight {
        DiffLineHighlight::None => style,
        DiffLineHighlight::ChangeHunk => style.bg(theme.hunk_bg),
        DiffLineHighlight::ActiveHunk => style.bg(theme.active_hunk_bg),
        DiffLineHighlight::Cursor => style.bg(theme.cursor_bg).bold(),
    }
}

#[derive(Clone)]
struct DiffDisplayCell {
    gutter: String,
    text: String,
    tag: Option<similar::ChangeTag>,
    intraline_mask: Option<Vec<bool>>,
    highlight: DiffLineHighlight,
}

fn diff_tag_base_style(tag: Option<similar::ChangeTag>, theme: Theme) -> Style {
    match tag {
        Some(similar::ChangeTag::Delete) => Style::default().fg(theme.error),
        Some(similar::ChangeTag::Insert) => Style::default().fg(theme.success),
        Some(similar::ChangeTag::Equal) => Style::default().fg(theme.muted),
        None => Style::default(),
    }
}

fn line_from_diff_cell(cell: &DiffDisplayCell, theme: Theme) -> Line<'static> {
    let base =
        apply_diff_line_highlight(diff_tag_base_style(cell.tag, theme), cell.highlight, theme);
    let mut spans = Vec::new();
    if !cell.gutter.is_empty() {
        spans.push(Span::styled(cell.gutter.clone(), base));
    }
    let Some(mask) = &cell.intraline_mask else {
        if cell.text.is_empty()
            && cell.highlight != DiffLineHighlight::None
            && cell.gutter.is_empty()
        {
            spans.push(Span::styled(" ", base));
            return Line::from(spans);
        }
        if !cell.text.is_empty() {
            spans.push(Span::styled(cell.text.clone(), base));
        } else if spans.is_empty() {
            return Line::from(Span::raw(""));
        }
        return Line::from(spans);
    };

    let chars: Vec<char> = cell.text.chars().collect();
    if chars.is_empty() {
        if cell.highlight != DiffLineHighlight::None && cell.gutter.is_empty() {
            spans.push(Span::styled(" ", base));
        }
        return Line::from(spans);
    }

    let mut aligned_mask = mask.clone();
    aligned_mask.truncate(chars.len());
    aligned_mask.resize(chars.len(), false);

    let mut run_start = 0usize;
    let mut run_highlight = aligned_mask[0];

    for i in 1..=chars.len() {
        if i == chars.len() || aligned_mask[i] != run_highlight {
            let run: String = chars[run_start..i].iter().collect();
            let style = if run_highlight {
                base.bold().underlined()
            } else {
                base
            };
            spans.push(Span::styled(run, style));
            if i < chars.len() {
                run_start = i;
                run_highlight = aligned_mask[i];
            }
        }
    }

    Line::from(spans)
}

fn scrolled_text_with_mask(
    text: &str,
    mask: &[bool],
    h_scroll: usize,
    width: usize,
) -> (String, Vec<bool>) {
    if width == 0 {
        return (String::new(), Vec::new());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut aligned_mask = mask.to_vec();
    aligned_mask.truncate(chars.len());
    aligned_mask.resize(chars.len(), false);

    let mut skipped = 0usize;
    let mut out = String::new();
    let mut out_mask = Vec::new();
    let mut out_width = 0usize;
    for (ch, highlighted) in chars.into_iter().zip(aligned_mask) {
        let ch_width = crate::wrap::char_display_width(ch);
        if skipped < h_scroll {
            skipped += ch_width;
            continue;
        }
        if out_width + ch_width > width {
            break;
        }
        out.push(ch);
        out_mask.push(highlighted);
        out_width += ch_width;
    }
    (out, out_mask)
}

fn push_diff_display_cells(
    cells: &mut Vec<DiffDisplayCell>,
    text: Option<&str>,
    tag: Option<similar::ChangeTag>,
    intraline_mask: Option<Vec<bool>>,
    wrap: bool,
    content_width: usize,
    h_scroll: usize,
) {
    let Some(text) = text else {
        cells.push(DiffDisplayCell {
            gutter: String::new(),
            text: String::new(),
            tag: None,
            intraline_mask: None,
            highlight: DiffLineHighlight::None,
        });
        return;
    };

    if wrap {
        if let Some(mask) = intraline_mask.as_deref() {
            for (chunk, chunk_mask) in crate::wrap::lines_masked(text, mask, content_width) {
                cells.push(DiffDisplayCell {
                    gutter: String::new(),
                    text: chunk,
                    tag,
                    intraline_mask: Some(chunk_mask),
                    highlight: DiffLineHighlight::None,
                });
            }
        } else {
            for chunk in crate::wrap::lines(text, content_width) {
                cells.push(DiffDisplayCell {
                    gutter: String::new(),
                    text: chunk,
                    tag,
                    intraline_mask: None,
                    highlight: DiffLineHighlight::None,
                });
            }
        }
    } else {
        let (visible, visible_mask) = if let Some(mask) = intraline_mask.as_ref() {
            scrolled_text_with_mask(text, mask, h_scroll, content_width)
        } else {
            (scrolled_text(text, h_scroll, content_width), Vec::new())
        };
        cells.push(DiffDisplayCell {
            gutter: String::new(),
            text: visible,
            tag,
            intraline_mask: if intraline_mask.is_some() {
                Some(visible_mask)
            } else {
                None
            },
            highlight: DiffLineHighlight::None,
        });
    }
}

/// Each pane's lines as File Diff paints them, inside a pane `pane_inner`
/// columns wide: the rows `view` lends, wrapped or scrolled, with gutters,
/// markers, intraline highlights, and the hunk and cursor backgrounds,
/// windowed to `view.visible_height` from `view.skip`.
pub(crate) fn pane_lines(view: &DiffView<'_>, pane_inner: usize) -> Pair<Vec<Line<'static>>> {
    let theme = view.theme;
    let max_visible = view.visible_height;
    let left_gutter = diff_gutter(view.left_line_count, pane_inner);
    let right_gutter = diff_gutter(view.right_line_count, pane_inner);
    // The width `FileDiffState` took from `view::prepare_frame` — wrap and
    // h-scroll must not recompute a second one from `layout` (ADR-0002). The
    // active hunk arrives resolved at that same width.
    let content_width = view.content_width;

    let mut left_physical: Vec<DiffDisplayCell> = Vec::new();
    let mut right_physical: Vec<DiffDisplayCell> = Vec::new();

    let active_hunk_rows = view.active_hunk.clone();

    // Counted from the first row lent, whose first `view.skip` wrapped rows
    // are scrolled off; the cursor sits on the first one painted.
    let mut physical_row = 0usize;
    for (offset, diff_row) in view.rows.iter().enumerate() {
        let logical_row = view.first_row + offset;
        let left_line = &diff_row.left;
        let right_line = &diff_row.right;
        let next_hunk = view.hunks.partition_point(|range| range.end <= logical_row);
        let in_change_hunk = view
            .hunks
            .get(next_hunk)
            .is_some_and(|range| range.contains(&logical_row));
        let in_active_hunk = active_hunk_rows
            .as_ref()
            .is_some_and(|range| range.contains(&logical_row));
        let left_text = left_line.as_ref().map(|l| l.text.trim_end());
        let right_text = right_line.as_ref().map(|r| r.text.trim_end());
        let left_tag = left_line.as_ref().map(|l| l.tag);
        let right_tag = right_line.as_ref().map(|r| r.tag);
        let left_marker = diff_marker_for_side(diff_row, Side::Left);
        let right_marker = diff_marker_for_side(diff_row, Side::Right);

        let replacement = is_replacement_pair(left_line, right_line);
        let left_mask = replacement
            .then(|| {
                left_text
                    .zip(right_text)
                    .map(|(left, right)| intraline_change_mask(left, right, Side::Left))
            })
            .flatten();
        let right_mask = replacement
            .then(|| {
                left_text
                    .zip(right_text)
                    .map(|(left, right)| intraline_change_mask(right, left, Side::Right))
            })
            .flatten();

        let mut left_chunk = Vec::new();
        let mut right_chunk = Vec::new();
        push_diff_display_cells(
            &mut left_chunk,
            left_text,
            left_tag,
            left_mask,
            view.wrap,
            content_width,
            view.h_scroll,
        );
        push_diff_display_cells(
            &mut right_chunk,
            right_text,
            right_tag,
            right_mask,
            view.wrap,
            content_width,
            view.h_scroll,
        );

        let max_lines = std::cmp::max(left_chunk.len(), right_chunk.len());
        for i in 0..max_lines {
            let highlight = diff_line_highlight(
                in_change_hunk,
                in_active_hunk,
                physical_row + i == view.skip,
            );
            let continuation = i > 0;
            let mut left_cell = left_chunk.get(i).cloned().unwrap_or(DiffDisplayCell {
                gutter: String::new(),
                text: String::new(),
                tag: left_tag,
                intraline_mask: None,
                highlight,
            });
            left_cell.gutter =
                format_diff_gutter(left_gutter, diff_row.left_source, left_marker, continuation);
            left_cell.highlight = highlight;
            left_physical.push(left_cell);

            let mut right_cell = right_chunk.get(i).cloned().unwrap_or(DiffDisplayCell {
                gutter: String::new(),
                text: String::new(),
                tag: right_tag,
                intraline_mask: None,
                highlight,
            });
            right_cell.gutter = format_diff_gutter(
                right_gutter,
                diff_row.right_source,
                right_marker,
                continuation,
            );
            right_cell.highlight = highlight;
            right_physical.push(right_cell);
        }
        physical_row += max_lines;
    }

    let left = left_physical
        .into_iter()
        .skip(view.skip)
        .take(max_visible)
        .map(|cell| line_from_diff_cell(&cell, theme))
        .collect();

    let right = right_physical
        .into_iter()
        .skip(view.skip)
        .take(max_visible)
        .map(|cell| line_from_diff_cell(&cell, theme))
        .collect();
    Pair::new(left, right)
}

/// Paint the file-diff content region (identical notice, info bar, dual panes).
///
/// Does not touch top bar or footer — those stay on the [`draw`] shell.
/// Geometry comes from `layout` (shell/`diff_layout`); line data from `view`.
pub fn draw_diff_content(f: &mut Frame, view: &DiffView<'_>, layout: &DiffLayout) {
    let theme = view.theme;
    let show_identical = layout.show_identical;

    if show_identical && !view.loading {
        let msg = Paragraph::new(Line::from(Span::styled(
            " ✓ Both files are identical — no differences found.",
            Style::default().fg(theme.success).bold(),
        )));
        f.render_widget(msg, layout.notice);
    }

    // Info bar: size + SHA-256 hash for each side, above the pane borders
    let left_info = build_diff_info_spans(
        view.info,
        Side::Left,
        view.left_hash,
        view.left_line_ending,
        theme,
    );
    let right_info = build_diff_info_spans(
        view.info,
        Side::Right,
        view.right_hash,
        view.right_line_ending,
        theme,
    );
    f.render_widget(Paragraph::new(left_info), layout.info_left);
    f.render_widget(Paragraph::new(right_info), layout.info_right);

    let Some(info) = view.info else {
        return;
    };
    let (_, pane_inner) = layout.pane_text_size();
    let Pair {
        left: left_lines,
        right: right_lines,
    } = pane_lines(view, pane_inner);

    // Build pane titles: " [1] /truncated/path/file.txt (3d ago) "
    let left_title = build_diff_pane_title(
        "[1] ",
        &view.left_file,
        info.left.as_ref().map(|f| &f.modified),
        PaneMarks {
            dirty: view.left_dirty,
            read_only: view.left_read_only,
        },
        false,
        layout.left.width as usize,
        theme,
    );
    let right_title = build_diff_pane_title(
        "[2] ",
        &view.right_file,
        info.right.as_ref().map(|f| &f.modified),
        PaneMarks {
            dirty: view.right_dirty,
            read_only: view.right_read_only,
        },
        true,
        layout.right.width as usize,
        theme,
    );

    let left_p =
        Paragraph::new(left_lines).block(Block::default().title(left_title).borders(Borders::ALL));
    let right_p = Paragraph::new(right_lines)
        .block(Block::default().title(right_title).borders(Borders::ALL));

    f.render_widget(left_p, layout.left);
    f.render_widget(right_p, layout.right);
}

/// Build info spans (size + line ending style + SHA-256 hash) for the diff view info bar.
fn build_diff_info_spans<'a>(
    info: Option<crate::view::FilePairInfoView>,
    side: Side,
    hash: Option<&'a str>,
    line_ending: Option<&'a str>,
    theme: Theme,
) -> Line<'a> {
    let info = info.and_then(|r| match side {
        Side::Left => r.left,
        Side::Right => r.right,
    });

    let mut spans = vec![Span::raw(" ")];

    if let Some(fi) = info {
        if !fi.is_dir {
            spans.push(Span::styled(
                format_size(fi.size),
                Style::default().fg(theme.dim),
            ));
            spans.push(Span::raw("  "));
        }
    }

    if let Some(le) = line_ending {
        spans.push(Span::styled(
            format!("[{}]", le),
            Style::default().fg(theme.dim),
        ));
        spans.push(Span::raw("  "));
    }

    if let Some(h) = hash {
        spans.push(Span::styled(
            format!("SHA256: {h}"),
            Style::default().fg(theme.dim),
        ));
    } else {
        spans.push(Span::styled("SHA256: —", Style::default().fg(theme.dim)));
    }

    Line::from(spans)
}

/// What a diff pane title marks about its side besides the path.
#[derive(Clone, Copy)]
struct PaneMarks {
    /// Staged changes not saved yet.
    dirty: bool,
    /// Staging, saving, and copying cannot write this side.
    read_only: bool,
}

const READ_ONLY_LABEL: &str = " read-only";

fn build_diff_pane_title<'a>(
    marker: &'static str,
    full_path: &std::path::Path,
    modified: Option<&SystemTime>,
    marks: PaneMarks,
    has_close_button: bool,
    pane_width: usize,
    theme: Theme,
) -> Line<'a> {
    let is_dirty = marks.dirty;
    let rel_time = modified.map(format_relative_time).unwrap_or_default();
    let read_only_len = if marks.read_only {
        READ_ONLY_LABEL.len()
    } else {
        0
    };
    let suffix_len = read_only_len
        + if rel_time.is_empty() {
            1
        } else {
            rel_time.len() + 4 // " (rel_time) "
        };
    let prefix_len = 5; // " [1] " or "*[1] "
    let right_margin = if has_close_button && pane_width >= 6 {
        6 // reserve 5 columns for [x] (area.width - 5..area.width - 2) + 1 column margin
    } else {
        2 // borders
    };
    let fixed_len = prefix_len + suffix_len;
    let max_path = pane_width.saturating_sub(fixed_len + right_margin).max(5);
    let display_path = crate::fit::truncate_path_left(full_path, max_path);

    let prefix_spans = if is_dirty {
        vec![
            Span::styled("*", Style::default().bold().fg(theme.warn)),
            Span::styled(marker, Style::default().bold().fg(theme.warn)),
        ]
    } else {
        vec![
            Span::raw(" "),
            Span::styled(marker, Style::default().bold().fg(theme.accent)),
        ]
    };

    let text_style = if is_dirty {
        Style::default().bold().fg(theme.warn)
    } else {
        Style::default().bold().fg(theme.fg)
    };

    let mut spans = prefix_spans;
    spans.push(Span::styled(display_path, text_style));
    if marks.read_only {
        spans.push(Span::styled(
            READ_ONLY_LABEL,
            Style::default().fg(theme.muted),
        ));
    }
    if !rel_time.is_empty() {
        spans.push(Span::styled(format!(" ({}) ", rel_time), text_style));
    } else {
        spans.push(Span::raw(" "));
    }

    Line::from(spans)
}

/// Change marker drawn in the gutter. Independent of colour (Issue #241).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiffMarker {
    Blank,
    Delete,
    Insert,
    Gap,
}

impl DiffMarker {
    fn as_char(self) -> char {
        match self {
            Self::Blank => ' ',
            Self::Delete => '-',
            Self::Insert => '+',
            Self::Gap => '…',
        }
    }
}

fn diff_marker_for_side(row: &DiffRow, side: Side) -> DiffMarker {
    if row.omitted {
        return DiffMarker::Gap;
    }
    let line = match side {
        Side::Left => &row.left,
        Side::Right => &row.right,
    };
    match line.as_ref().map(|l| l.tag) {
        Some(ChangeTag::Delete) => DiffMarker::Delete,
        Some(ChangeTag::Insert) => DiffMarker::Insert,
        _ => DiffMarker::Blank,
    }
}

/// Render the gutter prefix for one physical row. `source_line` is 0-based.
fn format_diff_gutter(
    gutter: DiffGutter,
    source_line: Option<usize>,
    marker: DiffMarker,
    continuation: bool,
) -> String {
    if !gutter.show_numbers {
        if continuation {
            return "  ".to_string();
        }
        return format!("{} ", marker.as_char());
    }
    let number = match (continuation, source_line) {
        (true, _) | (_, None) => " ".repeat(gutter.number_width),
        (_, Some(idx)) => format!("{:>width$}", idx + 1, width = gutter.number_width),
    };
    let mark = if continuation { ' ' } else { marker.as_char() };
    format!("{number} {mark} │ ")
}

/// True when a row is a side-by-side replacement (delete on left, insert on right).
fn is_replacement_pair(left_line: &Option<DiffLine>, right_line: &Option<DiffLine>) -> bool {
    matches!(
        (
            left_line.as_ref().map(|l| l.tag),
            right_line.as_ref().map(|r| r.tag)
        ),
        (Some(ChangeTag::Delete), Some(ChangeTag::Insert))
    )
}

/// Per-character mask for intraline highlighting on a replacement line.
/// `true` marks characters that differ from the paired side.
fn intraline_change_mask(text: &str, other: &str, side: Side) -> Vec<bool> {
    let diff = TextDiff::from_chars(text, other);
    let mut mask = Vec::new();
    for change in diff.iter_all_changes() {
        match (side, change.tag()) {
            (Side::Left, ChangeTag::Insert) | (Side::Right, ChangeTag::Delete) => continue,
            (Side::Left, ChangeTag::Delete) | (Side::Right, ChangeTag::Insert) => {
                mask.extend(std::iter::repeat_n(true, change.value().chars().count()));
            }
            (_, ChangeTag::Equal) => {
                mask.extend(std::iter::repeat_n(false, change.value().chars().count()));
            }
        }
    }

    let char_count = text.chars().count();
    mask.truncate(char_count);
    mask.resize(char_count, false);
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::FlatRow;
    use crate::diff_view::tests::{line, pair};
    use crate::ui::tests::{buffer_row_string, find_cell_sequence, find_row_containing};
    use ratatui::backend::TestBackend;
    use std::path::PathBuf;

    /// `(visible_height, content_width)` for a [`DiffLayout`]'s left pane, the same way
    /// `view::prepare_frame` derives it — used by diff-content tests that build their own
    /// `DiffView`/`DiffLayout` via [`diff_layout`] instead of a full `App`.
    fn diff_content_geometry(
        layout: &DiffLayout,
        rows: &[crate::diff_view::DiffRow],
    ) -> (usize, usize) {
        let (height, pane_inner) = layout.pane_text_size();
        (
            height,
            crate::diff_view::diff_text_width(
                pane_inner,
                crate::diff_view::diff_side_line_count(rows, Side::Left),
                crate::diff_view::diff_side_line_count(rows, Side::Right),
            ),
        )
    }

    /// Owned data backing a hand-built [`DiffView`] for content-only diff tests, so each
    /// test only spells out what it actually varies (rows, theme, hashes, ...) instead of
    /// repeating the same defaulted fields (`left_root`/`right_root`/etc.).
    struct DiffViewFixture {
        rows: Vec<crate::diff_view::DiffRow>,
        hunks: Vec<std::ops::Range<usize>>,
        flat: FlatRow,
        left_root: PathBuf,
        right_root: PathBuf,
        theme: Theme,
        left_hash: Option<String>,
        right_hash: Option<String>,
    }

    impl DiffViewFixture {
        fn new(rows: Vec<crate::diff_view::DiffRow>, flat: FlatRow) -> Self {
            Self {
                hunks: crate::diff_view::diff_hunk_row_ranges(&rows),
                rows,
                flat,
                left_root: PathBuf::from("/left"),
                right_root: PathBuf::from("/right"),
                theme: Theme::DARK,
                left_hash: None,
                right_hash: None,
            }
        }

        /// Same rule `FileDiffState::has_changes` uses: at least one added/removed line.
        fn has_changes(&self) -> bool {
            self.rows.iter().any(crate::diff_view::diff_row_is_change)
        }

        fn view(
            &self,
            wrap: bool,
            scroll: usize,
            h_scroll: usize,
            visible_height: usize,
            content_width: usize,
        ) -> DiffView<'_> {
            // Lend the rows `scroll` shows, as `view::diff` does.
            let index = crate::diff_view::RowIndex::new(&self.rows, content_width, wrap);
            let (window, skip) = index.window(scroll, visible_height);
            DiffView {
                loading: false,
                rows: &self.rows[window.clone()],
                first_row: window.start,
                skip,
                hunks: &self.hunks,
                wrap,
                active_hunk: index.hunk_rows_at(scroll),
                h_scroll,
                visible_height,
                content_width,
                left_line_count: crate::diff_view::diff_side_line_count(&self.rows, Side::Left),
                right_line_count: crate::diff_view::diff_side_line_count(&self.rows, Side::Right),
                left_file: self.left_root.join(&self.flat.relative_path),
                right_file: self.right_root.join(&self.flat.relative_path),
                info: Some((&self.flat).into()),
                left_hash: self.left_hash.as_deref(),
                right_hash: self.right_hash.as_deref(),
                left_line_ending: None,
                right_line_ending: None,
                theme: self.theme,
                left_dirty: false,
                right_dirty: false,
                left_read_only: false,
                right_read_only: false,
            }
        }
    }

    /// Content seam: paint info bar + panes from a hand-built [`DiffView`] only
    /// (no `App`, no top bar / footer). Guards the #128 fixture-cost goal.
    #[test]
    fn test_draw_diff_content_without_full_app() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 28);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "hello".to_string(),
            }),
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "hello".to_string(),
            }),
        ))];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("same.txt"),
            name: "same.txt".to_string(),
            state: DiffState::Identical,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let hunks = crate::diff_view::diff_hunk_row_ranges(&rows);
        let view = DiffView {
            loading: false,
            rows: &rows,
            first_row: 0,
            skip: 0,
            hunks: &hunks,
            wrap: false,
            active_hunk: crate::diff_view::RowIndex::new(&rows, 50, false).hunk_rows_at(0),
            h_scroll: 0,
            visible_height: 20,
            content_width: 50,
            left_line_count: 1,
            right_line_count: 1,
            left_file: left_root.join(&flat.relative_path),
            right_file: right_root.join(&flat.relative_path),
            info: Some((&flat).into()),
            left_hash: Some("aabbccdd11223344"),
            right_hash: Some("aabbccdd11223344"),
            left_line_ending: Some("LF"),
            right_line_ending: Some("LF"),
            theme: Theme::DARK,
            left_dirty: false,
            right_dirty: false,
            left_read_only: false,
            right_read_only: false,
        };
        // Fixed geometry for a 120×28 content shell (notice + info + panes).
        let layout = DiffLayout {
            top_bar: Rect::new(0, 0, 120, 1),
            notice: Rect::new(0, 1, 120, 1),
            info_left: Rect::new(0, 2, 60, 1),
            info_right: Rect::new(60, 2, 60, 1),
            left: Rect::new(0, 3, 60, 22),
            right: Rect::new(60, 3, 60, 22),
            footer: Rect::new(0, 25, 120, 3),
            show_identical: true,
        };

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("identical"),
            "content-only draw should show identical notice: {buffer_string}"
        );
        assert!(
            buffer_string.contains("same.txt") || buffer_string.contains("/left"),
            "content-only draw should show pane path titles: {buffer_string}"
        );
        assert!(
            buffer_string.contains("aabbccdd11223344"),
            "content-only draw should show SHA256 on the info bar: {buffer_string}"
        );
    }

    #[test]
    fn test_diff_view_intraline_highlight_splits_replacement_line() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Delete,
                text: "let foo = 1;".to_string(),
            }),
            Some(DiffLine {
                tag: ChangeTag::Insert,
                text: "let bar = 1;".to_string(),
            }),
        ))];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("file.rs"),
            name: "file.rs".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let fixture = DiffViewFixture::new(rows, flat);

        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 120, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        let view = fixture.view(false, 0, 0, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("foo") && buffer_string.contains("bar"),
            "Replacement line content should render: {buffer_string}"
        );
        assert!(
            buffer_string.contains("underline")
                || buffer_string.contains("Underlined")
                || buffer_string.contains("UNDERLINED"),
            "Changed spans should use underline styling: {buffer_string}"
        );
    }

    /// Changed lines must read as more prominent than context: never `DIM`.
    /// Unchanged runs on a replacement line keep the delete/insert colour at
    /// full intensity; only the actually-changed characters add bold+underline
    /// (Issue #240).
    #[test]
    fn test_diff_view_changed_lines_are_not_dimmed() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "context".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "context".to_string(),
                }),
            )),
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Delete,
                    text: "let foo = 1;".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Insert,
                    text: "let bar = 1;".to_string(),
                }),
            )),
        ];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("file.rs"),
            name: "file.rs".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let fixture = DiffViewFixture::new(rows, flat);

        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 120, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        let view = fixture.view(false, 0, 0, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();

        let y = find_row_containing(buffer, "foo");
        let x = find_cell_sequence(buffer, y, &["l", "e", "t", " ", "f", "o", "o"]);
        let prefix = &buffer[(x, y)];
        let changed = &buffer[(x + 4, y)];
        assert_eq!(prefix.symbol(), "l");
        assert_eq!(changed.symbol(), "f");
        assert_eq!(prefix.fg, Theme::DARK.error);
        assert_eq!(changed.fg, Theme::DARK.error);
        assert!(
            !prefix.modifier.contains(Modifier::DIM),
            "unchanged runs on a changed line must not be dimmed: {prefix:?}"
        );
        assert!(
            !changed.modifier.contains(Modifier::DIM),
            "changed characters must not be dimmed: {changed:?}"
        );
        assert!(
            changed.modifier.contains(Modifier::BOLD)
                && changed.modifier.contains(Modifier::UNDERLINED),
            "changed characters keep bold+underline: {changed:?}"
        );

        let context_y = find_row_containing(buffer, "context");
        let context_x = find_cell_sequence(buffer, context_y, &["c", "o", "n", "t", "e", "x", "t"]);
        let context = &buffer[(context_x, context_y)];
        assert_eq!(context.fg, Theme::DARK.muted);
        assert!(
            !context.modifier.contains(Modifier::DIM),
            "context lines must not be dimmed: {context:?}"
        );
    }

    #[test]
    fn test_diff_view_no_identical_notice_when_files_differ() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        // diff rows with a Delete tag → files differ
        let rows = vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Delete,
                text: "old line".to_string(),
            }),
            None,
        ))];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("diff.txt"),
            name: "diff.txt".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let fixture = DiffViewFixture::new(rows, flat);

        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 120, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        let view = fixture.view(false, 0, 0, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            !buffer_string.contains("identical"),
            "Diff view should NOT show identical notice when files differ: {}",
            buffer_string
        );
    }

    #[test]
    fn test_diff_view_shows_size_and_sha256_above_border() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Delete,
                text: "old".to_string(),
            }),
            None,
        ))];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("file.txt"),
            name: "file.txt".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 2048,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let mut fixture = DiffViewFixture::new(rows, flat);
        fixture.left_hash = Some("aabbccdd11223344".to_string());
        fixture.right_hash = Some("eeff001122334455".to_string());

        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 120, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        let view = fixture.view(false, 0, 0, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        // Size info should appear above the pane borders in the info bar
        assert!(
            buffer_string.contains("2.0 KB"),
            "Diff view should show left size in info bar: {}",
            buffer_string
        );
        assert!(
            buffer_string.contains("1.0 KB"),
            "Diff view should show right size in info bar: {}",
            buffer_string
        );
        // SHA-256 hashes should be displayed
        assert!(
            buffer_string.contains("SHA256: aabbccdd11223344"),
            "Diff view should show left SHA-256 hash: {}",
            buffer_string
        );
        assert!(
            buffer_string.contains("SHA256: eeff001122334455"),
            "Diff view should show right SHA-256 hash: {}",
            buffer_string
        );
    }

    #[test]
    fn test_format_relative_time() {
        use std::time::{Duration, SystemTime};

        let now = SystemTime::now();
        assert_eq!(
            format_relative_time(&(now - Duration::from_secs(30))),
            "just now"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::from_secs(300))),
            "5m ago"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::from_secs(7200))),
            "2h ago"
        );
        assert_eq!(
            format_relative_time(&(now - Duration::from_secs(259_200))),
            "3d ago"
        );
    }

    #[test]
    fn test_build_diff_pane_title_truncates_long_path() {
        use std::time::SystemTime;
        let long_path =
            std::path::PathBuf::from("/very/long/path/that/exceeds/the/pane/width/file.txt");
        let line = build_diff_pane_title(
            "[1] ",
            &long_path,
            Some(&SystemTime::UNIX_EPOCH),
            PaneMarks {
                dirty: false,
                read_only: false,
            },
            false,
            40,
            Theme::DARK,
        );
        let title = line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(
            title.contains("[1]"),
            "Title should contain [1] prefix: {}",
            title
        );
        assert!(
            !title.contains("Left:") && !title.contains("Right:"),
            "Title should not contain a Left:/Right: prefix: {}",
            title
        );
        assert!(title.contains("ago"), "Title should contain relative time");
        // Long path should be truncated with "…"
        assert!(
            title.contains('…'),
            "Long path should be truncated: {}",
            title
        );
    }

    #[test]
    fn test_build_diff_pane_title_short_path() {
        use std::time::SystemTime;
        let short_path = std::path::PathBuf::from("/left/file.txt");
        let line = build_diff_pane_title(
            "[1] ",
            &short_path,
            Some(&SystemTime::UNIX_EPOCH),
            PaneMarks {
                dirty: false,
                read_only: false,
            },
            false,
            80,
            Theme::DARK,
        );
        let title = line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(
            title.contains("/left/file.txt"),
            "Short path should not be truncated: {}",
            title
        );
        assert!(
            title.contains("[1]"),
            "Title should contain [1] prefix: {}",
            title
        );
        assert!(
            !title.contains("Left:") && !title.contains("Right:"),
            "Title should not contain a Left:/Right: prefix: {}",
            title
        );
        assert!(
            title.contains("ago"),
            "Title should contain relative time: {}",
            title
        );
    }

    #[test]
    fn test_build_diff_pane_title_right_pane_reserves_space_for_close_button() {
        use std::time::SystemTime;
        let long_path = std::path::PathBuf::from(
            "/very/long/path/that/exceeds/the/pane/width/markdownlint-cli2.jsonc",
        );
        let pane_width = 40;
        let line = build_diff_pane_title(
            "[2] ",
            &long_path,
            Some(&SystemTime::UNIX_EPOCH),
            PaneMarks {
                dirty: false,
                read_only: false,
            },
            true, // right pane with close button
            pane_width,
            Theme::DARK,
        );
        let title = line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(
            title.contains("[2]"),
            "Right title should contain [2] prefix: {}",
            title
        );
        // Total title width starting at col 1 must not reach the close button at col width - 5 (35)
        let title_width = crate::wrap::display_width(&title);
        assert!(
            title_width <= pane_width - 6,
            "Right pane title width ({}) should not collide with [x] button (max allowed: {}): {}",
            title_width,
            pane_width - 6,
            title
        );
    }

    #[test]
    fn test_build_diff_pane_title_dirty_pane_marks_with_asterisk() {
        use std::time::SystemTime;
        let path = std::path::PathBuf::from("/path/file.txt");
        let line = build_diff_pane_title(
            "[1] ",
            &path,
            Some(&SystemTime::UNIX_EPOCH),
            PaneMarks {
                dirty: true,
                read_only: false,
            },
            false,
            80,
            Theme::DARK,
        );
        let title = line
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect::<String>();
        assert!(
            title.starts_with("*[1] "),
            "Dirty pane title should start with '*[1] ': {}",
            title
        );
        assert!(
            line.spans
                .iter()
                .all(|s| s.style.fg == Some(Theme::DARK.warn)),
            "Dirty pane title spans should use warn colour"
        );
    }

    #[test]
    fn test_diff_view_right_pane_title_not_clipped_by_close_button() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(80, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "line".to_string(),
            }),
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "line".to_string(),
            }),
        ))];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("Notes/.markdownlint-cli2.jsonc"),
            name: ".markdownlint-cli2.jsonc".to_string(),
            state: DiffState::Identical,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let left_root = PathBuf::from("/Users/user/KeepSync");
        let right_root = PathBuf::from("/Users/user/code");
        let hunks = crate::diff_view::diff_hunk_row_ranges(&rows);
        let view = DiffView {
            loading: false,
            rows: &rows,
            first_row: 0,
            skip: 0,
            hunks: &hunks,
            wrap: false,
            active_hunk: crate::diff_view::RowIndex::new(&rows, 35, false).hunk_rows_at(0),
            h_scroll: 0,
            visible_height: 15,
            content_width: 35,
            left_line_count: 1,
            right_line_count: 1,
            left_file: left_root.join(&flat.relative_path),
            right_file: right_root.join(&flat.relative_path),
            info: Some((&flat).into()),
            left_hash: None,
            right_hash: None,
            left_line_ending: None,
            right_line_ending: None,
            theme: Theme::DARK,
            left_dirty: false,
            right_dirty: false,
            left_read_only: false,
            right_read_only: false,
        };
        let layout = DiffLayout {
            top_bar: Rect::new(0, 0, 80, 1),
            notice: Rect::new(0, 1, 80, 1),
            info_left: Rect::new(0, 2, 40, 1),
            info_right: Rect::new(40, 2, 40, 1),
            left: Rect::new(0, 3, 40, 15),
            right: Rect::new(40, 3, 40, 15),
            footer: Rect::new(0, 18, 80, 2),
            show_identical: false,
        };

        // Full-screen File Diff paints its close button over the right pane.
        terminal
            .draw(|f| {
                draw_diff_content(f, &view, &layout);
                draw_close_button(f, layout.right);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);

        // Right pane should render [2] and [x] intact without collision
        assert!(
            buffer_string.contains("[1]"),
            "Left pane should show [1]: {buffer_string}"
        );
        assert!(
            buffer_string.contains("[2]"),
            "Right pane should show [2]: {buffer_string}"
        );
        assert!(
            buffer_string.contains("[x]"),
            "Close button [x] should render intact: {buffer_string}"
        );
    }

    /// The scroll clamp and the paint path must agree on how many physical rows
    /// a logical row occupies. Both break through `wrap`'s one rule — the
    /// painter with an intraline mask, as it paints a changed pair — and a
    /// second break loop re-appearing on either side fails here (Issue #298).
    #[test]
    fn test_painted_physical_rows_match_the_scroll_clamp() {
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;

        let line = |text: &str| DiffLine {
            tag: ChangeTag::Equal,
            text: text.to_string(),
        };
        let rows: Vec<DiffRow> = vec![
            DiffRow::from((Some(line("short")), Some(line("short")))),
            DiffRow::from((
                Some(line("")),
                Some(line("a much longer line that wraps several times over")),
            )),
            DiffRow::from((Some(line("\tindented by a tab worth four columns")), None)),
            DiffRow::from((None, Some(line("\u{4e2d}\u{4e2d}\u{4e2d}\u{4e2d}\u{4e2d}")))),
            DiffRow::from((Some(line("exact")), Some(line("exact")))),
        ];

        for width in [0usize, 1, 3, 5, 8, 12, 40] {
            let painted: usize = rows
                .iter()
                .map(|row| {
                    let mut left = Vec::new();
                    let mut right = Vec::new();
                    push_diff_display_cells(
                        &mut left,
                        row.left.as_ref().map(|l| l.text.trim_end()),
                        None,
                        row.left
                            .as_ref()
                            .map(|l| vec![true; l.text.chars().count()]),
                        true,
                        width,
                        0,
                    );
                    push_diff_display_cells(
                        &mut right,
                        row.right.as_ref().map(|r| r.text.trim_end()),
                        None,
                        row.right
                            .as_ref()
                            .map(|r| vec![true; r.text.chars().count()]),
                        true,
                        width,
                        0,
                    );
                    left.len().max(right.len())
                })
                .sum();
            assert_eq!(
                crate::diff_view::RowIndex::new(&rows, width, true).physical_rows(),
                painted,
                "scroll clamp and paint path disagree at width {width}"
            );
        }
    }

    #[test]
    fn test_scrolled_text_basic() {
        assert_eq!(scrolled_text("hello world", 0, 5), "hello");
        assert_eq!(scrolled_text("hello world", 6, 5), "world");
        assert_eq!(scrolled_text("hello world", 20, 5), "");
        assert_eq!(
            scrolled_text("中abc", 2, 10),
            "abc",
            "horizontal scroll skips by display width, not graphemes"
        );
    }

    #[test]
    fn test_diff_view_horizontal_scroll_offset() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(80, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        // Longer than the 38-column pane, so an offset of 5 is a legal scroll
        // position rather than one `view::prepare_frame` would clamp away.
        let rows = vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ".to_string(),
            }),
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJ".to_string(),
            }),
        ))];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("wide.txt"),
            name: "wide.txt".to_string(),
            state: DiffState::Identical,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let fixture = DiffViewFixture::new(rows, flat);

        // No changes (all Equal rows) → identical notice shown, same as `App` would compute.
        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        let view = fixture.view(false, 0, 5, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("56789abcdefghijklmno"),
            "Horizontally scrolled content should start after the offset: {}",
            buffer_string
        );
        assert!(
            !buffer_string.contains("01234"),
            "Content before the horizontal scroll offset should not be visible: {}",
            buffer_string
        );
    }

    fn diff_flat_row(name: &str) -> FlatRow {
        use crate::diff::FileInfo;
        use std::time::SystemTime;
        FlatRow {
            depth: 0,
            relative_path: PathBuf::from(name),
            name: name.to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn test_diff_view_gutter_shows_absolute_line_numbers_and_markers() {
        let rows = crate::diff_view::compare_texts("keep\nold\n", "keep\nnew\n", true, 3);
        let fixture = DiffViewFixture::new(rows, diff_flat_row("file.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: true,
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 0, 0, visible_height, content_width);
        let (_, pane_inner) = layout.pane_text_size();
        let lines = pane_lines(&view, pane_inner);
        let text = |line: &Line<'_>| {
            line.spans
                .iter()
                .map(|span| span.content.as_ref())
                .collect::<String>()
                .trim_end()
                .to_string()
        };
        let left: Vec<String> = lines.left.iter().map(text).collect();
        let right: Vec<String> = lines.right.iter().map(text).collect();
        assert_eq!(
            left,
            ["1   │ keep", "2 - │ old"],
            "context, then the delete"
        );
        assert_eq!(
            right,
            ["1   │ keep", "2 + │ new"],
            "context, then the insert"
        );
    }

    #[test]
    fn test_diff_view_insert_delete_empty_side_has_no_line_number() {
        let rows = crate::diff_view::compare_texts("keep\ngone\n", "keep\n", true, 3);
        let fixture = DiffViewFixture::new(rows, diff_flat_row("file.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: true,
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 0, 0, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let y = find_row_containing(buffer, "gone");
        let right_inner = layout.right.x + 1;
        assert_ne!(
            buffer[(layout.left.x + 1, y)].symbol(),
            " ",
            "the deleted side still has a line number"
        );
        assert_eq!(
            buffer[(right_inner, y)].symbol(),
            " ",
            "the empty insert side has no line number"
        );
    }

    #[test]
    fn test_diff_view_collapsed_gap_row_and_absolute_numbers() {
        let mut left = Vec::new();
        let mut right = Vec::new();
        for i in 0..30 {
            if i == 5 {
                left.push("left-a");
                right.push("right-a");
            } else if i == 24 {
                left.push("left-b");
                right.push("right-b");
            } else {
                left.push("same");
                right.push("same");
            }
        }
        let rows = crate::diff_view::compare_texts(
            &(left.join("\n") + "\n"),
            &(right.join("\n") + "\n"),
            false,
            1,
        );
        let fixture = DiffViewFixture::new(rows, diff_flat_row("file.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: true,
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 0, 0, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let y = find_row_containing(buffer, "…");
        let gap = buffer_row_string(buffer, y);
        let mid = buffer.area().width / 2;
        let left_half: String = gap.chars().take(mid as usize).collect();
        let right_half: String = gap.chars().skip(mid as usize).collect();
        assert!(
            left_half.contains('…') && right_half.contains('…'),
            "omitted range shows an ellipsis on both panes: {gap}"
        );
        let second = buffer_row_string(buffer, find_row_containing(buffer, "left-b"));
        assert!(
            second.contains("25"),
            "collapsed view keeps absolute source line 25: {second}"
        );
    }

    #[test]
    fn test_diff_view_wrapped_continuation_blanks_gutter() {
        let long_old = "D".repeat(80);
        let long_new = "I".repeat(80);
        let rows = crate::diff_view::compare_texts(
            &format!("{long_old}\n"),
            &format!("{long_new}\n"),
            true,
            3,
        );
        let fixture = DiffViewFixture::new(rows, diff_flat_row("wide.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(true, 0, 0, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let first_y = find_row_containing(buffer, "DDDD");
        let first = buffer_row_string(buffer, first_y);
        let second = buffer_row_string(buffer, first_y + 1);
        assert!(
            first.contains('-') && first.contains('1'),
            "first wrapped change row shows number and marker: {first}"
        );
        assert!(
            second.contains('│') && !second.contains('1') && !second.contains('-'),
            "continuation blanks the line number and marker: {second}"
        );
    }

    #[test]
    fn test_diff_view_horizontal_scroll_keeps_gutter_fixed() {
        let rows = crate::diff_view::compare_texts(
            "0123456789abcdefghij\n",
            "0123456789abcdefghij\n",
            true,
            3,
        );
        let fixture = DiffViewFixture::new(rows, diff_flat_row("wide.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 0, 5, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let y = find_row_containing(buffer, "56789");
        let row = buffer_row_string(buffer, y);
        assert!(
            row.contains('│'),
            "gutter separator stays while text scrolls: {row}"
        );
        assert!(
            row.contains('1'),
            "line number stays while text scrolls: {row}"
        );
        assert!(
            !row.contains("01234"),
            "scrolled-away text is hidden: {row}"
        );
    }

    #[test]
    fn test_diff_view_narrow_pane_keeps_marker_without_line_numbers() {
        let rows = crate::diff_view::compare_texts("keep\nold\n", "keep\nnew\n", true, 3);
        let fixture = DiffViewFixture::new(rows, diff_flat_row("file.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: true,
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(28, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 28, 20));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 0, 0, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let y = find_row_containing(buffer, "old");
        let inner_x = layout.left.x + 1;
        assert_eq!(
            buffer[(inner_x, y)].symbol(),
            "-",
            "narrow pane still shows the delete marker in the first content column"
        );
        let old_row = buffer_row_string(buffer, y);
        assert!(
            old_row.contains("- old"),
            "narrow pane hides the number/separator and keeps the marker: {old_row}"
        );
    }

    #[test]
    fn test_diff_view_large_line_numbers_use_fixed_width() {
        let mut lines = Vec::new();
        for i in 1..=100 {
            if i == 100 {
                lines.push("changed-left");
            } else {
                lines.push("same");
            }
        }
        let mut right = lines.clone();
        right[99] = "changed-right";
        let rows = crate::diff_view::compare_texts(
            &(lines.join("\n") + "\n"),
            &(right.join("\n") + "\n"),
            true,
            3,
        );
        let fixture = DiffViewFixture::new(rows, diff_flat_row("big.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: true,
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 90, 0, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let row = buffer_row_string(buffer, find_row_containing(buffer, "changed-left"));
        assert!(
            row.contains("100"),
            "three-digit files keep a fixed number column: {row}"
        );
    }

    #[test]
    fn test_diff_view_markers_are_present_without_relying_on_colour() {
        let rows = crate::diff_view::compare_texts("keep\ngone\n", "keep\n", true, 3);
        let fixture = DiffViewFixture::new(rows, diff_flat_row("file.txt"));
        let inputs = DiffLayoutInputs {
            has_changes: true,
            has_pair: true,
            footer_rows: 1,
        };
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let layout = diff_layout(&inputs, Rect::new(0, 0, 80, 24));
        let (visible_height, content_width) =
            diff_content_geometry(&layout, fixture.rows.as_slice());
        let view = fixture.view(false, 0, 0, visible_height, content_width);
        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let gone = buffer_row_string(buffer, find_row_containing(buffer, "gone"));
        assert!(
            gone.contains('-'),
            "delete semantics remain in the text even if colour is ignored: {gone}"
        );
        let y = find_row_containing(buffer, "gone");
        let x = find_cell_sequence(buffer, y, &["-"]);
        // The marker is a distinct cell from the source text.
        assert_eq!(buffer[(x, y)].symbol(), "-");
    }

    #[test]
    fn test_diff_line_highlight_priority() {
        assert_eq!(
            diff_line_highlight(true, true, true),
            DiffLineHighlight::Cursor
        );
        assert_eq!(
            diff_line_highlight(true, true, false),
            DiffLineHighlight::ActiveHunk
        );
        assert_eq!(
            diff_line_highlight(true, false, false),
            DiffLineHighlight::ChangeHunk
        );
        assert_eq!(
            diff_line_highlight(false, false, false),
            DiffLineHighlight::None
        );
    }

    #[test]
    fn test_diff_view_highlights_mergeable_blocks_and_cursor() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "context".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "context".to_string(),
                }),
            )),
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Delete,
                    text: "old-line".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Insert,
                    text: "new-line".to_string(),
                }),
            )),
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "tail".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "tail".to_string(),
                }),
            )),
        ];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("diff.txt"),
            name: "diff.txt".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let fixture = DiffViewFixture::new(rows, flat);

        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 120, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        // Cursor on context line (scroll: 0); the nearest change hunk row should
        // still be emphasized.
        let view = fixture.view(false, 0, 0, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Rgb(48, 48, 88)"),
            "Active mergeable hunk should use emphasized background: {}",
            buffer_string
        );
        assert!(
            buffer_string.contains("Rgb(64, 64, 64)"),
            "Cursor line should use distinct background: {}",
            buffer_string
        );
    }

    #[test]
    fn test_light_theme_changes_diff_hunk_background() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "context".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "context".to_string(),
                }),
            )),
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Delete,
                    text: "old-line".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Insert,
                    text: "new-line".to_string(),
                }),
            )),
            DiffRow::from((
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "tail".to_string(),
                }),
                Some(DiffLine {
                    tag: ChangeTag::Equal,
                    text: "tail".to_string(),
                }),
            )),
        ];
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("diff.txt"),
            name: "diff.txt".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let mut fixture = DiffViewFixture::new(rows, flat);
        fixture.theme = Theme::LIGHT;

        let inputs = DiffLayoutInputs {
            has_changes: fixture.has_changes(),
            has_pair: true,
            footer_rows: 1,
        };
        let layout = diff_layout(&inputs, Rect::new(0, 0, 120, 30));
        let (visible_height, content_width) = diff_content_geometry(&layout, &fixture.rows);
        // Cursor on context line (scroll: 0), same as the dark-theme equivalent test,
        // so the nearest change hunk (not the cursor row) is the one under assertion.
        let view = fixture.view(false, 0, 0, visible_height, content_width);

        terminal
            .draw(|f| draw_diff_content(f, &view, &layout))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Rgb(205, 205, 240)"),
            "Light theme should use its own active-hunk background, not the dark default: {}",
            buffer_string
        );
        assert!(
            !buffer_string.contains("Rgb(48, 48, 88)"),
            "Light theme must not fall back to the dark-theme active-hunk background: {}",
            buffer_string
        );
    }

    #[test]
    fn test_is_replacement_pair() {
        let delete = Some(DiffLine {
            tag: ChangeTag::Delete,
            text: "old".to_string(),
        });
        let insert = Some(DiffLine {
            tag: ChangeTag::Insert,
            text: "new".to_string(),
        });
        let equal = Some(DiffLine {
            tag: ChangeTag::Equal,
            text: "same".to_string(),
        });

        assert!(is_replacement_pair(&delete, &insert));
        assert!(!is_replacement_pair(&delete, &None));
        assert!(!is_replacement_pair(&equal, &insert));
    }

    #[test]
    fn test_intraline_change_mask_highlights_only_changed_chars() {
        let left = "let foo = 1;";
        let right = "let bar = 1;";
        let left_mask = intraline_change_mask(left, right, Side::Left);
        let right_mask = intraline_change_mask(right, left, Side::Right);

        assert_eq!(left_mask.len(), left.chars().count());
        assert_eq!(right_mask.len(), right.chars().count());

        let left_chars: Vec<char> = left.chars().collect();
        let highlighted_left: String = left_chars
            .iter()
            .zip(left_mask.iter())
            .filter_map(|(ch, hi)| if *hi { Some(*ch) } else { None })
            .collect();
        assert_eq!(highlighted_left, "foo");

        let right_chars: Vec<char> = right.chars().collect();
        let highlighted_right: String = right_chars
            .iter()
            .zip(right_mask.iter())
            .filter_map(|(ch, hi)| if *hi { Some(*ch) } else { None })
            .collect();
        assert_eq!(highlighted_right, "bar");
    }

    #[test]
    fn test_format_diff_gutter_markers_and_blank_empty_side() {
        let g = diff_gutter(42, 40);
        assert_eq!(
            format_diff_gutter(g, Some(41), DiffMarker::Delete, false),
            "42 - │ "
        );
        assert_eq!(
            format_diff_gutter(g, Some(42), DiffMarker::Blank, false),
            "43   │ "
        );
        assert_eq!(
            format_diff_gutter(g, None, DiffMarker::Insert, false),
            "   + │ "
        );
    }

    #[test]
    fn test_format_diff_gutter_gap_and_wrapped_continuation() {
        let g = diff_gutter(42, 40);
        assert_eq!(
            format_diff_gutter(g, None, DiffMarker::Gap, false),
            "   … │ "
        );
        assert_eq!(
            format_diff_gutter(g, Some(41), DiffMarker::Delete, true),
            "     │ "
        );
    }

    #[test]
    fn test_format_diff_gutter_narrow_keeps_marker() {
        let g = diff_gutter(1000, 16);
        assert!(!g.show_numbers);
        assert_eq!(
            format_diff_gutter(g, Some(0), DiffMarker::Delete, false),
            "- "
        );
        assert_eq!(
            format_diff_gutter(g, Some(0), DiffMarker::Delete, true),
            "  "
        );
        assert_eq!(format_diff_gutter(g, None, DiffMarker::Gap, false), "… ");
    }

    #[test]
    fn test_diff_marker_for_side_matches_gutter_semantics() {
        let equal = pair(
            Some(line(ChangeTag::Equal, "ctx")),
            Some(line(ChangeTag::Equal, "ctx")),
        );
        assert_eq!(diff_marker_for_side(&equal, Side::Left), DiffMarker::Blank);
        assert_eq!(diff_marker_for_side(&equal, Side::Right), DiffMarker::Blank);

        let replace = pair(
            Some(line(ChangeTag::Delete, "old")),
            Some(line(ChangeTag::Insert, "new")),
        );
        assert_eq!(
            diff_marker_for_side(&replace, Side::Left),
            DiffMarker::Delete
        );
        assert_eq!(
            diff_marker_for_side(&replace, Side::Right),
            DiffMarker::Insert
        );

        let delete = pair(Some(line(ChangeTag::Delete, "gone")), None);
        assert_eq!(
            diff_marker_for_side(&delete, Side::Left),
            DiffMarker::Delete
        );
        assert_eq!(
            diff_marker_for_side(&delete, Side::Right),
            DiffMarker::Blank
        );

        let insert = pair(None, Some(line(ChangeTag::Insert, "added")));
        assert_eq!(diff_marker_for_side(&insert, Side::Left), DiffMarker::Blank);
        assert_eq!(
            diff_marker_for_side(&insert, Side::Right),
            DiffMarker::Insert
        );

        assert_eq!(
            diff_marker_for_side(&DiffRow::omitted_gap(), Side::Left),
            DiffMarker::Gap
        );
        assert_eq!(
            diff_marker_for_side(&DiffRow::omitted_gap(), Side::Right),
            DiffMarker::Gap
        );
    }

    #[test]
    fn test_diff_gutter_width_is_independent_per_side() {
        let left = diff_gutter(9, 40);
        let right = diff_gutter(1000, 40);
        assert_eq!(left.number_width, 1);
        assert_eq!(right.number_width, 4);
        assert_eq!(
            format_diff_gutter(left, Some(8), DiffMarker::Blank, false),
            "9   │ "
        );
        assert_eq!(
            format_diff_gutter(right, Some(999), DiffMarker::Blank, false),
            "1000   │ "
        );
        assert_eq!(crate::diff_view::diff_text_width(40, 9, 1000), 31);
    }
}
