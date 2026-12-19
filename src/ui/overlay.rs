//! What paints over a Screen: the Command Palette, the confirm dialog, and
//! clearing the cells beneath either without splitting a wide character,
//! with geometry from `layout` and content from the borrowed views
//! (ADR-0001).

use super::*;

/// Shown in place of the list when the query matches nothing. Non-selectable.
pub const PALETTE_NO_MATCH: &str = "No matching commands";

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
    use crate::app::{App, FlatRow};
    use crate::commands::CommandEntry;
    use crate::layout::PALETTE_MAX_WIDTH;
    use crate::ui::tests::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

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
                action: crate::app::ConfirmAction::SaveStagedThen,
            },
            crate::app::ConfirmChoice {
                key: 'd',
                label: "Discard".to_string(),
                action: crate::app::ConfirmAction::DiscardStagedThen,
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
}
