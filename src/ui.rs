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

mod config;
mod file_diff;
mod help;
mod overlay;
mod tree;

use config::draw_config_screen;
pub use file_diff::draw_diff_content;
use help::draw_help_screen;
use overlay::{draw_confirm_content, draw_palette_content, ClearOverlay};
use tree::{
    detail_line, draw_inline_panel, draw_tree_content, filter_input_line, format_tree_summary,
};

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

/// Paint the `[x]` close button in the top-right of `area`, where
/// `layout::close_button_rect` puts it.
pub fn draw_close_button(f: &mut Frame, area: Rect) {
    if let Some(button_area) = close_button_rect(area) {
        f.render_widget(Paragraph::new(Span::raw("[x]")), button_area);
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
    pub(super) fn draw_frame(terminal: &mut Terminal<TestBackend>, app: &mut App) {
        crate::view::prepare_frame(app, terminal.size().unwrap().into());
        let screen = crate::view::assemble(app);
        terminal.draw(|f| draw(f, &screen)).unwrap();
    }

    pub(super) fn config_row(
        view: crate::view::ConfigRowView,
        control: crate::view::ConfigControl,
    ) -> crate::view::ConfigRow {
        crate::view::ConfigRow { view, control }
    }

    pub(super) fn project_choices(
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

    /// Render `app` at 100×24 and return the screen's text.
    pub(super) fn frame_text(app: &mut App) -> String {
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

    pub(super) fn buffer_row_string(buffer: &Buffer, y: u16) -> String {
        let area = buffer.area();
        (area.left()..area.right())
            .map(|x| buffer[(x, y)].symbol().to_string())
            .collect()
    }

    pub(super) fn find_row_containing(buffer: &Buffer, needle: &str) -> u16 {
        let area = buffer.area();
        for y in area.top()..area.bottom() {
            if buffer_row_string(buffer, y).contains(needle) {
                return y;
            }
        }
        panic!("buffer has no row containing {needle:?}: {buffer:?}");
    }

    pub(super) fn find_cell_sequence(buffer: &Buffer, y: u16, chars: &[&str]) -> u16 {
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
    fn test_format_size() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1024), "1.0 KB");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1048576), "1.0 MB");
        assert_eq!(format_size(1073741824), "1.0 GB");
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
