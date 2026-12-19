//! The Directory Tree Screen's painting: both panes with their rows, the
//! Inline panel below them, and what the footer says about the selected row
//! — how its sides differ, the tree's difference summary, and the filter
//! being typed. Geometry comes from `layout`, content from the borrowed
//! `TreeView` (ADR-0001).

use super::*;

/// Return tags marking whichever side is newer, or two empty tags when the
/// timestamps match.
///
/// Derived from the timestamps rather than the `DiffState`, because the `≈`
/// [`DiffState::Unverified`] state deliberately carries no newer-side variant —
/// and `DifferentNewerLeft`/`Right` come from these same two timestamps anyway,
/// so one source of truth serves both.
fn newer_tag(
    left: std::time::SystemTime,
    right: std::time::SystemTime,
) -> (&'static str, &'static str) {
    match left.cmp(&right) {
        std::cmp::Ordering::Greater => (" (newer)", ""),
        std::cmp::Ordering::Less => ("", " (newer)"),
        std::cmp::Ordering::Equal => ("", ""),
    }
}

/// Build the selected row's detail strings after applying its canonical
/// presentation predicate.
fn selected_row_detail(row: Option<TreeRowView<'_>>) -> Option<(String, String)> {
    let row = row?;
    if !row.has_detail() {
        return None;
    }
    if row.is_ambiguous_case_collision {
        let left_str = if let Some(left) = &row.left {
            let left_time = format_system_time(&left.modified);
            let time_tag = format!("  {left_time}");
            if left.is_dir {
                format!("Ambiguous case collision{time_tag}")
            } else {
                format!(
                    "Ambiguous case collision  {}{time_tag}",
                    format_size(left.size)
                )
            }
        } else {
            String::new()
        };
        let right_str = if let Some(right) = &row.right {
            let right_time = format_system_time(&right.modified);
            let time_tag = format!("  {right_time}");
            if right.is_dir {
                format!("Ambiguous case collision{time_tag}")
            } else {
                format!(
                    "Ambiguous case collision  {}{time_tag}",
                    format_size(right.size)
                )
            }
        } else {
            String::new()
        };
        return Some((left_str, right_str));
    }

    let left = row.left.as_ref()?;
    let right = row.right.as_ref()?;

    let unverified_reason = match row.state {
        // `≈` rows carry the same size/time detail, plus why the contents were
        // never compared (Issue #232).
        DiffState::Unverified(reason) => Some(reason),
        _ => None,
    };

    let left_time = format_system_time(&left.modified);
    let right_time = format_system_time(&right.modified);

    let (left_tag, right_tag) = newer_tag(left.modified, right.modified);
    let reason = unverified_reason
        .map(|r| format!("  ·  {}", r.detail()))
        .unwrap_or_default();

    let show_names = row.left_name != row.right_name;

    let left_name_prefix = if show_names {
        format!("{}  ", row.left_name)
    } else {
        String::new()
    };
    let right_name_prefix = if show_names {
        format!("{}  ", row.right_name)
    } else {
        String::new()
    };

    let left_str = if left.is_dir {
        format!("{}{}{}", left_name_prefix, left_time, left_tag)
    } else {
        format!(
            "{}{} {}{}",
            left_name_prefix,
            format_size(left.size),
            left_time,
            left_tag
        )
    };
    let right_str = if right.is_dir {
        format!("{}{}{}{}", right_name_prefix, right_time, right_tag, reason)
    } else {
        format!(
            "{}{} {}{}{}",
            right_name_prefix,
            format_size(right.size),
            right_time,
            right_tag,
            reason
        )
    };
    Some((left_str, right_str))
}

/// Selected row as `n/N` among currently visible (filtered) rows, 1-based.
/// `None` when the tree is empty so the pane border stays clean.
pub(crate) fn tree_scroll_label(selected_idx: usize, total: usize) -> Option<String> {
    if total == 0 {
        None
    } else {
        let n = selected_idx.saturating_add(1).min(total);
        Some(format!("{n}/{total}"))
    }
}

/// Format a whole-tree inventory for the footer, dropping trailing units
/// that would not fit `width` display columns.
pub(super) fn format_tree_summary(summary: TreeSummary, width: usize) -> String {
    let mut units = vec![
        format!("{} differ", summary.differ),
        format!("{} left-only", summary.left_only),
        format!("{} right-only", summary.right_only),
    ];
    if summary.unverified > 0 {
        units.push(format!("{} unverified", summary.unverified));
    }
    units.push(format!("{} identical", summary.identical));
    while !units.is_empty() {
        let line = units.join(" · ");
        if crate::wrap::display_width(&line) <= width {
            return line;
        }
        units.pop();
    }
    String::new()
}

