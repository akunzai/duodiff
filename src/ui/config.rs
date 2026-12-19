//! The Config Screen's painting: the settings list with its context title,
//! and the exclusion editor over it, with geometry from `layout` and content
//! from the borrowed `ConfigView` (ADR-0001).

use super::*;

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
pub(super) fn draw_config_screen(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, ViewMode};
    use crate::ui::tests::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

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
}
