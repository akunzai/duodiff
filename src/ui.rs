use crate::diff::{DiffState, TreeSummary};
use crate::layout::{
    close_button_rect, config_layout, confirm_chip_text, confirm_layout, diff_layout, help_layout,
    palette_layout, top_bar_columns, top_bar_links_text, tree_layout, ConfirmRow, DiffLayout,
    TreeLayout, CONFIRM_BUTTON_GAP, CONFIRM_PAD_X, CONFIRM_PAD_Y, TOPBAR_GAP,
};
#[cfg(test)]
use crate::layout::{DiffLayoutInputs, TreeLayoutInputs};
use crate::side::Side;
use crate::theme::Theme;
use crate::view::{
    ConfigView, ConfirmView, DiffView, ExclusionEditorView, FooterRow, FooterView, HelpTopicView,
    HelpView, PaletteView, ScreenKind, TopBarView, TreeRowView, TreeView,
};
use ratatui::{prelude::*, widgets::*};
use std::path::Path;
use std::time::SystemTime;
use unicode_width::UnicodeWidthStr;

/// Format a `SystemTime` as a UTC datetime string (`YYYY-MM-DD HH:MM:SS UTC`).
/// Uses UTC everywhere so we do not need platform-specific localtime (no `libc`).
fn format_system_time(t: &SystemTime) -> String {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(dur) => {
            let total_secs = dur.as_secs() as i64;
            let s = total_secs.rem_euclid(60);
            let m = (total_secs / 60).rem_euclid(60);
            let h = (total_secs / 3600).rem_euclid(24);
            let days = total_secs.div_euclid(86400);
            let (y, mo, d) = days_to_date(days);
            format!("{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02} UTC")
        }
        Err(_) => "unknown".to_string(),
    }
}

/// Gregorian civil date for `days_since_epoch` days after 1970-01-01 (UTC).
fn days_to_date(days_since_epoch: i64) -> (i64, i64, i64) {
    let mut y = 1970;
    let mut remaining = days_since_epoch;
    loop {
        let days_in_year = if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) {
            366
        } else {
            365
        };
        if remaining < days_in_year {
            break;
        }
        remaining -= days_in_year;
        y += 1;
    }
    let leap = y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let month_days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    let mut mo = 0;
    for (i, &md) in month_days.iter().enumerate() {
        if remaining < md {
            mo = i as i64 + 1;
            break;
        }
        remaining -= md;
    }
    (y, mo, remaining + 1)
}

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

/// Format byte size in a human-friendly form.
fn format_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

/// Render `input`'s text with a reverse-video block cursor at its real (char, not byte)
/// position, so multi-byte CJK text and mid-string editing show the cursor correctly.
/// `cursor_style` is the caller's accent colour; the cursor block always reverses video
/// regardless, so it stays visible over any text colour.
fn text_input_spans(
    input: &crate::text_input::TextInput,
    cursor_style: Style,
) -> Vec<Span<'static>> {
    let chars: Vec<char> = input.chars().collect();
    let cursor = input.cursor().min(chars.len());
    let rev = cursor_style.add_modifier(Modifier::REVERSED);
    let mut spans = Vec::new();
    let before: String = chars[..cursor].iter().collect();
    if !before.is_empty() {
        spans.push(Span::raw(before));
    }
    if cursor < chars.len() {
        spans.push(Span::styled(chars[cursor].to_string(), rev));
        let after: String = chars[cursor + 1..].iter().collect();
        if !after.is_empty() {
            spans.push(Span::raw(after));
        }
    } else {
        spans.push(Span::styled(" ".to_string(), rev));
    }
    spans
}

pub const SPINNER_FRAMES: &[&str] = &["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn spinner_char(frame: usize) -> &'static str {
    SPINNER_FRAMES[frame % SPINNER_FRAMES.len()]
}

/// Paint the top bar from a hand-built [`TopBarView`] (no full `App`).
pub fn draw_top_bar_content(f: &mut Frame, view: &TopBarView, area: Rect) {
    let theme = view.theme;
    let (left_col, right_col) = top_bar_columns(area);

    let scan_indicator = if view.scan_in_progress {
        let spinner = spinner_char(view.spinner_frame);
        if view.scan_progress_count > 0 {
            format!(
                " {} Scanning ({} items)...",
                spinner, view.scan_progress_count
            )
        } else {
            format!(" {} Scanning...", spinner)
        }
    } else {
        String::new()
    };

    let left_text = match view.screen {
        ScreenKind::DirectoryTree => {
            if view.precise_mode {
                format!(" duodiff - Directory Tree [Precise]{} ", scan_indicator)
            } else {
                format!(" duodiff - Directory Tree [Fast]{} ", scan_indicator)
            }
        }
        ScreenKind::FileDiff => {
            let context_label = if view.diff_show_full {
                "Full"
            } else {
                "Diff Only"
            };
            let wrap_label = if view.diff_wrap { "Wrap" } else { "No Wrap" };
            format!(
                " duodiff - File Diff [{}] [{}]{} ",
                context_label, wrap_label, scan_indicator
            )
        }
        ScreenKind::Config => format!(" duodiff - Config{} ", scan_indicator),
        ScreenKind::Help => format!(" duodiff - Help{} ", scan_indicator),
    };

    let left_p = Paragraph::new(Line::from(vec![Span::styled(
        left_text,
        Style::default().fg(theme.emphasis).bold(),
    )]));
    f.render_widget(left_p, left_col);

    let (config_link, help_link) =
        top_bar_links_text(view.config_key.as_deref(), view.help_key.as_deref());
    let mut spans = vec![Span::raw(" ")];
    for (text, highlighted) in config_link.parts {
        spans.push(top_bar_span(text, highlighted, theme));
    }
    spans.push(Span::raw(TOPBAR_GAP));
    for (text, highlighted) in help_link.parts {
        spans.push(top_bar_span(text, highlighted, theme));
    }
    spans.push(Span::raw(" "));
    let right_p = Paragraph::new(Line::from(spans)).alignment(Alignment::Right);
    f.render_widget(right_p, right_col);
}

fn top_bar_span(text: String, highlighted: bool, theme: Theme) -> Span<'static> {
    if highlighted {
        Span::styled(text, Style::default().fg(theme.accent).bold())
    } else {
        Span::styled(text, Style::default().fg(theme.muted))
    }
}