/// The selected row's detail: the left side's at the left edge, the right
/// side's at the right edge, each cut to fit when they cannot both.
pub(super) fn detail_line(row: TreeRowView<'_>, width: usize, theme: Theme) -> Line<'static> {
    let Some((left_detail, right_detail)) = selected_row_detail(Some(row)) else {
        return Line::default();
    };
    let min_gutter = 2usize;
    let left_width = crate::wrap::display_width(&left_detail);
    let right_width = crate::wrap::display_width(&right_detail);

    let (left_out, right_out, space) = if width == 0 {
        (String::new(), String::new(), String::new())
    } else if left_width + right_width + min_gutter <= width {
        let padding = width - (left_width + right_width);
        (left_detail, right_detail, " ".repeat(padding))
    } else {
        let available = width.saturating_sub(min_gutter);
        let half = available / 2;
        let (left_alloc, right_alloc) = if left_width <= half {
            (left_width, available.saturating_sub(left_width))
        } else if right_width <= half {
            (available.saturating_sub(right_width), right_width)
        } else {
            (half, available - half)
        };
        let left_fit = crate::fit::truncate_to_width(&left_detail, left_alloc);
        let right_fit = crate::fit::truncate_to_width(&right_detail, right_alloc);
        let used = crate::wrap::display_width(&left_fit) + crate::wrap::display_width(&right_fit);
        let padding = width.saturating_sub(used).max(min_gutter.min(width));
        (left_fit, right_fit, " ".repeat(padding))
    };
    Line::from(vec![
        Span::styled(left_out, Style::default().fg(theme.accent)),
        Span::raw(space),
        Span::styled(right_out, Style::default().fg(theme.accent)),
    ])
}

/// The filter being typed, with as many of its key hints as fit.
pub(super) fn filter_input_line(
    input: &crate::text_input::TextInput,
    diffs_only: bool,
    width: usize,
    theme: Theme,
) -> Line<'static> {
    let mut spans = vec![Span::styled(
        " Filter: ",
        Style::default().fg(theme.warn).bold(),
    )];
    spans.extend(text_input_spans(input, Style::default().fg(theme.warn)));
    if diffs_only {
        spans.push(Span::styled(
            "  [diffs only]",
            Style::default().fg(theme.accent),
        ));
    }

    // Add filter hints with complete-unit truncation based on available width
    let prefix_w = 9; // " Filter: "
    let input_w = crate::wrap::display_width(&input.to_string()) + 1; // +1 for cursor
    let badge_w = if diffs_only { 14 } else { 0 }; // "  [diffs only]"
    let base_w = prefix_w + input_w + badge_w;

    if width > base_w {
        let avail = width - base_w;
        let hints = if avail >= 46 {
            Some("  Enter:apply · Esc:cancel · Ctrl+f:diffs only")
        } else if avail >= 26 {
            Some("  Enter:apply · Esc:cancel")
        } else if avail >= 13 {
            Some("  Enter:apply")
        } else {
            None
        };
        if let Some(hints) = hints {
            spans.push(Span::styled(hints, Style::default().fg(theme.dim)));
        }
    }
    Line::from(spans)
}

