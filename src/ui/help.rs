//! The Help Screen's painting: the topic index and a topic's body, with
//! geometry from `layout` and content from the borrowed `HelpView`
//! (ADR-0001).

use super::*;

/// Render the Help screen.
///
/// Shell: top bar + footer. Body paints through [`draw_help_content`].
pub(super) fn draw_help_screen(
    f: &mut Frame,
    top_bar: &TopBarView,
    view: &crate::view::HelpScreenView<'_>,
) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, ViewMode};
    use crate::ui::tests::*;
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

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
                actions: Vec::new(),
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
}