pub fn draw(f: &mut Frame, screen: &crate::view::ScreenView<'_>) {
    // Paint the full canvas so every unfilled cell uses the theme background (no-op for
    // dark theme where bg=Reset; effective for light theme which sets a white canvas).
    f.render_widget(
        Block::default().style(screen.top_bar.theme.base_style()),
        f.area(),
    );

    match &screen.base {
        crate::view::BaseScreenView::DirectoryTree(view) => {
            let layout = tree_layout(&view.layout_inputs, f.area());
            draw_top_bar_content(f, &screen.top_bar, layout.top_bar);
            draw_tree_content(f, &view.content, &layout);
            if let (Some(panel), Some(inline)) = (&layout.inline, &view.inline) {
                draw_inline_panel(f, inline, view.inline_focused, panel, screen.top_bar.theme);
            }
            draw_footer(f, &view.footer, layout.footer);
        }
        crate::view::BaseScreenView::FileDiff(view) => {
            let layout = diff_layout(&view.layout_inputs, f.area());
            draw_top_bar_content(f, &screen.top_bar, layout.top_bar);
            draw_diff_content(f, &view.content, &layout);
            // Only the Screen has a close button: `[x]` is Back, which the
            // Inline panel does not have (#466).
            if view.content.info.is_some() {
                draw_close_button(f, layout.right);
            }
            draw_footer(f, &view.footer, layout.footer);
        }
        crate::view::BaseScreenView::Config(view) => {
            draw_config_screen(f, &screen.top_bar, view);
        }
        crate::view::BaseScreenView::Help(view) => {
            draw_help_screen(f, &screen.top_bar, view);
        }
    }

    if let Some(loading) = &screen.loading {
        draw_loading_content(f, loading, f.area());
    }

    if let Some(confirm) = &screen.confirm {
        draw_confirm_content(f, confirm, f.area());
    }
    if let Some(palette) = &screen.palette {
        draw_palette_content(f, palette, f.area());
    }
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
pub(crate) fn format_tree_summary(summary: TreeSummary, width: usize) -> String {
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

/// Paint a screen's footer: one line for each row its view lists, so the
/// footer the layout sized is exactly filled.
pub fn draw_footer(f: &mut Frame, view: &FooterView<'_>, area: Rect) {
    let width = area.width as usize;
    let lines: Vec<Line> = view
        .rows
        .iter()
        .map(|row| footer_line(row, view, width))
        .collect();
    f.render_widget(Paragraph::new(lines), area);
}

/// A prominent progress popup that leaves keyboard navigation available.
fn draw_loading_content(f: &mut Frame, view: &crate::view::LoadingView, area: Rect) {
    let popup = crate::layout::loading_popup(area);
    let theme = view.theme;
    let (title, label, progress) = match view.task {
        crate::view::LoadingTask::FileDiff => (
            " File Diff ",
            "Loading file diff…",
            format!("{}s elapsed", view.seconds),
        ),
        crate::view::LoadingTask::DirectoryTree { count } => (
            " Directory Tree ",
            "Scanning directory trees…",
            format!("{count} items scanned · {}s elapsed", view.seconds),
        ),
    };
    f.render_widget(ClearOverlay, popup);
    let padding = if popup.height >= 7 && popup.width >= 30 {
        1
    } else {
        0
    };
    let block = Block::bordered()
        .border_type(BorderType::Double)
        .border_style(Style::default().fg(theme.accent).bold())
        .style(theme.base_style())
        .title(title)
        .title_bottom(Line::from(format!(" {} ", view.hint)).centered())
        .padding(Padding::uniform(padding));
    let inner = block.inner(popup);
    f.render_widget(block, popup);
    let lines = vec![
        Line::from(Span::styled(
            format!("{} {label}", spinner_char(view.spinner_frame)),
            Style::default().fg(theme.emphasis).bold(),
        )),
        Line::default(),
        Line::from(Span::styled(progress, Style::default().fg(theme.fg))),
    ];
    f.render_widget(
        Paragraph::new(lines).centered().wrap(Wrap { trim: true }),
        inner,
    );
}

/// One footer row as a line `width` columns wide.
fn footer_line<'a>(row: &FooterRow<'a>, view: &FooterView<'a>, width: usize) -> Line<'a> {
    let theme = view.theme;
    match row {
        FooterRow::Toast { message, is_error } => {
            let (icon, color) = if *is_error {
                ("✗ ", theme.error)
            } else {
                ("✓ ", theme.success)
            };
            Line::from(Span::styled(
                crate::fit::truncate_to_width(&format!("{icon}{message}"), width),
                Style::default().fg(color).bold(),
            ))
        }
        FooterRow::Detail(row) => detail_line(*row, width, theme),
        FooterRow::FilterInput { input, diffs_only } => {
            filter_input_line(input, *diffs_only, width, theme)
        }
        FooterRow::Filter {
            pattern,
            diffs_only,
        } => {
            // `Esc`/`Backspace` clear the committed filter directly in the adapter and
            // stay literal; `/` re-opens it and names the Filter command's real key.
            let edit_hint = match view.keymap.key_phrase(crate::commands::Command::Filter) {
                Some(key) => format!("  ({key}:edit, Esc/Backspace:clear)"),
                None => "  (Esc/Backspace:clear)".to_string(),
            };
            let mut spans = vec![
                Span::styled(" Filter: ", Style::default().fg(theme.warn).bold()),
                Span::raw(*pattern),
                Span::styled(edit_hint, Style::default().fg(theme.dim)),
            ];
            if *diffs_only {
                spans.push(Span::styled(
                    "  [diffs only]",
                    Style::default().fg(theme.accent),
                ));
            }
            Line::from(spans)
        }
        FooterRow::Summary(summary) => Line::from(Span::styled(
            format_tree_summary(*summary, width),
            Style::default().fg(theme.muted),
        )),
        FooterRow::Staged { can_undo } => {
            use crate::commands::Command;
            let mut items = vec![(Command::SaveStaged, "save")];
            if *can_undo {
                items.push((Command::UndoStaged, "undo"));
            }
            items.push((Command::Back, "back"));
            Line::from(hinted_items(view.keymap, &items, theme.warn))
        }
        FooterRow::LoadingFileDiff {
            seconds,
            spinner_frame,
        } => Line::from(Span::styled(
            format!(
                " {} Loading file diff… ({seconds}s) · {} Back",
                spinner_char(*spinner_frame),
                view.keymap.hint(crate::commands::Command::Back)
            ),
            Style::default().fg(theme.dim),
        )),
        FooterRow::Scanning {
            count,
            spinner_frame,
        } => {
            let spinner = spinner_char(*spinner_frame);
            let progress = if *count > 0 {
                format!(" {spinner} Scanning in progress ({count} items)... Please wait.")
            } else {
                format!(" {spinner} Scanning in progress... Please wait.")
            };
            Line::from(Span::styled(
                progress,
                Style::default().fg(theme.warn).bold(),
            ))
        }
        FooterRow::Palette {
            change_keys,
            right_click,
        } => {
            use crate::commands::Command;
            let mut spans = Vec::new();
            if *change_keys {
                spans.extend(hinted_items(
                    view.keymap,
                    &[
                        (Command::NextChange, "Next"),
                        (Command::PrevChange, "Prev"),
                        (Command::StageRightToLeft, "Hunk←"),
                        (Command::StageLeftToRight, "Hunk→"),
                    ],
                    theme.accent,
                ));
                if !spans.is_empty() {
                    spans.push(Span::raw("  ·  "));
                }
            }
            spans.extend([
                Span::styled(" ; ", Style::default().fg(theme.accent).bold()),
                Span::raw("or"),
                Span::styled(" Ctrl+p ", Style::default().fg(theme.accent).bold()),
                Span::raw(if *right_click {
                    "Command Palette  ·  right-click anywhere"
                } else {
                    "Command Palette"
                }),
            ]);
            Line::from(spans)
        }
        FooterRow::Update { version } => Line::from(Span::styled(
            crate::upgrade::update_hint(version, view.install_method),
            Style::default().fg(theme.warn).bold(),
        )),
    }
}

/// `(command, label)` hints, each keyed from the keymap; a command with no
/// key drops out rather than showing a stale or empty key cell (Issue #339).
fn hinted_items(
    keymap: &crate::keymap::Keymap,
    items: &[(crate::commands::Command, &'static str)],
    color: Color,
) -> Vec<Span<'static>> {
    let bound: Vec<(String, &'static str)> = items
        .iter()
        .filter_map(|(command, label)| keymap.key_phrase(*command).map(|key| (key, *label)))
        .collect();
    let mut spans = Vec::new();
    for (i, (key, label)) in bound.iter().enumerate() {
        spans.push(Span::styled(
            format!(" {key} "),
            Style::default().fg(color).bold(),
        ));
        let sep = if i + 1 < bound.len() { "  ·  " } else { "" };
        spans.push(Span::raw(format!("{label}{sep}")));
    }
    spans
}

/// The selected row's detail: the left side's at the left edge, the right
/// side's at the right edge, each cut to fit when they cannot both.
fn detail_line(row: TreeRowView<'_>, width: usize, theme: Theme) -> Line<'static> {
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
fn filter_input_line(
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

/// Paint the inline File Diff panel below the Directory Tree panes: a
/// bordered box with a placeholder, an unsupported-file message, or the same
/// diff content full-screen File Diff paints, windowed to the panel's own
/// height (ADR-0008).
fn draw_inline_panel(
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

    let max_visible = view.visible_height;
    let (_, pane_inner) = layout.pane_text_size();
    let left_gutter = crate::diff_view::paint::diff_gutter(view.left_line_count, pane_inner);
    let right_gutter = crate::diff_view::paint::diff_gutter(view.right_line_count, pane_inner);
    // The width `FileDiffState` took from `view::prepare_frame` — wrap and
    // h-scroll must not recompute a second one from `layout` (ADR-0002). The
    // active hunk arrives resolved at that same width.
    let content_width = view.content_width;

    let Some(info) = view.info else {
        return;
    };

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
        let left_marker = crate::diff_view::paint::diff_marker_for_side(diff_row, Side::Left);
        let right_marker = crate::diff_view::paint::diff_marker_for_side(diff_row, Side::Right);

        let replacement = crate::diff_view::paint::is_replacement_pair(left_line, right_line);
        let left_mask = replacement
            .then(|| {
                left_text.zip(right_text).map(|(left, right)| {
                    crate::diff_view::paint::intraline_change_mask(left, right, Side::Left)
                })
            })
            .flatten();
        let right_mask = replacement
            .then(|| {
                left_text.zip(right_text).map(|(left, right)| {
                    crate::diff_view::paint::intraline_change_mask(right, left, Side::Right)
                })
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
            left_cell.gutter = crate::diff_view::paint::format_diff_gutter(
                left_gutter,
                diff_row.left_source,
                left_marker,
                continuation,
            );
            left_cell.highlight = highlight;
            left_physical.push(left_cell);

            let mut right_cell = right_chunk.get(i).cloned().unwrap_or(DiffDisplayCell {
                gutter: String::new(),
                text: String::new(),
                tag: right_tag,
                intraline_mask: None,
                highlight,
            });
            right_cell.gutter = crate::diff_view::paint::format_diff_gutter(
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

    let left_lines: Vec<Line> = left_physical
        .into_iter()
        .skip(view.skip)
        .take(max_visible)
        .map(|cell| line_from_diff_cell(&cell, theme))
        .collect();

    let right_lines: Vec<Line> = right_physical
        .into_iter()
        .skip(view.skip)
        .take(max_visible)
        .map(|cell| line_from_diff_cell(&cell, theme))
        .collect();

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

/// Render the Help screen.
///
/// Shell: top bar + footer. Body paints through [`draw_help_content`].
fn draw_help_screen(f: &mut Frame, top_bar: &TopBarView, view: &crate::view::HelpScreenView<'_>) {
    let layout = help_layout(view.footer.height(), f.area());
    draw_top_bar_content(f, top_bar, layout.top_bar);
    draw_help_content(f, &view.content, layout.body);
    draw_footer(f, &view.footer, layout.footer);
}

/// Paint the Help body (topic index list or scrolled topic text + close button).
pub fn draw_help_content(f: &mut Frame, view: &HelpView<'_>, body_area: Rect) {
    let theme = view.theme;
    // Both titles' "Esc back" names the Back command's real key, dropping the
    // segment entirely when it has none (Issue #339).
    let back_suffix = view
        .keymap
        .key_phrase(crate::commands::Command::Back)
        .map(|key| format!(" · {key} back"))
        .unwrap_or_default();
    if view.index_open {
        let title = format!(
            "Help — pick a topic ({} / j/k Enter{back_suffix})",
            crate::help::topic_keys()
        );
        f.render_widget(
            Block::default().title(title).borders(Borders::ALL),
            body_area,
        );
        let topics = HelpTopicView::all();
        let layout = crate::layout::help_body_layout(view, body_area);
        for (area, index) in layout.visible() {
            let line = Line::from(format!("  {}  {}", index + 1, topics[index].title()));
            let line = if index == view.index_sel {
                line.style(
                    Style::default()
                        .bg(theme.selection_bg)
                        .fg(theme.selection_fg),
                )
            } else {
                line
            };
            f.render_widget(line, area);
        }
    } else {
        let title = format!(
            "Help · {} — Tab topics · j/k scroll{back_suffix}",
            view.topic.title()
        );
        f.render_widget(
            Block::default().title(title).borders(Borders::ALL),
            body_area,
        );
        let layout = crate::layout::help_body_layout(view, body_area);
        for (area, index) in layout.visible() {
            let painted = match &view.lines[index] {
                crate::help::HelpLine::Text(text) => Line::from(text.clone()),
                crate::help::HelpLine::Link(url) => Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        url.clone(),
                        Style::default()
                            .fg(theme.fg)
                            .add_modifier(Modifier::UNDERLINED),
                    ),
                ]),
            };
            f.render_widget(painted, area);
        }
    }

    draw_close_button(f, body_area);
}

/// Contextual title for the Config block, displaying row-specific control hints.
///
/// On narrow terminals, drops lower-priority hints as whole units while reserving space
/// for the close button.
pub fn config_title(
    control: Option<crate::view::ConfigControl>,
    available_width: usize,
    back_key: Option<&str>,
) -> String {
    // Every tier below "Esc back" (Back's key) trims that segment first; when
    // Back has no key at all, only the tiers without it are offered
    // (Issue #339).
    let action = match control {
        Some(crate::view::ConfigControl::Select) => Some("j/k move · Enter/Space select"),
        Some(crate::view::ConfigControl::Toggle) => Some("j/k move · Enter/Space toggle"),
        Some(crate::view::ConfigControl::Adjust) => Some("j/k move · h/l adjust"),
        _ => None,
    };
    let short_action = match control {
        Some(crate::view::ConfigControl::Select) => Some("Enter/Space select"),
        Some(crate::view::ConfigControl::Toggle) => Some("Enter/Space toggle"),
        Some(crate::view::ConfigControl::Adjust) => Some("h/l adjust"),
        _ => None,
    };

    let hints: Vec<String> = if let (Some(action), Some(short_action)) = (action, short_action) {
        match back_key {
            Some(key) => vec![
                format!("{action} · {key} back"),
                format!("{short_action} · {key} back"),
                short_action.to_string(),
            ],
            None => vec![action.to_string(), short_action.to_string()],
        }
    } else if control == Some(crate::view::ConfigControl::Unavailable) {
        vec!["Not Found — install or choose another tool".to_string()]
    } else {
        Vec::new()
    };

    for hint in &hints {
        let candidate = format!(" Config — {hint} ");
        if crate::wrap::display_width(&candidate) <= available_width {
            return candidate;
        }
    }

    if crate::wrap::display_width(" Config ") <= available_width {
        " Config ".to_string()
    } else if crate::wrap::display_width("Config") <= available_width {
        "Config".to_string()
    } else {
        String::new()
    }
}

/// Render the Config screen.
///
/// Shell: top bar, footer. List paints through
/// [`draw_config_content`].
fn draw_config_screen(
    f: &mut Frame,
    top_bar: &TopBarView,
    screen: &crate::view::ConfigScreenView<'_>,
) {
    let layout = config_layout(screen.footer.height(), f.area());
    draw_top_bar_content(f, top_bar, layout.top_bar);
    draw_config_content(f, &screen.content, layout.body);
    draw_footer(f, &screen.footer, layout.footer);
    if let Some(editor) = &screen.exclusion_editor {
        let layout = exclusion_editor_layout(editor.draft.len(), f.area());
        draw_exclusion_editor(f, editor, &layout);
    }
}

/// Paint the Config list + close button (no top bar / footer).
///
/// Which row sits on which line comes from `list`, the same placement mouse
/// hit testing reads.
pub fn draw_config_content(f: &mut Frame, view: &ConfigView, body_area: Rect) {
    let list = crate::layout::config_list_layout(view, body_area);
    let theme = view.theme;
    let available_width = body_area.width.saturating_sub(6) as usize;
    let selected_control = view.rows.get(view.selected_idx).map(|row| row.control);
    let title = config_title(selected_control, available_width, view.back_key.as_deref());
    f.render_widget(
        Block::default().title(title).borders(Borders::ALL),
        body_area,
    );

    for (area, line) in list.visible() {
        let Some(row) = view.rows.get(line.row) else {
            continue;
        };
        let style = if line.row == view.selected_idx {
            Style::default()
                .bg(theme.selection_bg)
                .fg(theme.selection_fg)
        } else {
            Style::default()
        };
        let painted = match &row.view {
            crate::view::ConfigRowView::Header(label) => {
                Line::from(Span::styled(*label, Style::default().fg(theme.warn).bold()))
            }
            crate::view::ConfigRowView::Choice {
                label,
                selected,
                available,
            } => {
                let marker = if *selected {
                    "[x] "
                } else if *available {
                    "[ ] "
                } else {
                    "[-] "
                };
                let choice_style = if *available || line.row == view.selected_idx {
                    style
                } else {
                    Style::default().fg(theme.muted)
                };
                Line::from(format!("  {marker}{label}")).style(choice_style)
            }
            crate::view::ConfigRowView::Toggle {
                label,
                enabled,
                note,
            } => {
                let marker = if *enabled { "[x] " } else { "[ ] " };
                let note = note.as_deref().unwrap_or_default();
                Line::from(format!("  {marker}{label}{note}")).style(style)
            }
            crate::view::ConfigRowView::Value(label) => Line::from(label.clone()).style(style),
            crate::view::ConfigRowView::MutedLines(_) => {
                Line::from(line.chunk.clone().unwrap_or_default())
                    .style(Style::default().fg(theme.muted))
            }
        };
        f.render_widget(painted, area);
    }
    draw_close_button(f, body_area);
}

use crate::layout::{exclusion_editor_layout, ExclusionEditorLayout};

fn exclusion_editor_hint(editing: bool, theme: Theme) -> Line<'static> {
    let key = |label: &'static str| Span::styled(label, Style::default().fg(theme.accent).bold());
    let sep = || Span::raw("  ·  ");
    if editing {
        return Line::from(vec![
            key("⏎"),
            Span::raw("  confirm"),
            sep(),
            key("Esc"),
            Span::raw("  abort"),
        ]);
    }
    Line::from(vec![
        key("a"),
        Span::raw(" +"),
        sep(),
        key("⏎"),
        Span::raw(" ✎"),
        sep(),
        key("d"),
        Span::raw(" −"),
        sep(),
        key("r"),
        Span::raw(" ↺"),
        sep(),
        key("J/K"),
        Span::raw(" ↕"),
        sep(),
        key("^s"),
        Span::raw(" ✓"),
        sep(),
        key("Esc"),
    ])
}

fn draw_exclusion_editor(
    f: &mut Frame,
    editor: &ExclusionEditorView<'_>,
    layout: &ExclusionEditorLayout,
) {
    let theme = editor.theme;
    f.render_widget(ClearOverlay, layout.popup);
    let block = Block::default()
        .title(" Global exclusions ")
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.accent));
    f.render_widget(block, layout.popup);
    f.render_widget(
        Paragraph::new(exclusion_editor_hint(editor.editing, theme)),
        layout.hint,
    );

    let budget = layout.list.width as usize;
    let mut lines = Vec::new();
    if editor.draft.is_empty() {
        lines.push(Line::from(
            "  (empty: built-in defaults are disabled when applied)",
        ));
    } else {
        let visible = layout.visible_rows();
        let start = editor
            .scroll_offset
            .min(editor.draft.len().saturating_sub(1));
        for (idx, pattern) in editor.draft.iter().enumerate().skip(start).take(visible) {
            let selected = idx == editor.selected_idx;
            let prefix = if selected { "> " } else { "  " };
            if editor.editing && selected {
                let mut spans = vec![Span::raw(prefix.to_string())];
                spans.extend(text_input_spans(
                    editor.input,
                    Style::default().fg(theme.selection_fg),
                ));
                lines.push(
                    Line::from(spans).style(
                        Style::default()
                            .bg(theme.selection_bg)
                            .fg(theme.selection_fg)
                            .bold(),
                    ),
                );
            } else {
                lines.push(Line::from(Span::styled(
                    crate::fit::truncate_to_width(&format!("{prefix}{pattern}"), budget),
                    if selected {
                        Style::default().fg(theme.accent).bold()
                    } else {
                        Style::default()
                    },
                )));
            }
        }
    }
    f.render_widget(Paragraph::new(lines), layout.list);
}

/// Paint the `[x]` close button in the top-right of `area`, where
/// `layout::close_button_rect` puts it.
pub fn draw_close_button(f: &mut Frame, area: Rect) {
    if let Some(button_area) = close_button_rect(area) {
        f.render_widget(Paragraph::new(Span::raw("[x]")), button_area);
    }
}

#[cfg(test)]
use crate::layout::PALETTE_MAX_WIDTH;

#[cfg(test)]
use crate::commands::CommandEntry;

/// Shown in place of the list when the query matches nothing. Non-selectable.
pub const PALETTE_NO_MATCH: &str = "No matching commands";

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

/// Render the palette popup.
///
/// Shell: refresh the item list and sync the viewport against the laid-out list
/// height (both mut). Content paints through [`draw_palette_content`].
/// Paint the palette popup inside `frame_area` (computes its own geometry).
pub fn draw_palette_content(f: &mut Frame, view: &PaletteView<'_>, frame_area: Rect) {
    let theme = view.theme;
    let layout = palette_layout(view.items.len(), frame_area);
    f.render_widget(ClearOverlay, layout.popup);

    let block = Block::default()
        .title(Span::styled(" Command Palette ", Style::default().bold()))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.warn));
    f.render_widget(block, layout.popup);

    f.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(" Search: ", Style::default().fg(theme.accent)),
            Span::raw(view.query),
            Span::styled("█", Style::default().fg(theme.emphasis)),
        ])),
        layout.query,
    );
    f.render_widget(
        Paragraph::new(Line::from(Span::styled(
            "─".repeat(layout.separator.width as usize),
            Style::default().fg(theme.dim),
        ))),
        layout.separator,
    );

    if view.items.is_empty() {
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                format!("  {}", PALETTE_NO_MATCH),
                Style::default().fg(theme.dim),
            ))),
            layout.list,
        );
        draw_close_button(f, layout.popup);
        return;
    }

    // Two columns of chrome ("  ") plus the key column and its gap.
    let key_width = 10usize;
    let text_budget = (layout.list.width as usize).saturating_sub(key_width + 4);
    let mut list_items = Vec::new();
    for (i, action) in view
        .items
        .iter()
        .enumerate()
        .skip(view.scroll_offset)
        .take(layout.visible_rows())
    {
        let label = match &action.disabled_reason {
            Some(reason) => format!("{} — {}", action.label, reason),
            None => action.label.clone(),
        };
        let display_text = format!(
            "  {:<key_width$}  {}",
            crate::fit::truncate_to_width(&action.key, key_width),
            crate::fit::truncate_to_width(&label, text_budget),
            key_width = key_width,
        );
        let mut style = if i == view.selected_idx {
            Style::default().bg(theme.info).fg(theme.selection_fg)
        } else {
            Style::default()
        };
        if !action.enabled() {
            style = style.fg(theme.dim);
        }
        list_items.push(ListItem::new(display_text).style(style));
    }
    f.render_widget(List::new(list_items), layout.list);
    draw_close_button(f, layout.popup);
}