/// Paint the directory-tree content region (left / indicator / right panes).
///
/// Does not touch top bar or footer — those stay on the [`draw`] shell.
pub fn draw_tree_content(f: &mut Frame, view: &TreeView<'_>, layout: &TreeLayout) {
    let theme = view.theme;

    let mut left_items = Vec::new();
    let mut indicator_items = Vec::new();
    let mut right_items = Vec::new();

    // Pad the indicator column with a blank top line so symbols align
    // vertically with items in the bordered left/right panes (which have
    // a top border row).
    indicator_items.push(ListItem::new(""));
    let left_inner = layout.left.width.saturating_sub(2) as usize;
    let right_inner = layout.right.width.saturating_sub(2) as usize;

    if view.rows.is_empty() {
        left_items.push(
            ListItem::new(format_tree_cell(
                "  ",
                "",
                TREE_NO_VISIBLE_ENTRIES,
                left_inner,
            ))
            .style(Style::default().fg(theme.dim)),
        );
        right_items.push(
            ListItem::new(format_tree_cell(
                "  ",
                "",
                TREE_NO_VISIBLE_ENTRIES,
                right_inner,
            ))
            .style(Style::default().fg(theme.dim)),
        );
    } else {
        for (i, row) in view
            .rows
            .iter()
            .enumerate()
            .skip(view.scroll_offset)
            .take(view.visible_height)
        {
            let is_selected = i == view.selected_idx;
            let style = if is_selected {
                Style::default()
                    .bg(theme.selection_bg)
                    .fg(theme.selection_fg)
            } else {
                match row.state {
                    DiffState::Identical => Style::default().fg(theme.muted),
                    // Both are yellow warnings, but an established difference is
                    // bold so `≠` outweighs the merely-unverified `≈` (Issue #232).
                    DiffState::Unverified(_) => Style::default().fg(theme.warn),
                    DiffState::DifferentNewerLeft
                    | DiffState::DifferentNewerRight
                    | DiffState::DifferentSameTime => Style::default().fg(theme.warn).bold(),
                    DiffState::LeftOnly => Style::default().fg(theme.success),
                    DiffState::RightOnly => Style::default().fg(theme.info),
                    DiffState::TypeConflict => Style::default().fg(theme.error).bold(),
                }
            };

            let is_filter_active = view.is_filter_active;
            let indent = if is_filter_active {
                String::new()
            } else {
                "  ".repeat(row.depth)
            };

            // Left item
            if let Some(ref left_info) = row.left {
                // The filtered list is flat, so no row is collapsible there; the
                // trailing separator alone carries directory-ness.
                let icon =
                    disclosure_marker(!is_filter_active && left_info.is_dir, row.is_expanded);
                let name = entry_display_name(row.left_name, left_info.is_dir);
                let cell_text = if is_filter_active {
                    let rel_path = row.left_relative_path;
                    let prefix_width = crate::wrap::display_width(icon);
                    let inner_avail = left_inner.saturating_sub(prefix_width);
                    let parent = rel_path.parent().unwrap_or(Path::new(""));
                    let formatted = crate::fit::format_breadcrumb(parent, &name, inner_avail);
                    format!("{icon}{formatted}")
                } else {
                    format_tree_cell(&indent, icon, &name, left_inner)
                };
                left_items.push(ListItem::new(cell_text).style(style));
            } else {
                left_items.push(ListItem::new("").style(style));
            }

            // Indicator
            let base_symbol = match row.state {
                DiffState::Identical => "=",
                DiffState::Unverified(_) => "≈",
                DiffState::DifferentNewerLeft
                | DiffState::DifferentNewerRight
                | DiffState::DifferentSameTime => "≠",
                DiffState::LeftOnly => "<",
                DiffState::RightOnly => ">",
                DiffState::TypeConflict => "!",
            };
            let has_case_badge = row.has_case_conflict
                || row.contains_case_conflict
                || row.is_ambiguous_case_collision;
            let symbol_str = if has_case_badge {
                format!(" {base_symbol}Aa")
            } else {
                format!(" {base_symbol}")
            };
            indicator_items.push(ListItem::new(symbol_str).style(style));

            // Right item
            if let Some(ref right_info) = row.right {
                // The filtered list is flat, so no row is collapsible there; the
                // trailing separator alone carries directory-ness.
                let icon =
                    disclosure_marker(!is_filter_active && right_info.is_dir, row.is_expanded);
                let name = entry_display_name(row.right_name, right_info.is_dir);
                let cell_text = if is_filter_active {
                    let rel_path = row.right_relative_path;
                    let prefix_width = crate::wrap::display_width(icon);
                    let inner_avail = right_inner.saturating_sub(prefix_width);
                    let parent = rel_path.parent().unwrap_or(Path::new(""));
                    let formatted = crate::fit::format_breadcrumb(parent, &name, inner_avail);
                    format!("{icon}{formatted}")
                } else {
                    format_tree_cell(&indent, icon, &name, right_inner)
                };
                right_items.push(ListItem::new(cell_text).style(style));
            } else {
                right_items.push(ListItem::new("").style(style));
            }
        }
    }

    let left_title = Line::from(vec![
        Span::raw(" "),
        Span::styled("[1] ", Style::default().fg(theme.accent).bold()),
        Span::styled(
            crate::fit::truncate_path_left(view.left_root, 31),
            Style::default().bold(),
        ),
        Span::raw(" "),
    ]);
    let right_title = Line::from(vec![
        Span::raw(" "),
        Span::styled("[2] ", Style::default().fg(theme.accent).bold()),
        Span::styled(
            crate::fit::truncate_path_left(view.right_root, 31),
            Style::default().bold(),
        ),
        Span::raw(" "),
    ]);

    let border_style = |side| {
        if view.focused_side == Some(side) {
            Style::default().fg(theme.border_focus)
        } else {
            Style::default().fg(theme.dim)
        }
    };
    let left_border_style = border_style(Side::Left);
    let right_border_style = border_style(Side::Right);

    let scroll_title = tree_scroll_label(view.selected_idx, view.rows.len()).map(|label| {
        Line::from(Span::styled(
            format!(" {label} "),
            Style::default().fg(theme.muted),
        ))
        .right_aligned()
    });

    let mut left_block = Block::default()
        .title(left_title)
        .border_style(left_border_style)
        .borders(Borders::ALL);
    let mut right_block = Block::default()
        .title(right_title)
        .border_style(right_border_style)
        .borders(Borders::ALL);
    if let Some(scroll_title) = scroll_title {
        left_block = left_block.title_bottom(scroll_title.clone());
        right_block = right_block.title_bottom(scroll_title);
    }

    let left_list = List::new(left_items).block(left_block);

    let indicator_list = List::new(indicator_items);

    let right_list = List::new(right_items).block(right_block);

    f.render_widget(left_list, layout.left);
    f.render_widget(indicator_list, layout.indicator);
    f.render_widget(right_list, layout.right);
}

/// Paint the inline File Diff panel below the Directory Tree panes: a
/// bordered box with a placeholder, an unsupported-file message, or the same
/// diff content full-screen File Diff paints, windowed to the panel's own
/// height (ADR-0008).
pub(super) fn draw_inline_panel(
    f: &mut Frame,
    view: &crate::view::InlinePanelView<'_>,
    focused: bool,
    panel: &crate::layout::InlinePanelLayout,
    theme: Theme,
) {
    let area = panel.area;
    let title = Line::from(vec![
        Span::raw(" "),
        Span::styled("[3] ", Style::default().fg(theme.accent).bold()),
        Span::raw("File Diff "),
    ]);
    let border = if focused {
        theme.border_focus
    } else {
        theme.dim
    };
    let block = Block::bordered()
        .title(title)
        .style(theme.base_style())
        .border_style(Style::default().fg(border));
    let inner = block.inner(area);
    f.render_widget(block, area);
    match view {
        crate::view::InlinePanelView::Loading => {
            let line = Line::from(Span::styled("Loading…", Style::default().fg(theme.dim)));
            f.render_widget(Paragraph::new(line), inner);
        }
        crate::view::InlinePanelView::Unsupported(message) => {
            let line = Line::from(Span::styled(
                message.to_string(),
                Style::default().fg(theme.warn),
            ));
            f.render_widget(Paragraph::new(line), inner);
        }
        crate::view::InlinePanelView::Ready(diff_view) => {
            // Laid out by `tree_layout` from the inputs frame preparation
            // sized the viewport by, so the two cannot disagree.
            debug_assert!(
                panel.diff.is_some(),
                "a Ready panel is laid out with its diff"
            );
            if let Some(diff_layout) = &panel.diff {
                draw_diff_content(f, diff_view, diff_layout);
            }
        }
    }
}

