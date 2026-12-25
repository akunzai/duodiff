//! On-screen key hints as lines whose parts know what a click on them does.
//!
//! The painter in `ui` draws these lines and `layout::hit_test` resolves a
//! column against the same ones, so a hint is clickable exactly where it is
//! painted.

use crate::commands::Command;
use crate::theme::Theme;
use crate::ui::{spinner_char, text_input_spans};
use crate::view::{FooterRow, FooterView};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};

/// What clicking a hint does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    Run(Command),
    OpenPalette,
    ClearFilter,
    /// The key the hint names, in the input mode that shows it.
    Press(KeyEvent),
}

impl Hint {
    fn press(code: KeyCode) -> Self {
        Self::Press(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn ctrl(c: char) -> Self {
        Self::Press(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }
}

/// A left-aligned line of text, some of it clickable.
#[derive(Clone, Debug, Default)]
pub struct HintLine<'a> {
    parts: Vec<(Span<'a>, Option<Hint>)>,
}

impl<'a> HintLine<'a> {
    fn text(&mut self, span: impl Into<Span<'a>>) {
        self.parts.push((span.into(), None));
    }

    fn hint(&mut self, span: impl Into<Span<'a>>, hint: Hint) {
        self.parts.push((span.into(), Some(hint)));
    }

    fn width(&self) -> usize {
        self.parts
            .iter()
            .map(|(span, _)| crate::wrap::display_width(&span.content))
            .sum()
    }

    /// The hint painted `column` columns into the line.
    pub fn at(&self, column: u16) -> Option<Hint> {
        let mut end = 0;
        self.parts
            .iter()
            .find(|(span, _)| {
                end += crate::wrap::display_width(&span.content);
                usize::from(column) < end
            })
            .and_then(|(_, hint)| *hint)
    }

    /// `(command, label)` hints, each keyed from the keymap; a command with no
    /// key drops out rather than showing a stale or empty key cell (Issue #339).
    fn commands(
        &mut self,
        keymap: &crate::keymap::Keymap,
        items: &[(Command, &'static str)],
        color: Color,
    ) {
        let bound = items
            .iter()
            .filter_map(|(command, label)| Some((*command, keymap.first_key(*command)?, *label)));
        for (i, (command, key, label)) in bound.enumerate() {
            if i > 0 {
                self.text("  ·  ");
            }
            let hint = Hint::Run(command);
            self.hint(
                Span::styled(format!(" {key} "), Style::default().fg(color).bold()),
                hint,
            );
            self.hint(label, hint);
        }
    }
}

impl<'a> From<HintLine<'a>> for Line<'a> {
    fn from(line: HintLine<'a>) -> Self {
        Line::from_iter(line.parts.into_iter().map(|(span, _)| span))
    }
}

/// A footer row that carries hints, `width` columns wide; empty for a row that
/// only reports something.
pub fn footer_row<'a>(row: &FooterRow<'a>, view: &FooterView<'a>, width: usize) -> HintLine<'a> {
    let theme = view.theme;
    let mut line = HintLine::default();
    match row {
        FooterRow::FilterInput { input, diffs_only } => {
            line.text(Span::styled(
                " Filter: ",
                Style::default().fg(theme.warn).bold(),
            ));
            for span in text_input_spans(input, Style::default().fg(theme.warn)) {
                line.text(span);
            }
            if *diffs_only {
                line.text(Span::styled(
                    "  [diffs only]",
                    Style::default().fg(theme.accent),
                ));
            }

            // Add filter hints with complete-unit truncation based on available width
            let prefix_w = 9; // " Filter: "
            let input_w = crate::wrap::display_width(input) + 1; // +1 for cursor
            let badge_w = if *diffs_only { 14 } else { 0 }; // "  [diffs only]"
            let avail = width.saturating_sub(prefix_w + input_w + badge_w);
            let shown = match avail {
                46.. => 3,
                26.. => 2,
                13.. => 1,
                _ => 0,
            };
            let hints = [
                ("Enter:apply", Hint::press(KeyCode::Enter)),
                ("Esc:cancel", Hint::press(KeyCode::Esc)),
                ("Ctrl+f:diffs only", Hint::ctrl('f')),
            ];
            let dim = Style::default().fg(theme.dim);
            for (i, (label, hint)) in hints.into_iter().take(shown).enumerate() {
                line.text(Span::styled(if i == 0 { "  " } else { " · " }, dim));
                line.hint(Span::styled(label, dim), hint);
            }
        }
        FooterRow::Filter {
            pattern,
            diffs_only,
        } => {
            line.text(Span::styled(
                " Filter: ",
                Style::default().fg(theme.warn).bold(),
            ));
            line.text(*pattern);
            // `Esc`/`Backspace` clear the committed filter directly in the adapter and
            // stay literal; `/` re-opens it and names the Filter command's real key.
            let dim = Style::default().fg(theme.dim);
            line.text(Span::styled("  (", dim));
            if let Some(key) = view.keymap.key_phrase(Command::Filter) {
                line.hint(
                    Span::styled(format!("{key}:edit"), dim),
                    Hint::Run(Command::Filter),
                );
                line.text(Span::styled(", ", dim));
            }
            line.hint(Span::styled("Esc/Backspace:clear", dim), Hint::ClearFilter);
            line.text(Span::styled(")", dim));
            if *diffs_only {
                line.text(Span::styled(
                    "  [diffs only]",
                    Style::default().fg(theme.accent),
                ));
            }
        }
        FooterRow::Staged { can_undo } => {
            let mut items = vec![(Command::SaveStaged, "save")];
            if *can_undo {
                items.push((Command::UndoStaged, "undo"));
            }
            items.push((Command::Back, "back"));
            line.commands(view.keymap, &items, theme.warn);
        }
        FooterRow::LoadingFileDiff {
            seconds,
            spinner_frame,
        } => {
            let dim = Style::default().fg(theme.dim);
            line.text(Span::styled(
                format!(
                    " {} Loading file diff… ({seconds}s) · ",
                    spinner_char(*spinner_frame)
                ),
                dim,
            ));
            line.hint(
                Span::styled(format!("{} Back", view.keymap.hint(Command::Back)), dim),
                Hint::Run(Command::Back),
            );
        }
        FooterRow::Palette {
            actions,
            right_click,
        } => {
            // What does not fit goes in this order: naming right-click, the
            // palette's second key, then actions from the right. The palette
            // stays, since it lists them all.
            let build = |actions: &[_], both_keys: bool, right_click: bool| {
                let mut line = HintLine::default();
                line.commands(view.keymap, actions, theme.accent);
                if !line.parts.is_empty() {
                    line.text("  ·  ");
                }
                let key = Style::default().fg(theme.accent).bold();
                line.hint(Span::styled(" ; ", key), Hint::OpenPalette);
                if both_keys {
                    line.hint("or", Hint::OpenPalette);
                    line.hint(Span::styled(" Ctrl+p ", key), Hint::OpenPalette);
                }
                line.hint("Command Palette", Hint::OpenPalette);
                if right_click {
                    line.text("  ·  right-click anywhere");
                }
                line
            };
            line = build(actions, true, *right_click);
            if line.width() > width {
                line = build(actions, true, false);
            }
            let mut shown = actions.len();
            while line.width() > width && !actions.is_empty() {
                line = build(&actions[..shown], false, false);
                if shown == 0 {
                    break;
                }
                shown -= 1;
            }
        }
        FooterRow::Toast { .. }
        | FooterRow::Detail(_)
        | FooterRow::Summary(_)
        | FooterRow::Scanning { .. }
        | FooterRow::Update { .. } => {}
    }
    line
}

/// The exclusion editor's keys, for its rule list or for the rule being typed.
pub fn exclusion_editor(editing: bool, theme: Theme) -> HintLine<'static> {
    let hints: &[(&'static str, &'static str, Hint)] = if editing {
        &[
            ("⏎", "  confirm", Hint::press(KeyCode::Enter)),
            ("Esc", "  abort", Hint::press(KeyCode::Esc)),
        ]
    } else {
        &[
            ("a", " +", Hint::press(KeyCode::Char('a'))),
            ("⏎", " ✎", Hint::press(KeyCode::Enter)),
            ("d", " −", Hint::press(KeyCode::Char('d'))),
            ("r", " ↺", Hint::press(KeyCode::Char('r'))),
            ("J", "", Hint::press(KeyCode::Char('J'))),
            ("K", " ↕", Hint::press(KeyCode::Char('K'))),
            ("^s", " ✓", Hint::ctrl('s')),
            ("Esc", "", Hint::press(KeyCode::Esc)),
        ]
    };
    let key_style = Style::default().fg(theme.accent).bold();
    let mut line = HintLine::default();
    for (i, (key, label, hint)) in hints.iter().enumerate() {
        match *key {
            _ if i == 0 => {}
            // `J` and `K` share one label but are two buttons.
            "K" => line.text(Span::styled("/", key_style)),
            _ => line.text("  ·  "),
        }
        line.hint(Span::styled(*key, key_style), *hint);
        line.hint(*label, *hint);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A narrow footer gives up right-click, then the palette's second key,
    /// then actions from the right, but never the palette itself.
    #[test]
    fn the_palette_row_drops_what_does_not_fit_from_the_right() {
        let keymap = crate::keymap::Keymap::default();
        let view = FooterView {
            rows: Vec::new(),
            theme: Theme::DARK,
            install_method: &crate::upgrade::InstallMethod::Standalone,
            keymap: &keymap,
        };
        let row = FooterRow::Palette {
            actions: vec![(Command::BuiltinDiff, "Diff"), (Command::Filter, "Filter")],
            right_click: true,
        };
        let actions = " Enter Diff  ·   / Filter  ·  ";
        for (width, expected) in [
            (
                100,
                format!("{actions} ; or Ctrl+p Command Palette  ·  right-click anywhere"),
            ),
            (60, format!("{actions} ; or Ctrl+p Command Palette")),
            (50, format!("{actions} ; Command Palette")),
            (40, " Enter Diff  ·   ; Command Palette".to_string()),
            (20, " ; Command Palette".to_string()),
        ] {
            let line = Line::from(footer_row(&row, &view, width));
            assert_eq!(line.to_string(), expected, "at width {width}");
        }
    }
}