/// Paint the confirm popup (no full `App` required).
///
/// Sizes itself to the body and clamps to the terminal, and wraps every body
/// line, so a long path or a three-button dialog stays readable at narrow
/// widths (Issue #235).
pub fn draw_confirm_content(f: &mut Frame, view: &ConfirmView<'_>, frame_area: Rect) {
    let theme = view.theme;
    let layout = confirm_layout(view, frame_area);
    let body: Vec<Line> = layout
        .rows
        .iter()
        .map(|row| match row {
            ConfirmRow::Headline(text) => {
                Line::from(Span::styled(text.clone(), Style::default().bold()))
            }
            ConfirmRow::Text(text) => Line::from(Span::raw(text.clone())),
            ConfirmRow::Blank => Line::from(""),
            ConfirmRow::Choices(range) => confirm_chip_line(&view.choices, range.clone(), theme),
        })
        .collect();
    f.render_widget(ClearOverlay, layout.popup);

    let block = Block::default()
        .title(format!(" {} ", view.title))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(theme.warn))
        .padding(Padding::symmetric(CONFIRM_PAD_X, CONFIRM_PAD_Y));

    f.render_widget(
        Paragraph::new(body)
            .block(block)
            .style(Style::default().fg(theme.fg)),
        layout.popup,
    );
    draw_close_button(f, layout.popup);
}

/// The choice chips, one [`Line`] per row `layout::confirm_choice_rows` groups
/// them into.
#[cfg(test)]
fn confirm_button_rows(
    choices: &[crate::view::ConfirmChoiceView<'_>],
    inner_width: usize,
    theme: Theme,
) -> Vec<Line<'static>> {
    crate::layout::confirm_choice_rows(choices, inner_width)
        .into_iter()
        .map(|range| confirm_chip_line(choices, range, theme))
        .collect()
}

/// One row of choice chips, centered. The first choice is what Enter picks, so
/// it carries the default's emphasis rather than leaving the default invisible.
fn confirm_chip_line(
    choices: &[crate::view::ConfirmChoiceView<'_>],
    range: std::ops::Range<usize>,
    theme: Theme,
) -> Line<'static> {
    let mut spans = Vec::new();
    let start = range.start;
    for i in range {
        if i > start {
            spans.push(Span::raw(" ".repeat(CONFIRM_BUTTON_GAP)));
        }
        let style = if i == 0 {
            Style::default()
                .bg(theme.accent)
                .fg(theme.selection_fg)
                .bold()
        } else {
            Style::default().fg(theme.accent).bold()
        };
        spans.push(Span::styled(confirm_chip_text(&choices[i]), style));
    }
    Line::from(spans).alignment(Alignment::Center)
}

/// Clears an overlay's bounding area, padding any double-width character that
/// straddles the left boundary with a space and cleaning up any orphaned continuation
/// cell on the right boundary so overlay panel borders are not eaten (Issue #244).
pub struct ClearOverlay;

impl Widget for ClearOverlay {
    fn render(self, area: Rect, buf: &mut Buffer) {
        clear_overlay(buf, area);
    }
}