/// Shown in the directory tree panes when neither side has visible entries. Non-selectable.
pub const TREE_NO_VISIBLE_ENTRIES: &str = "No visible entries";

/// Two-column prefix that marks a directory's expand state and keeps files
/// aligned with their siblings. Files carry no icon, so the tree reads as
/// structure rather than decoration.
fn disclosure_marker(is_dir: bool, is_expanded: bool) -> &'static str {
    match (is_dir, is_expanded) {
        (false, _) => "  ",
        (true, true) => "\u{25be} ",
        (true, false) => "\u{25b8} ",
    }
}

/// Entry name as shown in a pane: directories carry a trailing separator so
/// they stay recognizable once the disclosure marker scrolls out of a
/// breadcrumb or a truncated cell.
fn entry_display_name(name: &str, is_dir: bool) -> String {
    if is_dir {
        format!("{name}/")
    } else {
        name.to_string()
    }
}

fn format_tree_cell(indent: &str, icon: &str, name: &str, inner_width: usize) -> String {
    let prefix_width = crate::wrap::display_width(indent) + crate::wrap::display_width(icon);
    let name = crate::fit::truncate_filename_middle(name, inner_width.saturating_sub(prefix_width));
    format!("{indent}{icon}{name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, FlatRow};
    use crate::ui::tests::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

    /// The inline File Diff panel paints below the tree panes, with a
    /// placeholder while loading, and is absent entirely when its Command
    /// has not enabled it.
    #[test]
    fn test_draw_tree_content_shows_the_inline_panel_once_enabled() {
        let backend = TestBackend::new(120, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "left\n").unwrap();
        std::fs::write(right.path().join("a.txt"), "right\n").unwrap();
        let mut app = App::new(left.path().to_path_buf(), right.path().to_path_buf());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: PathBuf::from("a.txt"),
                name: "a.txt".to_string(),
                left: Some(crate::test_support::file_info(false)),
                right: Some(crate::test_support::file_info(false)),
                ..Default::default()
            }]);
        app.apply_filter();

        draw_frame(&mut terminal, &mut app);
        let before = format!("{:?}", terminal.backend().buffer());
        assert!(
            !before.contains("File Diff"),
            "disabled by default: no panel"
        );

        app.toggle_inline_file_diff();
        app.sync_inline_file_diff();
        draw_frame(&mut terminal, &mut app);
        let loading = format!("{:?}", terminal.backend().buffer());
        assert!(loading.contains("File Diff"), "{loading}");
        assert!(loading.contains("Loading"), "{loading}");

        app.finish_file_diff_load();
        draw_frame(&mut terminal, &mut app);
        let ready = format!("{:?}", terminal.backend().buffer());
        assert!(ready.contains("left"), "{ready}");
        assert!(ready.contains("right"), "{ready}");
    }

    #[test]
    fn test_disclosure_marker_and_display_name_keep_files_and_directories_aligned() {
        // Every prefix is two columns wide, so both panes stay aligned whatever
        // the row holds.
        assert_eq!(disclosure_marker(true, false), "\u{25b8} ");
        assert_eq!(disclosure_marker(true, true), "\u{25be} ");
        assert_eq!(disclosure_marker(false, false), "  ");
        assert_eq!(disclosure_marker(false, true), "  ");
        for is_dir in [true, false] {
            for expanded in [true, false] {
                assert_eq!(
                    crate::wrap::display_width(disclosure_marker(is_dir, expanded)),
                    2
                );
            }
        }

        assert_eq!(entry_display_name("src", true), "src/");
        assert_eq!(entry_display_name("main.rs", false), "main.rs");
    }

    /// Content seam: dual panes + indicator from a hand-built [`TreeView`] only
    /// (no `App`, no top bar / footer). Part of #128 fixture-cost goal.
    #[test]
    fn test_draw_tree_content_without_full_app() {
        use crate::diff::FileInfo;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![FlatRow {
            depth: 0,
            relative_path: PathBuf::from("only-left.txt"),
            name: "only-left.txt".to_string(),
            state: DiffState::LeftOnly,
            left: Some(FileInfo {
                is_dir: false,
                size: 10,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: None,
            ..Default::default()
        }];
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: 15,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 120, 1),
            left: Rect::new(0, 1, 55, 16),
            indicator: Rect::new(55, 1, 4, 16),
            right: Rect::new(59, 1, 61, 16),
            footer: Rect::new(0, 17, 120, 3),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_tree_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("[1]") && buffer_string.contains("/left"),
            "tree content should show left pane path title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("[2]") && buffer_string.contains("/right"),
            "tree content should show right pane path title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("only-left.txt"),
            "tree content should list the LeftOnly row: {buffer_string}"
        );
        assert!(
            buffer_string.contains("1/1"),
            "pane bottom border should show selected row over visible total: {buffer_string}"
        );
    }

    #[test]
    fn test_draw_tree_content_empty_state_renders_no_visible_entries() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows: Vec<FlatRow> = Vec::new();
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: 15,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 120, 1),
            left: Rect::new(0, 1, 55, 16),
            indicator: Rect::new(55, 1, 4, 16),
            right: Rect::new(59, 1, 61, 16),
            footer: Rect::new(0, 17, 120, 3),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_tree_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains(TREE_NO_VISIBLE_ENTRIES),
            "empty tree should render '{TREE_NO_VISIBLE_ENTRIES}': {buffer_string}"
        );
        assert!(
            !buffer_string.contains("0/0"),
            "empty tree should omit the scroll position label: {buffer_string}"
        );
    }

    #[test]
    fn test_draw_tree_content_empty_state_narrow_width_truncates() {
        let backend = TestBackend::new(30, 10);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows: Vec<FlatRow> = Vec::new();
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: 6,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 30, 1),
            left: Rect::new(0, 1, 13, 8),
            indicator: Rect::new(13, 1, 4, 8),
            right: Rect::new(17, 1, 13, 8),
            footer: Rect::new(0, 9, 30, 1),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_tree_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        // Truncated version with ellipsis should be present
        assert!(
            buffer_string.contains('…') || buffer_string.contains("No"),
            "narrow pane should truncate empty state gracefully: {buffer_string}"
        );
    }

    #[test]
    fn test_format_tree_summary_drops_trailing_units_on_narrow_width() {
        let summary = TreeSummary {
            differ: 12,
            left_only: 3,
            right_only: 8,
            unverified: 2,
            identical: 214,
        };
        assert_eq!(
            format_tree_summary(summary, 80),
            "12 differ · 3 left-only · 8 right-only · 2 unverified · 214 identical"
        );
        let without_identical = format_tree_summary(summary, 55);
        assert!(
            without_identical.contains("2 unverified") && !without_identical.contains("identical"),
            "identical should drop first: {without_identical}"
        );
        assert_eq!(format_tree_summary(summary, 12), "12 differ");
        assert_eq!(tree_scroll_label(0, 10), Some("1/10".to_string()));
        assert_eq!(tree_scroll_label(9, 10), Some("10/10".to_string()));
        assert_eq!(tree_scroll_label(0, 0), None);
    }

    #[test]
    fn test_draw_tree_footer_empty_tree_has_no_detail_line() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let footer_view = FooterView {
            rows: vec![FooterRow::Palette {
                change_keys: false,
                right_click: true,
            }],
            theme: Theme::DARK,
            install_method: &crate::upgrade::InstallMethod::Standalone,
            keymap: &crate::keymap::Keymap::default(),
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 120, 1),
            left: Rect::new(0, 1, 55, 17),
            indicator: Rect::new(55, 1, 4, 17),
            right: Rect::new(59, 1, 61, 17),
            footer: Rect::new(0, 18, 120, 2),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_footer(f, &footer_view, layout.footer))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            !buffer_string.contains("B ·") && !buffer_string.contains("UTC"),
            "footer should not have file detail line when row is None: {buffer_string}"
        );
    }

    /// Issue #242: a long tree file name is middle-truncated with `…` so the
    /// prefix and tail stay visible instead of clipping at the pane edge.
    #[test]
    fn test_draw_tree_content_middle_truncates_long_file_names() {
        use crate::diff::FileInfo;
        use std::time::SystemTime;

        let backend = TestBackend::new(52, 12);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![FlatRow {
            depth: 0,
            relative_path: PathBuf::from("IIS_Management_Service.png"),
            name: "IIS_Management_Service.png".to_string(),
            state: DiffState::Identical,
            left: Some(FileInfo {
                is_dir: false,
                size: 10,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 10,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        }];
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: 8,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 52, 1),
            left: Rect::new(0, 1, 24, 10),
            indicator: Rect::new(24, 1, 4, 10),
            right: Rect::new(28, 1, 24, 10),
            footer: Rect::new(0, 11, 52, 1),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_tree_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let y = find_row_containing(buffer, "IIS_");
        let row = buffer_row_string(buffer, y);
        assert!(
            row.contains('…'),
            "truncated names must show an ellipsis: {row}"
        );
        assert!(
            row.contains(".png"),
            "the tail (here the extension) must survive truncation: {row}"
        );
        assert!(
            !row.contains("IIS_Management_Service.png"),
            "the full name must not be hard-clipped without a marker: {row}"
        );
    }

    #[test]
    fn test_draw_tree_footer_mentions_help_key() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows: Vec<FlatRow> = Vec::new();
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let method = crate::upgrade::InstallMethod::Standalone;

        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let area = Rect::new(0, 0, 120, 20);
        let layout = tree_layout(&inputs, area);
        let top_bar_view = TopBarView {
            screen: ScreenKind::DirectoryTree,
            precise_mode: false,
            diff_show_full: false,
            diff_wrap: false,
            scan_in_progress: false,
            scan_progress_count: 0,
            spinner_frame: 0,
            theme: Theme::DARK,
            config_key: Some("C".to_string()),
            help_key: Some("?".to_string()),
        };
        let tree_view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: layout.left.height.saturating_sub(2) as usize,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let footer_view = FooterView {
            rows: vec![FooterRow::Palette {
                change_keys: false,
                right_click: true,
            }],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &crate::keymap::Keymap::default(),
        };

        terminal
            .draw(|f| {
                draw_top_bar_content(f, &top_bar_view, layout.top_bar);
                draw_tree_content(f, &tree_view, &layout);
                draw_footer(f, &footer_view, layout.footer);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("(?)Help"),
            "Top bar should hint at the ? Help key"
        );
        assert!(
            buffer_string.contains("[1]") && buffer_string.contains("[2]"),
            "Pane titles should show [1]/[2] focus shortcuts"
        );
        assert!(
            !buffer_string.contains("Left  ·") && !buffer_string.contains("Right  ·"),
            "Footer should not duplicate 1/2 pane focus hints"
        );
    }

    #[test]
    fn test_selected_row_detail_newer_left() {
        use crate::diff::FileInfo;
        use std::time::{Duration, SystemTime};

        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("file.txt"),
            name: "file.txt".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 2048,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000),
            }),
            ..Default::default()
        };

        let (left_detail, right_detail) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(
            left_detail.contains("(newer)"),
            "Left side should contain '(newer)': {}",
            left_detail
        );
        assert!(
            !right_detail.contains("(newer)"),
            "Right side should not contain '(newer)': {}",
            right_detail
        );
        assert!(
            left_detail.contains("2.0 KB"),
            "Should show left size: {}",
            left_detail
        );
        assert!(
            right_detail.contains("1.0 KB"),
            "Should show right size: {}",
            right_detail
        );
    }

    /// Issue #245: Metadata strip is present for identical files to confirm why they match.
    #[test]
    fn test_selected_row_detail_identical_shows_metadata_for_both_sides() {
        use crate::diff::FileInfo;
        use std::time::SystemTime;

        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("same.txt"),
            name: "same.txt".to_string(),
            state: DiffState::Identical,
            left: Some(FileInfo {
                is_dir: false,
                size: 517,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 517,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };

        let (left_detail, right_detail) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(
            left_detail.contains("517 B"),
            "Left should contain size: {left_detail}"
        );
        assert!(
            right_detail.contains("517 B"),
            "Right should contain size: {right_detail}"
        );
        assert!(
            left_detail.contains("1970-01-01 00:00:00 UTC"),
            "Left should contain timestamp"
        );
        assert!(
            right_detail.contains("1970-01-01 00:00:00 UTC"),
            "Right should contain timestamp"
        );
    }

    #[test]
    fn test_selected_row_detail_newer_right() {
        use crate::diff::FileInfo;
        use std::time::{Duration, SystemTime};

        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("file.txt"),
            name: "file.txt".to_string(),
            state: DiffState::DifferentNewerRight,
            left: Some(FileInfo {
                is_dir: false,
                size: 512,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000),
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 2048,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            }),
            ..Default::default()
        };

        let (left_detail, right_detail) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(
            right_detail.contains("(newer)"),
            "Right side should contain '(newer)': {}",
            right_detail
        );
        assert!(
            !left_detail.contains("(newer)"),
            "Left side should not contain '(newer)': {}",
            left_detail
        );
        assert!(
            left_detail.contains("512 B"),
            "Should show left size: {}",
            left_detail
        );
        assert!(
            right_detail.contains("2.0 KB"),
            "Should show right size: {}",
            right_detail
        );
    }

    #[test]
    fn test_selected_row_detail_same_time() {
        use crate::diff::FileInfo;
        use std::time::{Duration, SystemTime};

        let mtime = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("file.txt"),
            name: "file.txt".to_string(),
            state: DiffState::DifferentSameTime,
            left: Some(FileInfo {
                is_dir: false,
                size: 2048,
                modified: mtime,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: mtime,
            }),
            ..Default::default()
        };

        let (left_detail, right_detail) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(
            !left_detail.contains("(newer)"),
            "Left side should not mark as newer: {}",
            left_detail
        );
        assert!(
            !right_detail.contains("(newer)"),
            "Right side should not mark as newer: {}",
            right_detail
        );
        assert!(left_detail.contains("2.0 KB"), "Should contain left size");
        assert!(right_detail.contains("1.0 KB"), "Should contain right size");
    }

    #[test]
    fn test_selected_row_detail_directory() {
        use crate::diff::FileInfo;
        use std::time::{Duration, SystemTime};

        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("subdir"),
            name: "subdir".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: true,
                size: 0,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            }),
            right: Some(FileInfo {
                is_dir: true,
                size: 0,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000),
            }),
            ..Default::default()
        };

        let (left_detail, right_detail) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(
            !left_detail.contains("KB") && !left_detail.contains("MB"),
            "Left detail should not show size: {}",
            left_detail
        );
        assert!(
            !right_detail.contains("KB") && !right_detail.contains("MB"),
            "Right detail should not show size: {}",
            right_detail
        );
        assert!(left_detail.contains("(newer)"), "Should mark left as newer");
        assert!(
            !right_detail.contains("(newer)"),
            "Should not mark right as newer"
        );
    }

    #[test]
    fn test_selected_row_detail_none_for_single_sided() {
        use crate::diff::FileInfo;
        use std::time::SystemTime;

        // LeftOnly should return None
        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("only_left.txt"),
            name: "only_left.txt".to_string(),
            state: DiffState::LeftOnly,
            left: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: None,
            ..Default::default()
        };
        assert!(selected_row_detail(Some((&row).into())).is_none());

        // RightOnly should return None
        let row = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("only_right.txt"),
            name: "only_right.txt".to_string(),
            state: DiffState::RightOnly,
            left: None,
            right: Some(FileInfo {
                is_dir: false,
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        assert!(selected_row_detail(Some((&row).into())).is_none());
    }

    #[test]
    fn test_selected_row_detail_none_for_missing_row() {
        assert!(selected_row_detail(None).is_none());
    }

    #[test]
    fn test_selected_row_detail_none_for_ambiguous_row_without_sides() {
        let row = FlatRow {
            is_ambiguous_case_collision: true,
            ..Default::default()
        };

        assert!(selected_row_detail(Some((&row).into())).is_none());
    }

    #[test]
    fn test_state_column_does_not_show_side_indicators() {
        // After the readability improvement, the State column should NOT contain
        // (L) or (R) side markers — that info moved to the footer detail line.
        // Content-only concern (the State/indicator column), no footer involved.
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows: Vec<FlatRow> = Vec::new();
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: 17,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 120, 1),
            left: Rect::new(0, 1, 58, 18),
            indicator: Rect::new(58, 1, 4, 18),
            right: Rect::new(62, 1, 58, 18),
            footer: Rect::new(0, 19, 120, 1),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_tree_content(f, &view, &layout))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        // The old "(L)" / "(R)" indicators should no longer appear in the State column
        assert!(
            !buffer_string.contains("(L)"),
            "State column should not contain '(L)' anymore"
        );
        assert!(
            !buffer_string.contains("(R)"),
            "State column should not contain '(R)' anymore"
        );
    }

    #[test]
    fn test_footer_detail_line_shown_for_different_file() {
        use crate::diff::FileInfo;
        use std::time::{Duration, SystemTime};

        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        // A row with a difference so the detail line appears in the footer.
        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("diff.txt"),
            name: "diff.txt".to_string(),
            state: DiffState::DifferentNewerLeft,
            left: Some(FileInfo {
                is_dir: false,
                size: 2048,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000),
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000),
            }),
            ..Default::default()
        };
        let method = crate::upgrade::InstallMethod::Standalone;

        let inputs = TreeLayoutInputs {
            footer_rows: 2,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 120, 20));
        let view = FooterView {
            rows: vec![
                FooterRow::Detail((&flat).into()),
                FooterRow::Palette {
                    change_keys: false,
                    right_click: true,
                },
            ],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &crate::keymap::Keymap::default(),
        };

        terminal
            .draw(|f| draw_footer(f, &view, layout.footer))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("(newer)"),
            "Footer should show '(newer)' tag for the detail line: {}",
            buffer_string
        );
    }

    /// Issue #245: Metadata strip is rendered for identical files in the tree footer.
    #[test]
    fn test_footer_detail_line_shown_for_identical_file() {
        use crate::diff::FileInfo;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("same.txt"),
            name: "same.txt".to_string(),
            state: DiffState::Identical,
            left: Some(FileInfo {
                is_dir: false,
                size: 517,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 517,
                modified: SystemTime::UNIX_EPOCH,
            }),
            ..Default::default()
        };
        let method = crate::upgrade::InstallMethod::Standalone;

        let inputs = TreeLayoutInputs {
            footer_rows: 2,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 120, 20));
        let view = FooterView {
            rows: vec![
                FooterRow::Detail((&flat).into()),
                FooterRow::Palette {
                    change_keys: false,
                    right_click: true,
                },
            ],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &crate::keymap::Keymap::default(),
        };

        terminal
            .draw(|f| draw_footer(f, &view, layout.footer))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("517 B"),
            "Footer must show file size for identical files: {buffer_string}"
        );
    }

    /// Issue #245: Left and right metadata must reserve a minimum gutter and truncate
    /// cleanly without colliding at narrow widths.
    #[test]
    fn test_footer_detail_line_reserves_minimum_gutter_at_narrow_width() {
        use crate::diff::FileInfo;
        use std::time::{Duration, SystemTime};

        // Narrow terminal of width 64
        let width = 64u16;
        let backend = TestBackend::new(width, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let flat = FlatRow {
            depth: 0,
            relative_path: PathBuf::from("data.bin"),
            name: "data.bin".to_string(),
            state: DiffState::DifferentNewerRight,
            left: Some(FileInfo {
                is_dir: false,
                size: 65638, // 64.1 KB
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_508_572_793), // 2017-10-21
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 115404, // 112.7 KB
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(1_781_922_891), // 2026-06-20 (newer)
            }),
            ..Default::default()
        };
        let method = crate::upgrade::InstallMethod::Standalone;

        let inputs = TreeLayoutInputs {
            footer_rows: 2,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, width, 20));
        let view = FooterView {
            rows: vec![
                FooterRow::Detail((&flat).into()),
                FooterRow::Palette {
                    change_keys: false,
                    right_click: true,
                },
            ],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &crate::keymap::Keymap::default(),
        };

        terminal
            .draw(|f| draw_footer(f, &view, layout.footer))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let detail_row_y = layout.footer.y;
        let row_str = buffer_row_string(buffer, detail_row_y);

        // Left and right must NOT collide into e.g. "UTC112.7"
        assert!(
            !row_str.contains("UTC112.7"),
            "Left and right metadata must not run together: {row_str}"
        );
        // There must be at least two spaces between left and right
        assert!(
            row_str.contains("64.1 KB") && row_str.contains("  "),
            "Must preserve minimum gutter and left info: {row_str}"
        );
        // Row length must not exceed width
        assert!(
            crate::wrap::display_width(&row_str) <= width as usize,
            "Row width must fit terminal: {row_str}"
        );
    }

    /// Issue #232: `≈` needs its own indicator glyph, distinct from both `=` and `≠`.
    #[test]
    fn test_tree_indicator_shows_approx_symbol_for_unverified_rows() {
        use crate::diff::{FileInfo, UnverifiedReason};
        use std::time::{Duration, SystemTime};

        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let rows = vec![FlatRow {
            depth: 0,
            relative_path: PathBuf::from("image.png"),
            name: "image.png".to_string(),
            state: DiffState::Unverified(UnverifiedReason::NotCompared),
            left: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(600),
            }),
            ..Default::default()
        }];
        let left_root = PathBuf::from("/left");
        let right_root = PathBuf::from("/right");
        let view = TreeView {
            rows: crate::view::TreeRowsView::new(&rows),
            scroll_offset: 0,
            selected_idx: 0,
            visible_height: 17,
            left_root: &left_root,
            right_root: &right_root,
            focused_side: Some(Side::Left),
            theme: Theme::DARK,
            is_filter_active: false,
        };
        let layout = TreeLayout {
            top_bar: Rect::new(0, 0, 120, 1),
            left: Rect::new(0, 1, 58, 18),
            indicator: Rect::new(58, 1, 4, 18),
            right: Rect::new(62, 1, 58, 18),
            footer: Rect::new(0, 19, 120, 1),
            inline: None,
            inline_fits: false,
        };

        terminal
            .draw(|f| draw_tree_content(f, &view, &layout))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("≈"),
            "unverified rows must render the `≈` indicator: {}",
            buffer_string
        );
        assert!(
            !buffer_string.contains("≠"),
            "an unverified row must not claim a difference: {}",
            buffer_string
        );
    }

    /// Issue #232: the reason a pair is `≈` belongs in the selected-row details.
    #[test]
    fn test_selected_row_detail_exposes_the_unverified_reason() {
        use crate::diff::{FileInfo, UnverifiedReason};
        use std::time::{Duration, SystemTime};

        let row = |state| FlatRow {
            depth: 0,
            relative_path: PathBuf::from("image.png"),
            name: "image.png".to_string(),
            state,
            left: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH,
            }),
            right: Some(FileInfo {
                is_dir: false,
                size: 1024,
                modified: SystemTime::UNIX_EPOCH + Duration::from_secs(600),
            }),
            ..Default::default()
        };

        let fast = row(DiffState::Unverified(UnverifiedReason::NotCompared));
        let (left, right) = selected_row_detail(Some((&fast).into())).unwrap();
        assert!(right.contains("content unverified (fast scan)"), "{right}");
        // The newer side is still derived from the timestamps the row holds.
        assert!(!left.contains("(newer)"), "{left}");
        assert!(right.contains("(newer)"), "{right}");

        let failed = row(DiffState::Unverified(UnverifiedReason::HashFailed));
        let (_, right) = selected_row_detail(Some((&failed).into())).unwrap();
        assert!(
            right.contains("content unverified (read failed)"),
            "{right}"
        );

        // Established differences keep their existing detail line, reason-free.
        let different = row(DiffState::DifferentNewerRight);
        let (_, right) = selected_row_detail(Some((&different).into())).unwrap();
        assert!(!right.contains("content unverified"), "{right}");
    }

    #[test]
    fn test_selected_row_detail_with_case_conflict() {
        let row = FlatRow {
            name: "File.txt".to_string(),
            left_name_raw: Some("FILE.TXT".to_string()),
            right_name_raw: Some("file.txt".to_string()),
            relative_path: PathBuf::from("dir/File.txt"),
            has_case_conflict: true,
            state: DiffState::Identical,
            left: Some(crate::diff::FileInfo {
                size: 42,
                modified: SystemTime::UNIX_EPOCH,
                is_dir: false,
            }),
            right: Some(crate::diff::FileInfo {
                size: 42,
                modified: SystemTime::UNIX_EPOCH,
                is_dir: false,
            }),
            ..Default::default()
        };
        let (left_d, right_d) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(left_d.contains("FILE.TXT"));
        assert!(right_d.contains("file.txt"));
    }

    #[test]
    fn test_selected_row_detail_with_ambiguous_case_collision() {
        let row = FlatRow {
            name: "Foo".to_string(),
            relative_path: PathBuf::from("Foo"),
            is_ambiguous_case_collision: true,
            state: DiffState::LeftOnly,
            left: Some(crate::diff::FileInfo {
                size: 10,
                modified: SystemTime::UNIX_EPOCH,
                is_dir: false,
            }),
            right: None,
            ..Default::default()
        };
        let (left_d, right_d) = selected_row_detail(Some((&row).into())).unwrap();
        assert!(left_d.contains("Ambiguous case collision"));
        assert_eq!(right_d, "");
    }
}