/// Clear `area` on `buf`, padding wide characters straddling its boundaries.
pub fn clear_overlay(buf: &mut Buffer, area: Rect) {
    let buf_area = *buf.area();
    let area = area.intersection(buf_area);
    if area.is_empty() {
        return;
    }

    // If there is a column immediately to the left of the overlay area,
    // check if any cell on that column contains a double-width character that
    // spans into the overlay's first column (`area.left()`).
    // If so, replace that cell's symbol with a space so it does not bleed into the overlay.
    if area.left() > buf_area.left() {
        let left_col = area.left() - 1;
        for y in area.top()..area.bottom() {
            if let Some(cell) = buf.cell_mut((left_col, y)) {
                if UnicodeWidthStr::width(cell.symbol()) > 1 {
                    cell.set_symbol(" ");
                }
            }
        }
    }

    // If there is a column immediately to the right of the overlay area,
    // check if any cell on that column was a continuation cell (`""`) of a wide
    // character from `area.right() - 1` that is now being cleared.
    // If so, reset it to a space so it does not remain an orphaned zero-width cell.
    if area.right() < buf_area.right() {
        let right_col = area.right();
        for y in area.top()..area.bottom() {
            if let Some(cell) = buf.cell_mut((right_col, y)) {
                if cell.symbol().is_empty() {
                    cell.set_symbol(" ");
                }
            }
        }
    }

    // Clear all cells within the overlay area.
    for x in area.left()..area.right() {
        for y in area.top()..area.bottom() {
            buf[(x, y)].reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, FlatRow, ViewMode};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

    #[test]
    fn directory_scan_shows_centered_progress_until_it_finishes() {
        for (width, height) in [(100, 24), (40, 12)] {
            let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
            let scan = app.scan_mut().begin();
            app.apply_scan_progress(scan, 42);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            crate::view::prepare_frame(&mut app, Rect::new(0, 0, width, height));
            terminal
                .draw(|f| draw(f, &crate::view::assemble(&app)))
                .unwrap();
            let center: String = (height / 2 - 2..height / 2 + 2)
                .flat_map(|y| (0..width).map(move |x| (x, y)))
                .map(|at| terminal.backend().buffer()[at].symbol())
                .collect();
            assert!(center.contains("Scanning directory trees"));
            assert!(center.contains("42 items scanned"));
            assert!(center.contains("s elapsed"));
            assert!(center.contains("⠋ Scanning"));
            app.scan_mut().tick();
            app.apply_scan_progress(scan, 43);
            terminal
                .draw(|f| draw(f, &crate::view::assemble(&app)))
                .unwrap();
            let frame: String = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(frame.contains("⠙ Scanning directory trees"));
            assert!(frame.contains("43 items scanned"));
            app.apply_scan_result(scan, crate::test_support::dir_node("root"));
            crate::view::prepare_frame(&mut app, Rect::new(0, 0, width, height));
            terminal
                .draw(|f| draw(f, &crate::view::assemble(&app)))
                .unwrap();
            let screen: String = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(
                !screen.contains("Scanning directory trees"),
                "completed work must close its popup"
            );
        }
    }

    /// The focused tree pane's border carries `border_focus` and the other
    /// `dim`, in both themes, and the two swap with the focus. The colour
    /// bytes crossterm emits for them are checked in a real terminal by
    /// `scripts/terminal-check.ts`.
    #[test]
    fn focused_tree_pane_border_is_green_and_swaps_with_focus() {
        use crate::theme::{Theme, ThemeChoice};

        fn corner_colours(terminal: &Terminal<TestBackend>) -> (Color, Color) {
            let buffer = terminal.backend().buffer();
            let width = buffer.area.width;
            let y = (0..buffer.area.height)
                .find(|&y| {
                    let row: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
                    row.contains("[1]") && row.contains("[2]")
                })
                .expect("a row carries the pane titles");
            let corners: Vec<Color> = (0..width)
                .map(|x| &buffer[(x, y)])
                .filter(|cell| matches!(cell.symbol(), "┌" | "╭"))
                .map(|cell| cell.fg)
                .collect();
            assert_eq!(corners.len(), 2, "two tree panes on the title row");
            (corners[0], corners[1])
        }

        for (choice, theme) in [
            (ThemeChoice::Dark, Theme::DARK),
            (ThemeChoice::Light, Theme::LIGHT),
        ] {
            let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
            app.set_theme(choice);
            let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();

            app.focus_left_pane();
            draw_frame(&mut terminal, &mut app);
            assert_eq!(
                corner_colours(&terminal),
                (theme.border_focus, theme.dim),
                "{choice:?}: left focused"
            );

            app.focus_right_pane();
            draw_frame(&mut terminal, &mut app);
            assert_eq!(
                corner_colours(&terminal),
                (theme.dim, theme.border_focus),
                "{choice:?}: right focused"
            );
        }
    }

    /// How long one File Diff frame takes on a large diff: 100k rows, every
    /// tenth a changed pair, wrapped. Not a gate — run it by name with
    /// `--ignored --nocapture` and compare the printed time across changes.
    #[test]
    #[ignore = "timing, not a check; run by name"]
    fn file_diff_frame_time_on_a_large_diff() {
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        let line = |tag, text: String| Some(DiffLine { tag, text });
        let rows: Vec<DiffRow> = (0..100_000)
            .map(|i| {
                let text = format!("{i:06} {}", "lorem ipsum dolor sit amet ".repeat(5));
                if i % 10 == 0 {
                    DiffRow::from((
                        line(ChangeTag::Delete, text.clone()),
                        line(ChangeTag::Insert, text.replace("dolor", "DOLOR")),
                    ))
                } else {
                    DiffRow::from((
                        line(ChangeTag::Equal, text.clone()),
                        line(ChangeTag::Equal, text),
                    ))
                }
            })
            .collect();
        let mut terminal = Terminal::new(TestBackend::new(200, 50)).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        let file = Some(crate::diff::FileInfo {
            is_dir: false,
            size: 1,
            modified: std::time::SystemTime::UNIX_EPOCH,
        });
        app.directory_tree_mut().push_flat_row(FlatRow {
            name: "big.txt".to_string(),
            relative_path: PathBuf::from("big.txt"),
            left: file.clone(),
            right: file,
            ..Default::default()
        });
        app.apply_filter();
        app.set_view_mode(ViewMode::FileDiff);
        app.diff_mut().set_rows(rows);
        app.diff_mut().set_wrap(true);
        draw_frame(&mut terminal, &mut app);
        let painted = format!("{:?}", terminal.backend().buffer());
        assert!(painted.contains("000000"), "the panes are painted");

        let frames = 20;
        let start = std::time::Instant::now();
        for _ in 0..frames {
            draw_frame(&mut terminal, &mut app);
        }
        println!("File Diff frame: {:?}", start.elapsed() / frames);
    }

    /// Render one frame the way the event loop does: sync the viewport for the
    /// current terminal size first, then draw. Drawing without the sync would
    /// render against stale (on the first frame, zero-sized) geometry.
    fn draw_frame(terminal: &mut Terminal<TestBackend>, app: &mut App) {
        crate::view::prepare_frame(app, terminal.size().unwrap().into());
        let screen = crate::view::assemble(app);
        terminal.draw(|f| draw(f, &screen)).unwrap();
    }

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

    fn config_row(
        view: crate::view::ConfigRowView,
        control: crate::view::ConfigControl,
    ) -> crate::view::ConfigRow {
        crate::view::ConfigRow { view, control }
    }

    fn project_choices(
        choices: &[crate::app::ConfirmChoice],
    ) -> Vec<crate::view::ConfirmChoiceView<'_>> {
        choices
            .iter()
            .map(|choice| crate::view::ConfirmChoiceView {
                key: choice.key,
                label: &choice.label,
            })
            .collect()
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

    /// Render `app` at 100×24 and return the screen's text.
    fn frame_text(app: &mut App) -> String {
        let mut terminal = Terminal::new(TestBackend::new(100, 24)).unwrap();
        draw_frame(&mut terminal, app);
        format!("{:?}", terminal.backend().buffer())
    }

    /// A Directory Tree with every footer row on shows every one of them:
    /// a committed filter's row must not push the last one off the screen.
    #[test]
    fn every_directory_tree_footer_row_is_painted() {
        let info = Some(crate::diff::FileInfo {
            is_dir: false,
            size: 1,
            modified: std::time::SystemTime::UNIX_EPOCH,
        });
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_root_node(crate::diff::AlignedNode {
            children: vec![crate::diff::AlignedNode {
                name: "a.txt".into(),
                relative_path: PathBuf::from("a.txt"),
                left: info.clone(),
                right: info,
                state: crate::diff::DiffState::DifferentSameTime,
                ..Default::default()
            }],
            ..Default::default()
        });
        app.directory_tree_mut().set_pattern("a");
        app.apply_filter();
        app.set_status("toast text", false);
        app.set_update_available(Some("9.9.9".to_string()));

        let text = frame_text(&mut app);

        for row in [
            "toast text",
            "Filter: a",
            "1 differ",
            "Command Palette",
            "v9.9.9 available",
        ] {
            assert!(text.contains(row), "missing {row:?}: {text}");
        }
    }

    /// A File Diff with every footer row on shows every one of them: the
    /// staged-changes row must not push the last one off the screen.
    #[test]
    fn every_file_diff_footer_row_is_painted() {
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_view_mode(ViewMode::FileDiff);
        let load = |text: &str| crate::text::LoadedText {
            text: text.to_string(),
            sha256: None,
            line_ending: None,
        };
        app.diff_mut()
            .load(crate::side::Pair::new(load("a\n"), load("b\n")));
        app.diff_mut().stage_left_for_test("b\n", "a\n");
        app.set_status("toast text", false);
        app.set_update_available(Some("9.9.9".to_string()));

        let text = frame_text(&mut app);

        for row in ["toast text", "save", "Command Palette", "v9.9.9 available"] {
            assert!(text.contains(row), "missing {row:?}: {text}");
        }
    }

    /// Config and Help show a toast too: one raised on either screen, such
    /// as a setting that could not be saved, is seen where it happened.
    #[test]
    fn config_and_help_show_the_toast() {
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.open_config();
        app.set_status("toast text", true);
        let text = frame_text(&mut app);
        assert!(text.contains("toast text"), "{text}");
        assert!(text.contains("Command Palette"), "{text}");

        app.close_config();
        app.open_help();
        let text = frame_text(&mut app);
        assert!(text.contains("toast text"), "{text}");
        assert!(text.contains("Command Palette"), "{text}");
    }

    #[test]
    fn test_ui_drawing() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));

        draw_frame(&mut terminal, &mut app);

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        println!("Buffer output:\n{:?}", buffer);

        assert!(
            buffer_string.contains("[1]") && buffer_string.contains("/left"),
            "Left pane title should show [1] before the path"
        );
        assert!(
            buffer_string.contains("[2]") && buffer_string.contains("/right"),
            "Right pane title should show [2] before the path"
        );
        // The State column title was removed; verify indicator symbols render
        assert!(
            !buffer_string.contains("\"State\""),
            "State column title should be removed"
        );
    }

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

    #[test]
    fn test_draw_tree_marks_rows_without_emoji() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        let dir = |is_dir| {
            Some(crate::diff::FileInfo {
                is_dir,
                size: 0,
                modified: std::time::SystemTime::UNIX_EPOCH,
            })
        };
        app.directory_tree_mut().set_flat_rows(vec![
            crate::app::FlatRow {
                relative_path: PathBuf::from("sub"),
                name: "sub".to_string(),
                state: crate::diff::DiffState::DifferentSameTime,
                left: dir(true),
                right: dir(true),
                is_expanded: true,
                ..Default::default()
            },
            crate::app::FlatRow {
                depth: 1,
                relative_path: PathBuf::from("sub/only.txt"),
                name: "only.txt".to_string(),
                state: crate::diff::DiffState::LeftOnly,
                left: dir(false),
                ..Default::default()
            },
            crate::app::FlatRow {
                relative_path: PathBuf::from("clash"),
                name: "clash".to_string(),
                state: crate::diff::DiffState::TypeConflict,
                left: dir(true),
                right: dir(false),
                ..Default::default()
            },
        ]);
        app.apply_filter();

        draw_frame(&mut terminal, &mut app);
        let buffer_string = format!("{:?}", terminal.backend().buffer());

        assert!(
            buffer_string.contains("\u{25be} sub/"),
            "an expanded directory renders its disclosure marker and trailing separator"
        );
        assert!(
            buffer_string.contains("\u{25b8} clash/"),
            "a collapsed directory renders the collapsed marker, per side"
        );
        for emoji in [
            "\u{1f4c1}",
            "\u{1f4c4}",
            "\u{2b05}",
            "\u{27a1}",
            "\u{1f4a5}",
        ] {
            assert!(
                !buffer_string.contains(emoji),
                "the tree must not render emoji: {emoji}"
            );
        }
    }

    #[test]
    fn test_draw_help_topic_body_shows_title_and_bindings() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_view_mode(ViewMode::Help);
        app.help_mut()
            .select_topic(crate::app::HelpTopic::DirectoryTree);

        draw_frame(&mut terminal, &mut app);

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("Help · Directory Tree — Tab topics · j/k scroll · Esc back"),
            "Help topic-body header should show the topic title and operation hints"
        );
    }

    /// Content seam: top bar from a hand-built [`TopBarView`] (no full `App`).
    #[test]
    fn test_draw_top_bar_content_without_full_app() {
        let backend = TestBackend::new(80, 3);
        let mut terminal = Terminal::new(backend).unwrap();
        let view = TopBarView {
            screen: ScreenKind::DirectoryTree,
            precise_mode: true,
            diff_show_full: false,
            diff_wrap: false,
            scan_in_progress: false,
            scan_progress_count: 0,
            spinner_frame: 0,
            theme: Theme::DARK,
            config_key: Some("C".to_string()),
            help_key: Some("?".to_string()),
        };
        let area = Rect::new(0, 0, 80, 1);

        terminal
            .draw(|f| draw_top_bar_content(f, &view, area))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Directory Tree") && buffer_string.contains("Precise"),
            "top bar content should show precise tree title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("Config") || buffer_string.contains("Help"),
            "top bar content should show Config/Help hints: {buffer_string}"
        );
    }

    /// The Config link renders "Config (x)" — not the default "(C)onfig" embed
    /// — when the keymap moves Config off `C`, and the click region matches
    /// that rendered text exactly (Issue #339).
    #[test]
    fn top_bar_config_link_reflects_a_remapped_keymap() {
        let backend = TestBackend::new(80, 3);
        let mut terminal = Terminal::new(backend).unwrap();
        let view = TopBarView {
            screen: ScreenKind::DirectoryTree,
            precise_mode: false,
            diff_show_full: false,
            diff_wrap: false,
            scan_in_progress: false,
            scan_progress_count: 0,
            spinner_frame: 0,
            theme: Theme::DARK,
            config_key: Some("x".to_string()),
            help_key: Some("?".to_string()),
        };
        let area = Rect::new(0, 0, 80, 1);

        terminal
            .draw(|f| draw_top_bar_content(f, &view, area))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Config (x)"),
            "a non-canonical key should render as \"Config (x)\": {buffer_string}"
        );
        assert!(
            !buffer_string.contains("(C)onfig"),
            "the stale default embed must not remain: {buffer_string}"
        );

        let links = crate::layout::top_bar_links(Some("x"), Some("?"), area);
        assert_eq!(links.config.width, "Config (x)".chars().count() as u16);
    }

    /// Issue #250: Top bar shows spinner and scan progress item count when scan is in flight.
    #[test]
    fn test_draw_top_bar_content_scanning_indicator() {
        let backend = TestBackend::new(120, 3);
        let mut terminal = Terminal::new(backend).unwrap();
        let view = TopBarView {
            screen: ScreenKind::DirectoryTree,
            precise_mode: true,
            diff_show_full: false,
            diff_wrap: false,
            scan_in_progress: true,
            scan_progress_count: 42,
            spinner_frame: 0,
            theme: Theme::DARK,
            config_key: Some("C".to_string()),
            help_key: Some("?".to_string()),
        };
        let area = Rect::new(0, 0, 120, 1);

        terminal
            .draw(|f| draw_top_bar_content(f, &view, area))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Scanning (42 items)..."),
            "top bar must show scanning count indicator: {buffer_string}"
        );
        assert!(
            buffer_string.contains(spinner_char(0)),
            "top bar must render spinner frame: {buffer_string}"
        );
    }

    /// Issue #250: Tree footer shows spinner and scan progress item count when scan is in flight.
    #[test]
    fn test_draw_tree_footer_scanning_indicator() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;

        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 120, 20));
        let view = FooterView {
            rows: vec![FooterRow::Scanning {
                count: 128,
                spinner_frame: 2,
            }],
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
            buffer_string.contains("Scanning in progress (128 items)... Please wait."),
            "footer must show scanning progress count: {buffer_string}"
        );
        assert!(
            buffer_string.contains(spinner_char(2)),
            "footer must show animated spinner char: {buffer_string}"
        );
    }

    /// Content seam: confirm dialog from a hand-built [`ConfirmView`] (no full `App`).
    #[test]
    fn test_draw_confirm_content_without_full_app() {
        let backend = TestBackend::new(80, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let choices = vec![
            crate::app::ConfirmChoice {
                key: 'y',
                label: "Yes".to_string(),
                action: crate::app::ConfirmAction::CopyLeftToRight,
            },
            crate::app::ConfirmChoice {
                key: 'n',
                label: "No (Cancel)".to_string(),
                action: crate::app::ConfirmAction::Cancel,
            },
        ];
        let lines: Vec<String> = Vec::new();
        let view = ConfirmView {
            title: "Confirm",
            headline: "Copy foo.txt to right side?",
            lines: &lines,
            choices: project_choices(&choices),
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| draw_confirm_content(f, &view, f.area()))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Confirm"),
            "confirm content should show title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("Copy foo.txt to right side?"),
            "confirm content should show message: {buffer_string}"
        );
        assert!(
            buffer_string.contains("[Y]") && buffer_string.contains("[N]"),
            "confirm content should show y/n hints: {buffer_string}"
        );
    }

    #[test]
    fn test_confirm_button_rows_wrap_instead_of_clipping_and_mark_the_default() {
        let choices: Vec<crate::app::ConfirmChoice> =
            [('s', "Save"), ('d', "Discard"), ('c', "Cancel")]
                .into_iter()
                .map(|(key, label)| crate::app::ConfirmChoice {
                    key,
                    label: label.to_string(),
                    action: crate::app::ConfirmAction::Cancel,
                })
                .collect();

        // Wide enough for one row.
        let projected = project_choices(&choices);
        let rows = confirm_button_rows(&projected, 60, Theme::DARK);
        assert_eq!(rows.len(), 1);

        // Too narrow for all three: they wrap rather than falling off the edge.
        let rows = confirm_button_rows(&projected, 24, Theme::DARK);
        assert!(rows.len() > 1, "chips must wrap, not clip");
        for row in &rows {
            assert!(
                row.spans
                    .iter()
                    .map(|s| crate::wrap::display_width(&s.content))
                    .sum::<usize>()
                    <= 24
            );
        }
        let rendered: String = rows
            .iter()
            .flat_map(|r| r.spans.iter())
            .map(|s| s.content.to_string())
            .collect();
        for key in ["[S]", "[D]", "[C]"] {
            assert!(rendered.contains(key), "{key} must survive wrapping");
        }

        // Enter picks the first choice, so it is the only one drawn filled.
        let projected = project_choices(&choices);
        let rows = confirm_button_rows(&projected, 60, Theme::DARK);
        let first = rows[0]
            .spans
            .iter()
            .find(|s| s.content.contains("[S]"))
            .expect("the default chip");
        assert_eq!(first.style.bg, Some(Theme::DARK.accent));
        let other = rows[0]
            .spans
            .iter()
            .find(|s| s.content.contains("[C]"))
            .expect("a non-default chip");
        assert_eq!(other.style.bg, None);
    }

    #[test]
    fn test_narrow_confirm_modal_keeps_every_exit_choice_visible() {
        let backend = TestBackend::new(30, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let choices = vec![
            crate::app::ConfirmChoice {
                key: 's',
                label: "Save".to_string(),
                action: crate::app::ConfirmAction::SaveStagedThen(crate::app::AfterStaged::Leave),
            },
            crate::app::ConfirmChoice {
                key: 'd',
                label: "Discard".to_string(),
                action: crate::app::ConfirmAction::DiscardStagedThen(
                    crate::app::AfterStaged::Leave,
                ),
            },
            crate::app::ConfirmChoice {
                key: 'c',
                label: "Cancel".to_string(),
                action: crate::app::ConfirmAction::Cancel,
            },
        ];
        let lines: Vec<String> = Vec::new();
        let view = ConfirmView {
            title: "Staged changes",
            headline: "Staged changes need a decision before leaving.",
            lines: &lines,
            choices: project_choices(&choices),
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| draw_confirm_content(f, &view, f.area()))
            .unwrap();

        let buffer = format!("{:?}", terminal.backend().buffer());
        for key in ["[S]", "[D]", "[C]"] {
            assert!(
                buffer.contains(key),
                "narrow modal must retain {key}: {buffer}"
            );
        }
    }

    #[test]
    fn narrow_exclusion_editor_modal_renders_without_overflow() {
        let backend = TestBackend::new(20, 6);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(
            std::path::PathBuf::from("left"),
            std::path::PathBuf::from("right"),
        );
        app.open_config();
        app.open_exclusion_editor();

        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        let screen = crate::view::assemble(&app);
        terminal.draw(|frame| draw(frame, &screen)).unwrap();
        let rendered = format!("{:?}", terminal.backend().buffer());
        assert!(rendered.contains("Global"));
    }

    /// The popup must keep the highlighted rule on screen instead of clipping
    /// everything past the old 18-row cap.
    #[test]
    fn exclusion_editor_keeps_the_selected_rule_visible_when_the_list_is_long() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

        let backend = TestBackend::new(80, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(
            std::path::PathBuf::from("left"),
            std::path::PathBuf::from("right"),
        );
        app.open_config();
        app.open_exclusion_editor();
        for i in 0..20 {
            app.exclusion_editor_key(KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE));
            for ch in format!("zz{i:02}").chars() {
                app.exclusion_editor_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
            }
            app.exclusion_editor_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        }

        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        let screen = crate::view::assemble(&app);
        terminal.draw(|frame| draw(frame, &screen)).unwrap();
        let rendered = format!("{:?}", terminal.backend().buffer());
        assert!(
            rendered.contains("zz19"),
            "the selected last rule must stay visible: {rendered}"
        );
        assert!(
            !rendered.contains(".git/"),
            "the top of the list must scroll away once the selection is at the end: {rendered}"
        );
    }

    fn buffer_row_string(buffer: &Buffer, y: u16) -> String {
        let area = buffer.area();
        (area.left()..area.right())
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect()
    }

    fn find_row_containing(buffer: &Buffer, needle: &str) -> u16 {
        let area = buffer.area();
        for y in area.top()..area.bottom() {
            if buffer_row_string(buffer, y).contains(needle) {
                return y;
            }
        }
        panic!("buffer has no row containing {needle:?}: {buffer:?}");
    }

    fn find_cell_sequence(buffer: &Buffer, y: u16, chars: &[&str]) -> u16 {
        let area = buffer.area();
        (area.left()..area.right())
            .find(|&col| {
                chars
                    .iter()
                    .enumerate()
                    .all(|(i, ch)| buffer[(col + u16::try_from(i).unwrap(), y)].symbol() == *ch)
            })
            .unwrap_or_else(|| panic!("no sequence {chars:?} on row {y}: {buffer:?}"))
    }

    /// Content seam: while a pattern is being edited, the row must look distinct
    /// from mere selection and must reverse-video the character under the cursor.
    #[test]
    fn exclusion_editor_editing_row_shows_cursor_and_selection_background() {
        let backend = TestBackend::new(72, 18);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut input = crate::text_input::TextInput::from(".git/");
        input.home();
        input.right(); // cursor on 'g'
        let draft = vec![".git/".to_string(), ".hg/".to_string()];
        let view = ExclusionEditorView {
            draft: &draft,
            selected_idx: 0,
            scroll_offset: 0,
            editing: true,
            input: &input,
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| {
                let layout = exclusion_editor_layout(view.draft.len(), f.area());
                draw_exclusion_editor(f, &view, &layout);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{buffer:?}");
        assert!(
            buffer_string.contains("confirm"),
            "editing should replace list-mode shortcuts with an in-edit hint: {buffer_string}"
        );
        assert!(
            !buffer_string.contains("a +"),
            "list-mode shortcuts must not show while editing: {buffer_string}"
        );

        let y = find_row_containing(buffer, ".git/");
        let x = find_cell_sequence(buffer, y, &[".", "g", "i", "t", "/"]);
        let dot = &buffer[(x, y)];
        let cursor = &buffer[(x + 1, y)];
        assert_eq!(dot.symbol(), ".");
        assert_eq!(cursor.symbol(), "g");
        assert!(
            !dot.modifier.contains(Modifier::REVERSED),
            "non-cursor chars must not reverse: {dot:?}"
        );
        assert!(
            cursor.modifier.contains(Modifier::REVERSED),
            "the char under the cursor must reverse-video: {cursor:?}"
        );
        assert_eq!(dot.bg, Theme::DARK.selection_bg);
        assert_eq!(dot.fg, Theme::DARK.selection_fg);
        assert_eq!(cursor.bg, Theme::DARK.selection_bg);
    }

    /// Content seam: a selected but idle row stays accent-coloured, with no
    /// reverse-video cursor and no selection fill — that chrome is reserved
    /// for the in-edit state so the two cannot be confused.
    #[test]
    fn exclusion_editor_selected_idle_row_is_accent_without_cursor() {
        let backend = TestBackend::new(72, 18);
        let mut terminal = Terminal::new(backend).unwrap();
        let draft = vec![".git/".to_string(), ".hg/".to_string()];
        let input = crate::text_input::TextInput::default();
        let view = ExclusionEditorView {
            draft: &draft,
            selected_idx: 0,
            scroll_offset: 0,
            editing: false,
            input: &input,
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| {
                let layout = exclusion_editor_layout(view.draft.len(), f.area());
                draw_exclusion_editor(f, &view, &layout);
            })
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{buffer:?}");
        assert!(
            buffer_string.contains("a +") && buffer_string.contains("↺"),
            "idle editor should keep the compact key legend: {buffer_string}"
        );

        let y = find_row_containing(buffer, ".git/");
        let x = find_cell_sequence(buffer, y, &[".", "g", "i", "t", "/"]);
        let dot = &buffer[(x, y)];
        assert_eq!(dot.symbol(), ".");
        assert!(
            !dot.modifier.contains(Modifier::REVERSED),
            "idle selection must not reverse-video: {dot:?}"
        );
        assert_eq!(dot.fg, Theme::DARK.accent);
        assert_ne!(dot.bg, Theme::DARK.selection_bg);
    }

    /// Content seam: palette Menu from a hand-built [`PaletteView`] (no full `App`).
    #[test]
    fn test_draw_palette_content_without_full_app() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let items = vec![
            CommandEntry {
                key: "q".to_string(),
                label: "Quit".to_string(),
                command: crate::commands::Command::Quit,
                disabled_reason: None,
            },
            CommandEntry {
                key: "?".to_string(),
                label: "Help".to_string(),
                command: crate::commands::Command::Help,
                disabled_reason: None,
            },
        ];
        let view = PaletteView {
            items: &items,
            selected_idx: 0,
            scroll_offset: 0,
            query: "",
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| draw_palette_content(f, &view, f.area()))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Command Palette"),
            "palette content should show its title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("Quit") && buffer_string.contains("Help"),
            "palette content should list actions: {buffer_string}"
        );
    }

    /// Content seam: Help body from a hand-built [`HelpView`] only (no full `App`).
    #[test]
    fn test_draw_help_content_without_full_app() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;
        let view = HelpView {
            topic: HelpTopicView::DirectoryTree,
            lines: crate::help::topic_lines(
                crate::app::HelpTopic::DirectoryTree,
                None,
                &method,
                &crate::keymap::Keymap::default(),
            ),
            index_open: false,
            index_sel: 0,
            scroll: 0,
            theme: Theme::DARK,
            keymap: &crate::keymap::Keymap::default(),
        };
        let body_area = Rect::new(0, 1, 120, 17);

        terminal
            .draw(|f| draw_help_content(f, &view, body_area))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("Help · Directory Tree"),
            "help content should show topic title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("j / Down"),
            "help content should list topic bindings: {buffer_string}"
        );
    }

    /// A remapped keymap's swapped `copy_to_left`/`copy_to_right` keys reach
    /// the Directory Tree topic's Actions lines (Issue #339).
    #[test]
    fn help_topic_body_reflects_a_remapped_keymap() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;
        let keymap = crate::keymap::sample_remapped_keymap();
        let lines =
            crate::help::topic_lines(crate::app::HelpTopic::DirectoryTree, None, &method, &keymap);
        // Scrolled to the Actions section, so its copy lines are on screen.
        let actions = lines
            .iter()
            .position(|line| matches!(line, crate::help::HelpLine::Text(text) if text == "Actions"))
            .expect("an Actions section");
        let view = HelpView {
            topic: HelpTopicView::DirectoryTree,
            lines,
            index_open: false,
            index_sel: 0,
            scroll: u16::try_from(actions).unwrap(),
            theme: Theme::DARK,
            keymap: &keymap,
        };
        let body_area = Rect::new(0, 1, 120, 17);

        terminal
            .draw(|f| draw_help_content(f, &view, body_area))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string
                .contains("L              copy the selected item from the left pane to the right"),
            "CopyLeftToRight's remapped key (L) should reach the Actions line: {buffer_string}"
        );
        assert!(
            buffer_string
                .contains("R              copy the selected item from the right pane to the left"),
            "CopyRightToLeft's remapped key (R) should reach the Actions line: {buffer_string}"
        );
    }

    /// Footer seam: Help footer from a hand-built DTO only (no full `App`).
    #[test]
    fn test_draw_help_footer_without_full_app() {
        let backend = TestBackend::new(80, 3);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;
        let view = FooterView {
            rows: vec![FooterRow::Palette {
                change_keys: false,
                right_click: false,
            }],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &crate::keymap::Keymap::default(),
        };
        let footer_area = Rect::new(0, 2, 80, 1);

        terminal
            .draw(|f| draw_footer(f, &view, footer_area))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Command Palette"),
            "help footer should show the palette hint: {buffer_string}"
        );
    }

    #[test]
    fn test_draw_help_topic_body_first_line_keeps_leading_indent() {
        // Regression test: `"\` line-continuation in a Rust string literal strips ALL
        // leading whitespace off the following line, not just the newline. Topics whose
        // first content line is an indented key entry (not a header like DirectoryTree's
        // "Navigation") must not lose that indentation relative to the rest of the block.
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_view_mode(ViewMode::Help);
        app.help_mut().select_topic(crate::app::HelpTopic::FileDiff);

        draw_frame(&mut terminal, &mut app);

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("  j / Down       scroll down one line"),
            "FileDiff topic's first content line should keep its 2-space indent, matching every other line in the block"
        );
    }

    #[test]
    fn test_draw_help_index_shows_all_six_topic_titles() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_view_mode(ViewMode::Help);
        app.help_mut().set_index_open(true);

        draw_frame(&mut terminal, &mut app);

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        for title in crate::app::HelpTopic::all().iter().map(|t| t.title()) {
            assert!(
                buffer_string.contains(title),
                "Help index should list topic '{title}'"
            );
        }
    }

    #[test]
    fn test_draw_config_shows_flat_header_and_tools() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_detected_diff_tools(vec![
            (crate::diff_tool::ExternalDiffTool::Vim, true),
            (crate::diff_tool::ExternalDiffTool::Code, false),
        ]);
        app.set_view_mode(ViewMode::ConfigMenu);

        draw_frame(&mut terminal, &mut app);

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Config"),
            "Config screen title should be shown"
        );
        assert!(
            buffer_string.contains("External Diff Tool"),
            "Config header row should be shown inline"
        );
        assert!(
            buffer_string.contains("vim") && buffer_string.contains("code"),
            "Diff tool fields should render in the same list"
        );
        assert!(
            !buffer_string.contains("Config Categories"),
            "Old category menu should be removed"
        );
    }

    /// When the topic index is taller than Help's body, it scrolls to show
    /// the selected topic, and a click lands on the topic painted there.
    #[test]
    fn help_index_clicks_land_on_the_topic_painted_on_a_short_terminal() {
        let backend = TestBackend::new(80, 8);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_view_mode(ViewMode::Help);
        app.help_mut().set_index_open(true);
        let last = crate::app::HelpTopic::all().len() - 1;
        app.help_mut().set_index_sel(last);

        draw_frame(&mut terminal, &mut app);

        let screen = crate::view::assemble(&app);
        let buffer = terminal.backend().buffer().clone();
        let title = crate::app::HelpTopic::all()[last].title();
        let y = (0..8)
            .find(|&y| {
                (0..80)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .contains(title)
            })
            .expect("the selected topic is painted");
        assert_eq!(
            crate::layout::hit_test(&screen, Rect::new(0, 0, 80, 8), 5, y),
            Some(crate::layout::HitTarget::HelpTopic(last))
        );
    }

    /// On a standard 80x24 terminal the Config list is taller than its body;
    /// the selected row must still be painted, and so must a click on it land.
    #[test]
    fn config_scrolls_to_keep_the_selected_row_on_screen() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_detected_diff_tools(
            crate::diff_tool::SUPPORTED_TOOLS
                .iter()
                .map(|tool| (*tool, true))
                .collect::<Vec<_>>(),
        );
        app.set_view_mode(ViewMode::ConfigMenu);
        let rows = app.config_rows();
        let target = rows
            .iter()
            .position(|row| matches!(row, crate::app::ConfigRowKind::GlobalExclusions))
            .unwrap();
        app.config_mut().set_selected_idx(target);

        draw_frame(&mut terminal, &mut app);

        let screen = crate::view::assemble(&app);
        let buffer = terminal.backend().buffer().clone();
        let painted_on = (0..24).find(|&y| {
            (0..80)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .contains("Global exclusions")
        });
        let y = painted_on.expect("the selected row is painted");
        assert_eq!(
            crate::layout::hit_test(&screen, Rect::new(0, 0, 80, 24), 10, y),
            Some(crate::layout::HitTarget::ConfigRow(target))
        );
        // The last selectable row brings the read-only rows below it along.
        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(buffer_string.contains("Default keys"), "{buffer_string}");

        // Back at the top, the first header shows again.
        app.config_mut().set_selected_idx(1);
        draw_frame(&mut terminal, &mut app);
        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(buffer_string.contains("External Diff Tool"));
    }

    /// Content seam: Config list from a hand-built [`ConfigView`] (no full `App`).
    #[test]
    fn test_draw_config_content_without_full_app() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let view = ConfigView {
            rows: vec![
                config_row(
                    crate::view::ConfigRowView::Header("External Diff Tool"),
                    crate::view::ConfigControl::None,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "Auto (vim)".into(),
                        selected: false,
                        available: true,
                    },
                    crate::view::ConfigControl::Select,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "vim   (Available)".into(),
                        selected: true,
                        available: true,
                    },
                    crate::view::ConfigControl::Select,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "code  (Not Found)".into(),
                        selected: false,
                        available: false,
                    },
                    crate::view::ConfigControl::Unavailable,
                ),
            ],
            selected_idx: 1,
            scroll: 0,
            theme: Theme::DARK,
            back_key: Some("Esc".to_string()),
        };
        let body_area = Rect::new(0, 1, 120, 16);

        terminal
            .draw(|f| draw_config_content(f, &view, body_area))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Config"),
            "config content should show title: {buffer_string}"
        );
        assert!(
            buffer_string.contains("External Diff Tool"),
            "config content should show header: {buffer_string}"
        );
        assert!(
            buffer_string.contains("vim") && buffer_string.contains("code"),
            "config content should list tools: {buffer_string}"
        );
    }

    /// Content seam: the provenance row must show both sides in full. A single
    /// concatenated line clips the Right path on a typical-width terminal.
    #[test]
    fn config_ignore_sources_show_both_paths_on_a_typical_width() {
        let backend = TestBackend::new(64, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let left = "~/KeepSync/Notes/.gitignore + .duodiffignore";
        let right = "~/code/Notes/.gitignore + .duodiffignore";
        let view = ConfigView {
            rows: vec![config_row(
                crate::view::ConfigRowView::MutedLines(vec![
                    "      Sources (read-only)".into(),
                    format!("        Left {left}"),
                    format!("        Right {right}"),
                    "        CLI: 2 rules".into(),
                ]),
                crate::view::ConfigControl::None,
            )],
            selected_idx: 0,
            scroll: 0,
            theme: Theme::DARK,
            back_key: Some("Esc".to_string()),
        };

        terminal
            .draw(|f| draw_config_content(f, &view, Rect::new(0, 1, 64, 10)))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains(left),
            "Left source must be fully visible: {buffer_string}"
        );
        assert!(
            buffer_string.contains(right),
            "Right source must be fully visible: {buffer_string}"
        );
        assert!(
            buffer_string.contains("CLI: 2 rules"),
            "CLI count must remain visible: {buffer_string}"
        );
    }

    #[test]
    fn test_config_title_hints_for_all_row_types() {
        let width = 80;
        // Select row
        let title_auto = config_title(Some(crate::view::ConfigControl::Select), width, Some("Esc"));
        assert_eq!(
            title_auto,
            " Config — j/k move · Enter/Space select · Esc back "
        );
        let title_disabled =
            config_title(Some(crate::view::ConfigControl::Select), width, Some("Esc"));
        assert_eq!(
            title_disabled,
            " Config — j/k move · Enter/Space select · Esc back "
        );
        let title_tool_avail =
            config_title(Some(crate::view::ConfigControl::Select), width, Some("Esc"));
        assert_eq!(
            title_tool_avail,
            " Config — j/k move · Enter/Space select · Esc back "
        );
        let title_exclusions =
            config_title(Some(crate::view::ConfigControl::Select), width, Some("Esc"));
        assert_eq!(
            title_exclusions,
            " Config — j/k move · Enter/Space select · Esc back "
        );

        // Toggle row
        let title_updates =
            config_title(Some(crate::view::ConfigControl::Toggle), width, Some("Esc"));
        assert_eq!(
            title_updates,
            " Config — j/k move · Enter/Space toggle · Esc back "
        );
        let title_mouse =
            config_title(Some(crate::view::ConfigControl::Toggle), width, Some("Esc"));
        assert_eq!(
            title_mouse,
            " Config — j/k move · Enter/Space toggle · Esc back "
        );
        let title_theme =
            config_title(Some(crate::view::ConfigControl::Toggle), width, Some("Esc"));
        assert_eq!(
            title_theme,
            " Config — j/k move · Enter/Space toggle · Esc back "
        );
        let title_scan = config_title(Some(crate::view::ConfigControl::Toggle), width, Some("Esc"));
        assert_eq!(
            title_scan,
            " Config — j/k move · Enter/Space toggle · Esc back "
        );
        let title_gitignore =
            config_title(Some(crate::view::ConfigControl::Toggle), width, Some("Esc"));
        assert_eq!(
            title_gitignore,
            " Config — j/k move · Enter/Space toggle · Esc back "
        );

        // Numeric row
        let title_context =
            config_title(Some(crate::view::ConfigControl::Adjust), width, Some("Esc"));
        assert_eq!(title_context, " Config — j/k move · h/l adjust · Esc back ");

        // Unavailable row
        let title_unavail = config_title(
            Some(crate::view::ConfigControl::Unavailable),
            width,
            Some("Esc"),
        );
        assert_eq!(
            title_unavail,
            " Config — Not Found — install or choose another tool "
        );
        let title_unknown = config_title(
            Some(crate::view::ConfigControl::Unavailable),
            width,
            Some("Esc"),
        );
        assert_eq!(
            title_unknown,
            " Config — Not Found — install or choose another tool "
        );

        // Header / IgnoreSources
        let title_header = config_title(Some(crate::view::ConfigControl::None), width, Some("Esc"));
        assert_eq!(title_header, " Config ");
        let title_sources =
            config_title(Some(crate::view::ConfigControl::None), width, Some("Esc"));
        assert_eq!(title_sources, " Config ");
    }

    #[test]
    fn test_config_title_narrow_terminal_truncation_drops_whole_units() {
        let row = Some(crate::view::ConfigControl::Select);
        // 51 chars needed for the full title.
        assert_eq!(
            config_title(row, 55, Some("Esc")),
            " Config — j/k move · Enter/Space select · Esc back "
        );

        // 40 chars needed for " Config — Enter/Space select · Esc back "
        assert_eq!(
            config_title(row, 45, Some("Esc")),
            " Config — Enter/Space select · Esc back "
        );

        // 29 chars needed for " Config — Enter/Space select "
        assert_eq!(
            config_title(row, 35, Some("Esc")),
            " Config — Enter/Space select "
        );

        // Fallback to " Config " (8 chars)
        assert_eq!(config_title(row, 20, Some("Esc")), " Config ");

        // Fallback to "Config" (6 chars)
        assert_eq!(config_title(row, 7, Some("Esc")), "Config");

        // Below 6 chars
        assert_eq!(config_title(row, 5, Some("Esc")), "");
    }

    #[test]
    fn test_draw_config_content_unavailable_and_pinned_and_unknown_diff_tools() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let view = ConfigView {
            rows: vec![
                config_row(
                    crate::view::ConfigRowView::Header("External Diff Tool"),
                    crate::view::ConfigControl::None,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "Auto (vim)".into(),
                        selected: false,
                        available: true,
                    },
                    crate::view::ConfigControl::Select,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "Disabled".into(),
                        selected: false,
                        available: true,
                    },
                    crate::view::ConfigControl::Select,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "vim   (Available)".into(),
                        selected: false,
                        available: true,
                    },
                    crate::view::ConfigControl::Select,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "nvim  (Not Found)".into(),
                        selected: false,
                        available: false,
                    },
                    crate::view::ConfigControl::Unavailable,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "code  (Not Found)".into(),
                        selected: true,
                        available: false,
                    },
                    crate::view::ConfigControl::Unavailable,
                ),
                config_row(
                    crate::view::ConfigRowView::Choice {
                        label: "Unknown tool: unknown (Not Found)".into(),
                        selected: true,
                        available: false,
                    },
                    crate::view::ConfigControl::Unavailable,
                ),
            ],
            selected_idx: 1,
            scroll: 0,
            theme: Theme::DARK,
            back_key: Some("Esc".to_string()),
        };

        terminal
            .draw(|f| draw_config_content(f, &view, Rect::new(0, 0, 120, 20)))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        // Auto (vim)
        assert!(buffer_string.contains("Auto (vim)"));
        // Disabled
        assert!(buffer_string.contains("Disabled"));
        // vim (Available) - not active
        assert!(buffer_string.contains("[ ] vim   (Available)"));
        // nvim (Not Found) - unavailable and not active -> "[-]"
        assert!(buffer_string.contains("[-] nvim  (Not Found)"));
        // code (Not Found) - unavailable but pinned active -> "[x]"
        assert!(buffer_string.contains("[x] code  (Not Found)"));
        // unknown tool
        assert!(buffer_string.contains("[x] Unknown tool: unknown (Not Found)"));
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

    /// Issue #252: footer summary lists whole-tree pair counts.
    #[test]
    fn test_draw_tree_footer_shows_difference_summary() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;

        let inputs = TreeLayoutInputs {
            footer_rows: 2,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 120, 20));
        assert_eq!(
            layout.footer.height, 2,
            "summary adds one footer line above the keybinding row"
        );
        let view = FooterView {
            rows: vec![
                FooterRow::Summary(TreeSummary {
                    differ: 12,
                    left_only: 3,
                    right_only: 8,
                    unverified: 0,
                    identical: 214,
                }),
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

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("12 differ · 3 left-only · 8 right-only · 214 identical"),
            "footer must show the tree inventory: {buffer_string}"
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
    fn test_format_size() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1048576), "1.0 MB");
        assert_eq!(format_size(1073741824), "1.0 GB");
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

    /// Issue #246: Toast messages are truncated with ellipsis and never hard-clipped without marker.
    #[test]
    fn test_toast_message_truncation_with_ellipsis_at_narrow_width() {
        let width = 50u16;
        let backend = TestBackend::new(width, 20);
        let mut terminal = Terminal::new(backend).unwrap();

        let long_error =
            "Cannot open diff: binary file not supported: …/data.bin (press D for external diff)";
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
                FooterRow::Toast {
                    message: long_error,
                    is_error: true,
                },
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
        let status_row_y = layout.footer.y;
        let row_str = buffer_row_string(buffer, status_row_y);

        assert!(
            row_str.contains('…'),
            "Truncated toast should end with ellipsis '…': {row_str}"
        );
        assert!(
            crate::wrap::display_width(&row_str) <= width as usize,
            "Row width must not overflow terminal: {row_str}"
        );
    }

    #[test]
    fn test_diff_view_shows_file_paths_and_identical_notice() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        let backend = TestBackend::new(120, 30);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));

        // Inject an identical file pair
        app.directory_tree_mut().push_flat_row(FlatRow {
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
        });
        app.apply_filter();
        app.directory_tree_mut().set_selected_idx(0);
        app.set_view_mode(ViewMode::FileDiff);

        // diff rows with only Equal tags → files are identical
        app.diff_mut().set_rows(vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "hello".to_string(),
            }),
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "hello".to_string(),
            }),
        ))]);

        draw_frame(&mut terminal, &mut app);

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);

        // Should show full paths for both sides in pane titles (OS-agnostic separators).
        let left_path = app.left_path().join("same.txt");
        let right_path = app.right_path().join("same.txt");
        assert!(
            buffer_string.contains(left_path.to_string_lossy().as_ref()),
            "Diff view should show left full path in title: {}",
            buffer_string
        );
        assert!(
            buffer_string.contains(right_path.to_string_lossy().as_ref()),
            "Diff view should show right full path in title: {}",
            buffer_string
        );
        // Should show the identical notice
        assert!(
            buffer_string.contains("identical"),
            "Diff view should show identical notice: {}",
            buffer_string
        );
        // Should show [1] and [2] markers for distinguishing left and right panes
        assert!(
            buffer_string.contains("[1]"),
            "Diff view should show [1] marker in left title: {}",
            buffer_string
        );
        assert!(
            buffer_string.contains("[2]"),
            "Diff view should show [2] marker in right title: {}",
            buffer_string
        );
        // Should show relative time in title
        assert!(
            buffer_string.contains("ago"),
            "Diff view title should show relative time: {}",
            buffer_string
        );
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

    /// Footer seam: File Diff footer from a hand-built DTO only (no full `App`).
    #[test]
    fn test_draw_diff_footer_without_full_app() {
        let backend = TestBackend::new(100, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;
        let view = FooterView {
            rows: vec![
                FooterRow::Toast {
                    message: "Saved staged changes",
                    is_error: false,
                },
                FooterRow::Staged { can_undo: true },
                FooterRow::Palette {
                    change_keys: true,
                    right_click: false,
                },
            ],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &crate::keymap::Keymap::default(),
        };
        let layout = diff_layout(
            &DiffLayoutInputs {
                has_changes: true,
                has_pair: true,
                footer_rows: 3,
            },
            Rect::new(0, 0, 100, 12),
        );

        terminal
            .draw(|f| draw_footer(f, &view, layout.footer))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("Saved staged changes"),
            "diff footer should show status from its own DTO: {buffer_string}"
        );
        assert!(
            buffer_string.contains("undo"),
            "diff footer should show staged-change actions: {buffer_string}"
        );
    }

    /// A staged line drops `SaveStaged`'s cell when the keymap leaves it
    /// unbound, instead of showing a stale or empty key (Issue #339).
    #[test]
    fn diff_footer_staged_line_reflects_a_remapped_keymap() {
        let backend = TestBackend::new(100, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let method = crate::upgrade::InstallMethod::Standalone;
        let keymap = crate::keymap::sample_remapped_keymap();
        let view = FooterView {
            rows: vec![
                FooterRow::Staged { can_undo: true },
                FooterRow::Palette {
                    change_keys: true,
                    right_click: false,
                },
            ],
            theme: Theme::DARK,
            install_method: &method,
            keymap: &keymap,
        };
        let layout = diff_layout(
            &DiffLayoutInputs {
                has_changes: true,
                has_pair: true,
                footer_rows: 2,
            },
            Rect::new(0, 0, 100, 12),
        );

        terminal
            .draw(|f| draw_footer(f, &view, layout.footer))
            .unwrap();

        let buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer_string.contains("undo") && buffer_string.contains("back"),
            "the staged line should still show undo/back: {buffer_string}"
        );
        assert!(
            !buffer_string.contains("save"),
            "SaveStaged has no key, so its cell should be dropped: {buffer_string}"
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
    fn test_format_system_time_is_utc() {
        use std::time::{Duration, SystemTime};
        assert_eq!(
            format_system_time(&SystemTime::UNIX_EPOCH),
            "1970-01-01 00:00:00 UTC"
        );
        // 1970-01-01 01:02:03 UTC
        assert_eq!(
            format_system_time(&(SystemTime::UNIX_EPOCH + Duration::from_secs(3723))),
            "1970-01-01 01:02:03 UTC"
        );
        // 1970-01-02 00:00:00 UTC
        assert_eq!(
            format_system_time(&(SystemTime::UNIX_EPOCH + Duration::from_secs(86_400))),
            "1970-01-02 00:00:00 UTC"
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
    fn test_diff_view_wrap_mode_increases_physical_rows() {
        use crate::diff::FileInfo;
        use crate::diff_view::{DiffLine, DiffRow};
        use similar::ChangeTag;
        use std::time::SystemTime;

        // Assertion is on `app.diff()`'s geometry, computed entirely by
        // `view::prepare_frame` — no rendering needed, so no `Terminal`/`draw`.
        let area = Rect::new(0, 0, 40, 30);
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));

        app.directory_tree_mut().push_flat_row(FlatRow {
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
        });
        app.apply_filter();
        app.directory_tree_mut().set_selected_idx(0);
        app.set_view_mode(ViewMode::FileDiff);

        // One logical row with a long line (52 chars). At 40-column terminal,
        // content width is ~18, so wrapping should produce multiple physical rows.
        app.diff_mut().set_rows(vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "this is a very long line that exceeds the pane width".to_string(),
            }),
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "this is a very long line that exceeds the pane width".to_string(),
            }),
        ))]);

        app.diff_mut().set_wrap(false);
        crate::view::prepare_frame(&mut app, area);
        let no_wrap_rows = app.diff().physical_rows();

        app.diff_mut().set_wrap(true);
        crate::view::prepare_frame(&mut app, area);
        let wrap_rows = app.diff().physical_rows();

        assert_eq!(
            no_wrap_rows, 1,
            "Without wrapping one logical row is one physical row"
        );
        assert!(
            wrap_rows > no_wrap_rows,
            "Wrapping should produce more physical rows: {} > {}",
            wrap_rows,
            no_wrap_rows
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
        let old_row = buffer_row_string(buffer, find_row_containing(buffer, "old"));
        let new_row = buffer_row_string(buffer, find_row_containing(buffer, "new"));
        let keep_row = buffer_row_string(buffer, find_row_containing(buffer, "keep"));
        assert!(
            old_row.contains("2") && old_row.contains('-') && old_row.contains('│'),
            "delete gutter: {old_row}"
        );
        assert!(
            new_row.contains("2") && new_row.contains('+') && new_row.contains('│'),
            "insert gutter: {new_row}"
        );
        assert!(
            keep_row.contains("1") && !keep_row.contains('-') && !keep_row.contains('+'),
            "context has a blank marker: {keep_row}"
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
    fn test_light_theme_changes_top_bar_title_colour() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_theme(crate::theme::ThemeChoice::Light);

        draw_frame(&mut terminal, &mut app);

        let light_buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            light_buffer_string.contains("Black"),
            "Light theme top-bar title should use a dark (Black) foreground: {}",
            light_buffer_string
        );

        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        // Set explicitly rather than relying on the loaded default: other tests in this
        // binary persist `settings.theme` to the real config file, and `App::new` reloads
        // from disk, so a bare default here would be flaky under parallel test execution.
        app.set_theme(crate::theme::ThemeChoice::Dark);
        draw_frame(&mut terminal, &mut app);
        let dark_buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            !dark_buffer_string.contains("Black"),
            "Dark theme top-bar title should not use Black: {}",
            dark_buffer_string
        );
    }

    #[test]
    fn test_light_theme_paints_full_canvas_background() {
        // Regression guard: `draw()` must paint the whole frame with the theme's canvas
        // background before drawing any view, otherwise cells left unpainted by inner
        // widgets (e.g. gaps between panes) keep the terminal's native colour instead of
        // showing the theme's chosen background (Issue: Light theme background stayed
        // terminal-native because nothing called `Theme::base_style()`).
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_theme(crate::theme::ThemeChoice::Light);
        draw_frame(&mut terminal, &mut app);
        let light_buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            light_buffer_string.contains("bg: White"),
            "Light theme should paint the canvas background White: {}",
            light_buffer_string
        );

        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("/left"), PathBuf::from("/right"));
        app.set_theme(crate::theme::ThemeChoice::Dark);
        draw_frame(&mut terminal, &mut app);
        let dark_buffer_string = format!("{:?}", terminal.backend().buffer());
        assert!(
            !dark_buffer_string.contains("bg: White"),
            "Dark theme should not paint the canvas background White: {}",
            dark_buffer_string
        );
    }

    #[test]
    fn test_diff_view_header_shows_wrap_state() {
        // "Wrap" is painted by the shared top bar (`TopBarView`/`draw_top_bar_content`),
        // not the diff content/footer — no `App` or `DiffView` needed for this one.
        let backend = TestBackend::new(80, 1);
        let mut terminal = Terminal::new(backend).unwrap();
        let view = TopBarView {
            screen: ScreenKind::FileDiff,
            precise_mode: false,
            diff_show_full: false,
            diff_wrap: true,
            scan_in_progress: false,
            scan_progress_count: 0,
            spinner_frame: 0,
            theme: Theme::DARK,
            config_key: Some("C".to_string()),
            help_key: Some("?".to_string()),
        };
        let area = Rect::new(0, 0, 80, 1);

        terminal
            .draw(|f| draw_top_bar_content(f, &view, area))
            .unwrap();

        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("Wrap"),
            "Header should show Wrap state: {}",
            buffer_string
        );
    }

    #[test]
    fn test_draw_close_button() {
        let backend = TestBackend::new(20, 3);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal
            .draw(|f| {
                let area = f.area();
                draw_close_button(f, area);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let buffer_string = format!("{:?}", buffer);
        assert!(
            buffer_string.contains("[x]"),
            "Buffer should contain close button [x]"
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

    /// Issue #238: while `--scan-mode` overrides the saved default, the Config row
    /// says so; once they agree again the annotation is gone.
    #[test]
    fn test_draw_config_content_annotates_a_scan_mode_session_override() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let body_area = Rect::new(0, 1, 120, 16);

        let render = |terminal: &mut Terminal<TestBackend>,
                      scan_mode: crate::settings::ScanMode,
                      saved_scan_mode: crate::settings::ScanMode| {
            let view = ConfigView {
                rows: vec![
                    config_row(
                        crate::view::ConfigRowView::Header("Scan"),
                        crate::view::ConfigControl::None,
                    ),
                    config_row(
                        crate::view::ConfigRowView::Value(if scan_mode != saved_scan_mode {
                            format!(
                                "      Scan mode: {} (Enter to switch)  ·  session override; saved default: {}",
                                scan_mode.label(),
                                saved_scan_mode.label()
                            )
                        } else {
                            format!("      Scan mode: {} (Enter to switch)", scan_mode.label())
                        }),
                        crate::view::ConfigControl::Toggle,
                    ),
                ],
                selected_idx: 1,
                scroll: 0,
                theme: Theme::DARK,
                back_key: Some("Esc".to_string()),
            };
            terminal
                .draw(|f| draw_config_content(f, &view, body_area))
                .unwrap();
            format!("{:?}", terminal.backend().buffer())
        };

        let overridden = render(
            &mut terminal,
            crate::settings::ScanMode::Precise,
            crate::settings::ScanMode::Fast,
        );
        assert!(overridden.contains("Scan mode: Precise"), "{overridden}");
        assert!(
            overridden.contains("session override; saved default: Fast"),
            "{overridden}"
        );

        let in_sync = render(
            &mut terminal,
            crate::settings::ScanMode::Fast,
            crate::settings::ScanMode::Fast,
        );
        assert!(in_sync.contains("Scan mode: Fast"), "{in_sync}");
        assert!(
            !in_sync.contains("session override"),
            "the annotation disappears once the values agree: {in_sync}"
        );
    }

    /// Issue #239: an empty result set shows a non-selectable notice, not a blank list.
    #[test]
    fn test_draw_palette_content_shows_no_match_notice() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let items: Vec<CommandEntry> = Vec::new();
        let view = PaletteView {
            items: &items,
            selected_idx: 0,
            scroll_offset: 0,
            query: "zzz",
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| draw_palette_content(f, &view, f.area()))
            .unwrap();

        let buffer = format!("{:?}", terminal.backend().buffer());
        assert!(buffer.contains(PALETTE_NO_MATCH), "{buffer}");
    }

    /// Issue #239: unavailable rows stay listed with the reason they cannot run.
    #[test]
    fn test_draw_palette_content_shows_the_disabled_reason() {
        let backend = TestBackend::new(120, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut entry = CommandEntry::new(
            "Compare via External Diff Tool",
            crate::commands::Command::ExternalDiff,
            &crate::keymap::Keymap::default(),
        );
        entry.disabled_reason = Some("no external diff tool is configured".to_string());
        let items = vec![entry];
        let view = PaletteView {
            items: &items,
            selected_idx: 0,
            scroll_offset: 0,
            query: "",
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| draw_palette_content(f, &view, f.area()))
            .unwrap();

        let buffer = format!("{:?}", terminal.backend().buffer());
        assert!(
            buffer.contains("Compare via External Diff Tool"),
            "{buffer}"
        );
        assert!(
            buffer.contains("no external diff tool is configured"),
            "{buffer}"
        );
    }

    /// Issue #239: the popup clamps to the terminal, and its geometry is the one
    /// source of truth for both painting and hit-testing.
    #[test]
    fn test_palette_layout_clamps_to_the_terminal() {
        // Roomy terminal: the popup stops at its maximum width and grows to fit.
        let roomy = palette_layout(6, Rect::new(0, 0, 120, 40));
        assert_eq!(roomy.popup.width, PALETTE_MAX_WIDTH);
        assert_eq!(roomy.visible_rows(), 6);
        assert!(roomy.popup.x + roomy.popup.width <= 120);
        assert!(roomy.popup.y + roomy.popup.height <= 40);

        // Narrow, short terminal: never wider or taller than the screen.
        let tiny = palette_layout(40, Rect::new(0, 0, 24, 10));
        assert_eq!(tiny.popup.width, 24);
        assert!(tiny.popup.height <= 10);
        assert!(tiny.popup.x + tiny.popup.width <= 24);
        assert!(tiny.popup.y + tiny.popup.height <= 10);
        assert_eq!(tiny.visible_rows(), 6, "10 rows minus 4 rows of chrome");

        // A long inventory never grows past the screen either.
        let long = palette_layout(200, Rect::new(0, 0, 120, 40));
        assert!(long.popup.height <= 40);

        // The list always keeps room for the no-match notice.
        let empty = palette_layout(0, Rect::new(0, 0, 120, 40));
        assert_eq!(empty.visible_rows(), 1);
    }

    /// Issue #239: the ninth and later items are reachable and rendered.
    #[test]
    fn test_draw_palette_content_renders_items_past_the_first_screenful() {
        let backend = TestBackend::new(100, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let items: Vec<CommandEntry> = (0..20)
            .map(|i| {
                CommandEntry::new(
                    &format!("Action {i}"),
                    crate::commands::Command::Help,
                    &crate::keymap::Keymap::default(),
                )
            })
            .collect();
        let layout = palette_layout(items.len(), Rect::new(0, 0, 100, 12));
        assert!(
            layout.visible_rows() < items.len(),
            "the test needs a viewport smaller than the inventory"
        );

        let view = PaletteView {
            items: &items,
            selected_idx: 12,
            scroll_offset: 12 + 1 - layout.visible_rows(),
            query: "",
            theme: Theme::DARK,
        };
        terminal
            .draw(|f| draw_palette_content(f, &view, f.area()))
            .unwrap();

        let buffer = format!("{:?}", terminal.backend().buffer());
        assert!(buffer.contains("Action 12"), "{buffer}");
        assert!(!buffer.contains("Action 0 "), "{buffer}");
    }

    /// Issue #244: When an overlay is drawn over underlying text, wide characters
    /// straddling the overlay's left boundary must be padded with space instead of
    /// emitting partial glyphs that eat the overlay border.
    #[test]
    fn test_clear_overlay_pads_wide_character_straddling_left_boundary() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 5));
        // Put a double-width character at column 9 (covering columns 9 and 10).
        buf.set_string(9, 2, "Ｗ", Style::default());
        assert_eq!(buf[(9, 2)].symbol(), "Ｗ");

        // Clear overlay covering x=10..30
        clear_overlay(&mut buf, Rect::new(10, 0, 20, 5));

        // Column 9 straddles the boundary (covers col 9 and col 10).
        // Since col 10 is inside the overlay, col 9 must be padded to a space.
        assert_eq!(buf[(9, 2)].symbol(), " ");
        // Inside the overlay, col 10 is cleared.
        assert_eq!(buf[(10, 2)].symbol(), " ");
    }

    /// Issue #244: When a wide character straddles the right boundary of the overlay
    /// (started at `area.right() - 1` and continued into `area.right()`), clearing the overlay
    /// must clean up the orphaned continuation cell at `area.right()`.
    #[test]
    fn test_clear_overlay_fixes_orphaned_continuation_at_right_boundary() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 5));
        // Put a double-width character at column 29 (covering columns 29 and 30).
        buf.set_string(29, 2, "Ｘ", Style::default());
        assert_eq!(buf[(29, 2)].symbol(), "Ｘ");

        // If column 30 was a continuation cell with empty symbol
        buf[(30, 2)].set_symbol("");

        // Clear overlay covering x=10..30 (right boundary is 30)
        clear_overlay(&mut buf, Rect::new(10, 0, 20, 5));

        // Inside the overlay, column 29 is cleared.
        assert_eq!(buf[(29, 2)].symbol(), " ");
        // Outside the overlay, column 30's orphaned continuation cell is reset to a space.
        assert_eq!(buf[(30, 2)].symbol(), " ");
    }

    /// Issue #244: Wide characters completely outside the overlay boundary are preserved.
    #[test]
    fn test_clear_overlay_preserves_wide_characters_outside_overlay() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 5));
        // Col 7-8: completely to the left of overlay at x=10..30
        buf.set_string(7, 2, "Ｗ", Style::default());
        // Col 30-31: completely to the right of overlay at x=10..30
        buf.set_string(30, 2, "Ｘ", Style::default());

        clear_overlay(&mut buf, Rect::new(10, 0, 20, 5));

        assert_eq!(buf[(7, 2)].symbol(), "Ｗ");
        assert_eq!(buf[(30, 2)].symbol(), "Ｘ");
    }

    /// Issue #244: Palette drawn over tree row with wide text preserves the left border.
    #[test]
    fn test_draw_palette_over_wide_tree_row_preserves_left_border() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();

        let items = [CommandEntry::new(
            "External Diff",
            crate::commands::Command::Help,
            &crate::keymap::Keymap::default(),
        )];
        let layout = palette_layout(items.len(), Rect::new(0, 0, 80, 24));
        let popup_x = layout.popup.x;
        let test_y = layout.popup.y + 2;

        let view = PaletteView {
            items: &items,
            selected_idx: 0,
            scroll_offset: 0,
            query: "",
            theme: Theme::DARK,
        };

        terminal
            .draw(|f| {
                let buf = f.buffer_mut();
                // Place "Ｗ" at popup_x - 1 on row test_y before drawing palette
                buf.set_string(popup_x - 1, test_y, "Ｗ", Style::default());
                draw_palette_content(f, &view, f.area());
            })
            .unwrap();

        let buf = terminal.backend().buffer();
        // The cell immediately before the popup must be a space, not the wide char "Ｗ"
        assert_eq!(buf[(popup_x - 1, test_y)].symbol(), " ");
        // The popup's left border must be the intact vertical bar
        assert_eq!(buf[(popup_x, test_y)].symbol(), "│");
    }

    /// Issue #244: Confirm modal drawn over wide text preserves borders.
    #[test]
    fn test_draw_confirm_modal_over_wide_text_preserves_left_border() {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();

        let choices = [crate::app::ConfirmChoice {
            key: 'y',
            label: "Yes".to_string(),
            action: crate::app::ConfirmAction::CopyLeftToRight,
        }];
        let lines: [String; 0] = [];
        let view = ConfirmView {
            title: "Confirm",
            headline: "Confirm overwrite?",
            lines: &lines,
            choices: project_choices(&choices),
            theme: Theme::DARK,
        };

        let popup = confirm_layout(&view, Rect::new(0, 0, 80, 24)).popup;
        let modal_x = popup.x;
        let test_y = popup.y + 1;

        terminal
            .draw(|f| {
                let buf = f.buffer_mut();
                buf.set_string(modal_x - 1, test_y, "Ｗ", Style::default());
                draw_confirm_content(f, &view, f.area());
            })
            .unwrap();

        let buf = terminal.backend().buffer();
        assert_eq!(buf[(modal_x - 1, test_y)].symbol(), " ");
        assert_eq!(buf[(modal_x, test_y)].symbol(), "│");
    }

    /// Issue #244: App drawing directory tree with wide rows and open command palette.
    #[test]
    fn test_draw_tree_with_open_palette_pads_straddling_wide_chars() {
        let mut app = App::new(PathBuf::from("/tmp/left"), PathBuf::from("/tmp/right"));
        app.directory_tree_mut().push_flat_row(FlatRow {
            name: "OAuth 1.0a Ｗｉｄｅ.odg".to_string(),
            relative_path: PathBuf::from("OAuth 1.0a Ｗｉｄｅ.odg"),
            depth: 0,
            state: DiffState::Identical,
            left: Some(crate::diff::FileInfo {
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
                is_dir: false,
            }),
            right: Some(crate::diff::FileInfo {
                size: 100,
                modified: SystemTime::UNIX_EPOCH,
                is_dir: false,
            }),
            ..Default::default()
        });

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();

        // Open palette
        app.open_palette();

        draw_frame(&mut terminal, &mut app);

        let buf = terminal.backend().buffer();
        let layout = palette_layout(app.palette().items().len(), Rect::new(0, 0, 80, 24));
        let popup_x = layout.popup.x;

        // Verify every row within popup height has an intact left border and no 2-wide char immediately before it
        for y in layout.popup.top()..layout.popup.bottom() {
            let left_cell = &buf[(popup_x - 1, y)];
            assert!(
                UnicodeWidthStr::width(left_cell.symbol()) <= 1,
                "row {y}: cell before border must not be wide: {:?}",
                left_cell.symbol()
            );
            assert_eq!(
                buf[(popup_x, y)].symbol(),
                if y == layout.popup.top() {
                    "┌"
                } else if y == layout.popup.bottom() - 1 {
                    "└"
                } else {
                    "│"
                },
                "row {y}: border must be intact"
            );
        }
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

    #[test]
    fn test_draw_tree_footer_active_filter_hints_responsive() {
        let backend = TestBackend::new(120, 20);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut filter_input = crate::text_input::TextInput::default();
        filter_input.insert('a');

        let footer_view = FooterView {
            rows: vec![
                FooterRow::FilterInput {
                    input: &filter_input,
                    diffs_only: false,
                },
                FooterRow::Palette {
                    change_keys: false,
                    right_click: true,
                },
            ],
            theme: Theme::DARK,
            install_method: &crate::upgrade::InstallMethod::Standalone,
            keymap: &crate::keymap::Keymap::default(),
        };

        // Wide layout (100 cols): all 3 hints
        let wide_layout = TreeLayout {
            top_bar: Rect::new(0, 0, 100, 1),
            left: Rect::new(0, 1, 48, 18),
            indicator: Rect::new(48, 1, 4, 18),
            right: Rect::new(52, 1, 48, 18),
            footer: Rect::new(0, 19, 100, 1),
            inline: None,
            inline_fits: false,
        };
        terminal
            .draw(|f| draw_footer(f, &footer_view, wide_layout.footer))
            .unwrap();
        let buf = format!("{:?}", terminal.backend().buffer());
        assert!(
            buf.contains("Enter:apply")
                && buf.contains("Esc:cancel")
                && buf.contains("Ctrl+f:diffs only")
        );

        // Medium layout (40 cols): drops Ctrl+f (base_w is 11, avail is 29 >= 26)
        let med_backend = TestBackend::new(40, 20);
        let mut med_term = Terminal::new(med_backend).unwrap();
        let med_layout = TreeLayout {
            top_bar: Rect::new(0, 0, 40, 1),
            left: Rect::new(0, 1, 18, 18),
            indicator: Rect::new(18, 1, 4, 18),
            right: Rect::new(22, 1, 18, 18),
            footer: Rect::new(0, 19, 40, 1),
            inline: None,
            inline_fits: false,
        };
        med_term
            .draw(|f| draw_footer(f, &footer_view, med_layout.footer))
            .unwrap();
        let med_buf = format!("{:?}", med_term.backend().buffer());
        assert!(med_buf.contains("Enter:apply") && med_buf.contains("Esc:cancel"));
        assert!(!med_buf.contains("Ctrl+f"));

        // Narrow layout (25 cols): drops Esc:cancel too (base_w is 11, avail is 14 >= 13)
        let narrow_backend = TestBackend::new(25, 20);
        let mut narrow_term = Terminal::new(narrow_backend).unwrap();
        let narrow_layout = TreeLayout {
            top_bar: Rect::new(0, 0, 25, 1),
            left: Rect::new(0, 1, 10, 18),
            indicator: Rect::new(10, 1, 4, 18),
            right: Rect::new(14, 1, 11, 18),
            footer: Rect::new(0, 19, 25, 1),
            inline: None,
            inline_fits: false,
        };
        narrow_term
            .draw(|f| draw_footer(f, &footer_view, narrow_layout.footer))
            .unwrap();
        let narrow_buf = format!("{:?}", narrow_term.backend().buffer());
        assert!(narrow_buf.contains("Enter:apply"));
        assert!(!narrow_buf.contains("Esc:cancel"));
    }
}
