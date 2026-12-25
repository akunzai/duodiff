//! Keyboard and mouse input routing for the TUI event loop.
use crate::app::{self, App, Overlay};
#[cfg(test)]
use crate::event::AppEvent;
use crate::hints::Hint;
use crate::keymap::{Gesture, KeyAction};
use crate::side::Side;
use crate::view::PopupView;
use crossterm::event::{KeyCode, KeyEvent, MouseEvent, MouseEventKind};
use ratatui::Terminal;

fn present_command_outcome(app: &mut App, outcome: crate::commands::Outcome) {
    match outcome {
        crate::commands::Outcome::Message { text } => app.set_status(text, false),
        // Unavailability is informational: the Command was refused before any
        // effect ran, so it is not styled as an error (Issue #282).
        crate::commands::Outcome::Unavailable { message } => app.set_status(message, false),
        crate::commands::Outcome::Failed { message } => app.set_status(message, true),
        crate::commands::Outcome::Completed | crate::commands::Outcome::ExitRequested => {}
    }
}

/// Run one Command and show its outcome on the screen the gesture came from.
fn run_command<B: ratatui::backend::Backend>(
    command: crate::commands::Command,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    let outcome = commands.execute(app, crate::commands::Invocation::Command(command), terminal)?;
    present_command_outcome(app, outcome);
    Ok(())
}

/// Run a top bar link's Command, but only where the active screen offers it.
///
/// The links are chrome drawn on every screen, so clicking the one naming the
/// screen you are already on stays the no-op it has always been rather than
/// reporting that the Command does not apply here.
fn run_top_bar_link<B: ratatui::backend::Backend>(
    command: crate::commands::Command,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    if commands
        .inventory(app)
        .iter()
        .any(|entry| entry.command == command)
    {
        run_command(command, app, terminal, commands)?;
    }
    Ok(())
}

/// Run the Command a Command Palette row names.
///
/// The popup closes on anything but a refusal: a Command that could not run
/// leaves the inventory open so the user can pick another one instead of
/// reopening the palette (Issue #239).
fn run_palette_command<B: ratatui::backend::Backend>(
    command: crate::commands::Command,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    let outcome = commands.execute(app, crate::commands::Invocation::Command(command), terminal)?;
    let unavailable = matches!(&outcome, crate::commands::Outcome::Unavailable { .. });
    present_command_outcome(app, outcome);
    if !unavailable {
        app.palette_mut().close();
    }
    Ok(())
}

/// Handle a key press.
#[cfg(test)]
pub async fn handle_key<B: ratatui::backend::Backend>(
    key: KeyEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    let mut commands = crate::commands::Commands::new(tx.clone());
    handle_key_with_commands(key, app, terminal, &mut commands).await
}

pub async fn handle_key_with_commands<B: ratatui::backend::Backend>(
    key: KeyEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    // An open overlay traps every key before any shortcut or the Screen below
    // sees it.
    match app.overlay() {
        Some(Overlay::Confirm) => return confirm_key(key, app, terminal, commands),
        Some(Overlay::ExclusionEditor) => {
            app.exclusion_editor_key(key);
            return Ok(());
        }
        Some(Overlay::Palette) => return palette_key(key, app, terminal, commands),
        None => {}
    }

    // The filter bar keeps complete input capture while it is open: every
    // printable character — `;` and the global bindings' keys included — is
    // typed into the query (Issues #236, #239).
    if app.view_mode() == app::ViewMode::DirectoryTree && app.directory_tree().active() {
        match key.code {
            KeyCode::Esc => {
                app.directory_tree_mut().cancel();
            }
            KeyCode::Enter => {
                app.directory_tree_mut().commit();
            }
            // Diffs-only lives on a modifier chord so that plain `f` — and
            // every other unmodified printable character — reaches the
            // query. Filtering for `config`, `footer`, or `Fast` was
            // otherwise impossible (Issue #236).
            KeyCode::Char('f')
                if key
                    .modifiers
                    .contains(crossterm::event::KeyModifiers::CONTROL) =>
            {
                app.directory_tree_mut().toggle_diffs_only();
            }
            _ => {
                app.directory_tree_mut().input_mut().apply_edit(key.code);
            }
        }
        return Ok(());
    }

    // Focused on the inline panel, File Diff's keys answer first and the
    // Directory Tree's the rest (ADR-0008).
    let action = app
        .keymap()
        .action_for_key(app.input_screen(), &key)
        .or_else(|| app.keymap().action_for_key(app.view_mode(), &key));

    // Keys taken only in some states, so they stay bindable otherwise.
    match app.view_mode() {
        app::ViewMode::DirectoryTree => {
            let filter_applied =
                !app.directory_tree().pattern().is_empty() || app.directory_tree().diffs_only();
            match key.code {
                // Esc is layered: while a filter is applied it is the natural
                // "cancel / clear" gesture, so it must clear the filter rather
                // than fall through to the least reversible action available.
                // Only with nothing left to dismiss does it quit (Issue #233).
                // Focused on the inline panel, Esc is its Back first.
                KeyCode::Esc | KeyCode::Backspace
                    if filter_applied && !app.inline_panel_focused() =>
                {
                    app.directory_tree_mut().clear();
                    return Ok(());
                }
                KeyCode::Enter if app.selected_row().is_some_and(|row| row.is_dir()) => {
                    toggle_selected_directory(app, terminal, commands)?;
                    return Ok(());
                }
                // `Tab`'s reverse, which terminals report as its own key;
                // not bindable, as `Tab`'s Command is.
                KeyCode::BackTab => {
                    app.cycle_tree_focus(false);
                    return Ok(());
                }
                _ => {}
            }
        }
        app::ViewMode::Help => match key.code {
            KeyCode::Enter if app.help().index_open() => {
                let idx = app.help().index_sel();
                app.help_mut().select_topic_by_index(idx);
                return Ok(());
            }
            KeyCode::Tab if !app.help().index_open() => {
                app.help_mut().open_index();
                return Ok(());
            }
            _ => {}
        },
        app::ViewMode::FileDiff | app::ViewMode::ConfigMenu => {}
    }

    match action {
        Some(KeyAction::Gesture(gesture)) => run_gesture(gesture, app, terminal, commands)?,
        Some(KeyAction::Command(command)) => run_command(command, app, terminal, commands)?,
        None => {}
    }
    Ok(())
}

/// Carry out `gesture` on the current screen. The table in `keymap` decides
/// which gestures a screen has; a pairing it never produces does nothing.
fn run_gesture<B: ratatui::backend::Backend>(
    gesture: Gesture,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    use app::ConfigGesture;
    use app::ViewMode::{ConfigMenu, DirectoryTree, FileDiff, Help};
    match (app.input_screen(), gesture) {
        (_, Gesture::OpenPalette) => app.open_palette(),
        (DirectoryTree, Gesture::MoveDown) => app.directory_tree_mut().select_next(),
        (DirectoryTree, Gesture::MoveUp) => app.directory_tree_mut().select_prev(),
        (DirectoryTree, Gesture::PageDown) => app.directory_tree_mut().page_down(),
        (DirectoryTree, Gesture::PageUp) => app.directory_tree_mut().page_up(),
        // Space on a file row has nothing to expand.
        (DirectoryTree, Gesture::Toggle) => {
            if app.selected_row().is_some_and(|row| row.is_dir()) {
                toggle_selected_directory(app, terminal, commands)?;
            }
        }
        (FileDiff, Gesture::MoveDown) => app.diff_mut().scroll_down(),
        (FileDiff, Gesture::MoveUp) => app.diff_mut().scroll_up(),
        (FileDiff, Gesture::PageDown) => app.diff_mut().page_down(),
        (FileDiff, Gesture::PageUp) => app.diff_mut().page_up(),
        (FileDiff, Gesture::ScrollLeft) => app.diff_mut().h_scroll_left(),
        (FileDiff, Gesture::ScrollRight) => app.diff_mut().h_scroll_right(),
        (ConfigMenu, Gesture::MoveDown) => app.config_gesture(ConfigGesture::MoveDown),
        (ConfigMenu, Gesture::MoveUp) => app.config_gesture(ConfigGesture::MoveUp),
        (ConfigMenu, Gesture::Activate) => app.config_gesture(ConfigGesture::Activate),
        (ConfigMenu, Gesture::Decrease) => app.config_gesture(ConfigGesture::Decrease),
        (ConfigMenu, Gesture::Increase) => app.config_gesture(ConfigGesture::Increase),
        (Help, Gesture::MoveDown) => app.help_mut().move_down(),
        (Help, Gesture::MoveUp) => app.help_mut().move_up(),
        (Help, Gesture::SelectTopic(idx)) => {
            app.help_mut().select_topic_by_index(idx);
        }
        _ => {}
    }
    Ok(())
}

/// Space, and Enter on a directory, are toggle gestures: the adapter reads the
/// current state and picks the explicit Expand or Collapse target, because
/// there is no toggle Command to invoke (ADR-0003).
fn toggle_selected_directory<B: ratatui::backend::Backend>(
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    let command = if app.selected_row().is_some_and(|row| row.is_expanded) {
        crate::commands::Command::Collapse
    } else {
        crate::commands::Command::Expand
    };
    run_command(command, app, terminal, commands)
}

/// Handle a mouse event.
#[cfg(test)]
pub async fn handle_mouse<B: ratatui::backend::Backend>(
    mouse: MouseEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    tx: tokio::sync::mpsc::Sender<AppEvent>,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    let mut commands = crate::commands::Commands::new(tx.clone());
    handle_mouse_with_commands(mouse, app, terminal, &mut commands).await
}

/// Answer the open confirmation.
fn confirm_key<B: ratatui::backend::Backend>(
    key: KeyEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    if app.swallow_key() {
        return Ok(());
    }
    if let Some(modal) = app.confirm_modal() {
        // Enter takes the first, most affirmative choice; Esc takes Cancel;
        // a typed letter takes the matching choice (Issue #235).
        let chosen = match key.code {
            KeyCode::Enter => modal.default_action(),
            KeyCode::Esc => modal.cancel_action(),
            KeyCode::Char(c) => modal.action_for_key(c),
            _ => None,
        };
        if let Some(action) = chosen {
            let outcome = commands.execute(
                app,
                crate::commands::Invocation::Confirmation(action),
                terminal,
            )?;
            present_command_outcome(app, outcome);
        }
    }
    Ok(())
}

/// The one Command Palette traps input while open: plain characters always
/// edit the query (so `j`, `k`, and `;` are searchable), arrows move the
/// selection, Enter runs the selected action, and there is no single-character
/// immediate execution any more (Issue #239).
fn palette_key<B: ratatui::backend::Backend>(
    key: KeyEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    if key.code == KeyCode::Char('p')
        && key
            .modifiers
            .contains(crossterm::event::KeyModifiers::CONTROL)
    {
        // Ctrl+p toggles the open palette closed.
        app.palette_mut().close();
        return Ok(());
    }
    match key.code {
        KeyCode::Esc => {
            app.palette_mut().close();
        }
        KeyCode::Down => {
            app.palette_mut().select_next();
        }
        KeyCode::Up => {
            app.palette_mut().select_prev();
        }
        KeyCode::Enter => {
            let selected = app.palette().selected_idx();
            if let Some(entry) = app.palette().items().get(selected).cloned() {
                run_palette_command(entry.command, app, terminal, commands)?;
            }
        }
        KeyCode::Backspace => {
            app.palette_backspace();
        }
        KeyCode::Char(c)
            if !key
                .modifiers
                .contains(crossterm::event::KeyModifiers::CONTROL) =>
        {
            app.palette_type_char(c);
        }
        _ => {}
    }
    Ok(())
}

/// What a click can land on: the screen, and what is open or being typed on
/// it. When it changes, other buttons are under the pointer.
fn click_surface(app: &App) -> impl PartialEq {
    let tree = app.directory_tree();
    (
        app.view_mode(),
        app.overlay(),
        app.config()
            .exclusion_editor()
            .map(|editor| editor.editing()),
        tree.active(),
        tree.pattern().is_empty() && !tree.diffs_only(),
    )
}

/// What `mouse` points at on the screen as it stands now.
fn target_under<B: ratatui::backend::Backend>(
    mouse: MouseEvent,
    app: &App,
    terminal: &Terminal<B>,
) -> Option<crate::layout::HitTarget> {
    let size = terminal.size().ok()?;
    let area = ratatui::prelude::Rect::new(0, 0, size.width, size.height);
    let mut screen = crate::view::assemble(app);
    // A right click targets the screen beneath the palette, so the
    // inventory it reopens is built for the pointed row (Issue #239).
    if mouse.kind == MouseEventKind::Down(crossterm::event::MouseButton::Right) {
        screen.popup = screen
            .popup
            .filter(|popup| !matches!(popup, PopupView::Palette(_)));
    }
    crate::layout::hit_test(&screen, area, mouse.column, mouse.row)
}

/// Handle a mouse event. A left click that puts something else under the
/// pointer, or changes what a click there means, swallows the next one if it
/// follows at once: that is the rest of a double-click, not aimed at what just
/// appeared.
pub async fn handle_mouse_with_commands<B: ratatui::backend::Backend>(
    mouse: MouseEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    app.move_pointer(ratatui::layout::Position::new(mouse.column, mouse.row));
    if mouse.kind != MouseEventKind::Down(crossterm::event::MouseButton::Left) {
        return dispatch_mouse(mouse, app, terminal, commands).await;
    }
    if app.click_guarded() {
        return Ok(());
    }
    let before = (click_surface(app), target_under(mouse, app, terminal));
    dispatch_mouse(mouse, app, terminal, commands).await?;
    if (click_surface(app), target_under(mouse, app, terminal)) != before {
        app.guard_clicks();
    }
    Ok(())
}

async fn dispatch_mouse<B: ratatui::backend::Backend>(
    mouse: MouseEvent,
    app: &mut App,
    terminal: &mut Terminal<B>,
    commands: &mut crate::commands::Commands,
) -> Result<(), Box<dyn std::error::Error>>
where
    B::Error: 'static,
{
    use crate::layout::HitTarget;

    // Only presses and the wheel act; motion, drags, and releases arrive on
    // every pointer move, so they return before assembling a frame.
    if !matches!(
        mouse.kind,
        MouseEventKind::Down(_) | MouseEventKind::ScrollDown | MouseEventKind::ScrollUp
    ) {
        return Ok(());
    }
    let hit = target_under(mouse, app, terminal);

    if hit == Some(HitTarget::Loading) {
        return Ok(());
    }

    // Confirm captures the mouse as handle_key captures keys: only its close
    // button and choices act.
    if app.overlay() == Some(Overlay::Confirm) {
        let left_click = mouse.kind == MouseEventKind::Down(crossterm::event::MouseButton::Left);
        let chosen = match hit {
            Some(HitTarget::ConfirmClose) => Some(app::ConfirmAction::Cancel),
            Some(HitTarget::ConfirmChoice(idx)) => app
                .confirm_modal()
                .and_then(|modal| modal.choices.get(idx))
                .map(|choice| choice.action.clone()),
            _ => None,
        };
        if let Some(action) = chosen.filter(|_| left_click) {
            let outcome = commands.execute(
                app,
                crate::commands::Invocation::Confirmation(action),
                terminal,
            )?;
            present_command_outcome(app, outcome);
        }
        return Ok(());
    }

    // So does the exclusion editor, whose hints press the keys they name. The
    // wheel moves between rules, but leaves alone one being typed.
    if let Some(editor) = app.config().exclusion_editor() {
        let step = |code| KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);
        match mouse.kind {
            MouseEventKind::ScrollDown if !editor.editing() => {
                app.exclusion_editor_key(step(KeyCode::Down));
            }
            MouseEventKind::ScrollUp if !editor.editing() => {
                app.exclusion_editor_key(step(KeyCode::Up));
            }
            MouseEventKind::Down(crossterm::event::MouseButton::Left) => match hit {
                Some(HitTarget::Hint(Hint::Press(key))) => app.exclusion_editor_key(key),
                Some(HitTarget::ExclusionRow(idx)) => app.click_exclusion(idx),
                _ => {}
            },
            _ => {}
        }
        return Ok(());
    }

    match mouse.kind {
        MouseEventKind::Down(crossterm::event::MouseButton::Left) => match hit {
            Some(HitTarget::Hint(hint)) => match hint {
                Hint::Run(command) => run_command(command, app, terminal, commands)?,
                Hint::OpenPalette => app.open_palette(),
                Hint::ClearFilter => app.directory_tree_mut().clear(),
                Hint::Press(key) => {
                    handle_key_with_commands(key, app, terminal, commands).await?;
                }
            },
            Some(HitTarget::TopBarLink(command)) => {
                app.palette_mut().close();
                run_top_bar_link(command, app, terminal, commands)?;
            }
            Some(HitTarget::PaletteOutside | HitTarget::PaletteClose) => {
                app.palette_mut().close();
            }
            Some(HitTarget::PaletteItem(idx)) => {
                if let Some(entry) = app.palette().items().get(idx).cloned() {
                    run_palette_command(entry.command, app, terminal, commands)?;
                }
            }
            // Same dirty gate as `q` / `Esc` and the palette's Back.
            Some(HitTarget::ScreenClose) => {
                run_command(crate::commands::Command::Back, app, terminal, commands)?;
            }
            Some(HitTarget::InlinePanel) => app.focus_inline_panel(),
            // One click picks the change block; a double-click takes the side
            // it lands on, staging that block over the other side.
            Some(HitTarget::DiffLine(side, line)) => {
                if app.view_mode() == app::ViewMode::DirectoryTree {
                    app.focus_inline_panel();
                }
                if let Some(hunk) = app.diff_mut().select_hunk_at(line) {
                    if app.note_hunk_click(side, hunk) {
                        let command = match side {
                            Side::Left => crate::commands::Command::StageLeftToRight,
                            Side::Right => crate::commands::Command::StageRightToLeft,
                        };
                        run_command(command, app, terminal, commands)?;
                        // Another block may be under the pointer now.
                        app.guard_clicks();
                    }
                }
            }
            // The second click of a double-click would only undo the first.
            Some(HitTarget::TreeMarker(idx)) => {
                app.leave_inline_panel();
                if app.directory_tree_mut().select_row_at(idx)
                    && !app.directory_tree_mut().note_click(idx, true)
                {
                    toggle_selected_directory(app, terminal, commands)?;
                }
            }
            Some(HitTarget::TreeRow(idx)) => {
                app.leave_inline_panel();
                if app.directory_tree_mut().select_row_at(idx)
                    && app.directory_tree_mut().note_click(idx, false)
                {
                    let row = app.selected_row().unwrap();
                    let command = if !row.is_dir() {
                        crate::commands::Command::BuiltinDiff
                    } else if row.is_expanded {
                        crate::commands::Command::Collapse
                    } else {
                        crate::commands::Command::Expand
                    };
                    run_command(command, app, terminal, commands)?;
                }
            }
            Some(HitTarget::ConfigRow(idx)) => {
                app.config_gesture(app::ConfigGesture::Click(idx));
            }
            Some(HitTarget::HelpTopic(idx)) => {
                app.help_mut().select_topic_by_index(idx);
            }
            Some(HitTarget::RepositoryLink) => {
                run_command(
                    crate::commands::Command::OpenRepository,
                    app,
                    terminal,
                    commands,
                )?;
            }
            Some(
                HitTarget::Palette
                | HitTarget::Modal
                | HitTarget::ConfirmClose
                | HitTarget::ConfirmChoice(_)
                | HitTarget::ExclusionRow(_)
                | HitTarget::Loading,
            )
            | None => {}
        },
        MouseEventKind::Down(crossterm::event::MouseButton::Right) => {
            // Select the pointed row first so the inventory is built for it,
            // then open the palette regardless of whether the click landed on
            // a row at all (Issue #239).
            if let Some(HitTarget::TreeRow(idx) | HitTarget::TreeMarker(idx)) = hit {
                app.directory_tree_mut().select_row_at(idx);
            }
            app.open_palette();
        }
        MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
            let down = mouse.kind == MouseEventKind::ScrollDown;
            if app.overlay() == Some(Overlay::Palette) {
                if down {
                    app.palette_mut().select_next();
                } else {
                    app.palette_mut().select_prev();
                }
                return Ok(());
            }
            let over_panel = matches!(hit, Some(HitTarget::InlinePanel | HitTarget::DiffLine(..)));
            match (app.view_mode(), down) {
                // The wheel scrolls what it is over, focused or not.
                (app::ViewMode::DirectoryTree, true) if over_panel => app.diff_mut().scroll_down(),
                (app::ViewMode::DirectoryTree, false) if over_panel => app.diff_mut().scroll_up(),
                (app::ViewMode::DirectoryTree, true) => app.directory_tree_mut().select_next(),
                (app::ViewMode::DirectoryTree, false) => app.directory_tree_mut().select_prev(),
                (app::ViewMode::FileDiff, true) => app.diff_mut().scroll_down(),
                (app::ViewMode::FileDiff, false) => app.diff_mut().scroll_up(),
                (app::ViewMode::ConfigMenu, true) => {
                    app.config_gesture(app::ConfigGesture::WheelDown)
                }
                (app::ViewMode::ConfigMenu, false) => {
                    app.config_gesture(app::ConfigGesture::WheelUp)
                }
                (app::ViewMode::Help, true) => app.help_mut().move_down(),
                (app::ViewMode::Help, false) => app.help_mut().move_up(),
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Focused on the inline panel, `j` scrolls it, `Esc` returns focus to
    /// the tree before it would clear a filter or quit, and `Shift+Tab`
    /// cycles focus backward.
    #[tokio::test]
    async fn keys_follow_focus_on_the_inline_panel() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        for name in ["a.txt", "b.txt"] {
            std::fs::write(left.path().join(name), "keep\nleft\n").unwrap();
            std::fs::write(right.path().join(name), "keep\nright\n").unwrap();
        }
        let mut app = App::new(left.path().into(), right.path().into());
        let row = |name: &str| crate::app::FlatRow {
            relative_path: name.into(),
            name: name.into(),
            state: crate::diff::DiffState::DifferentSameTime,
            left: Some(crate::test_support::file_info(false)),
            right: Some(crate::test_support::file_info(false)),
            ..Default::default()
        };
        app.directory_tree_mut()
            .set_flat_rows(vec![row("a.txt"), row("b.txt")]);
        app.apply_filter();
        app.toggle_inline_file_diff();
        app.prepare_tree_viewport(20, true);
        app.sync_inline_file_diff();
        app.finish_file_diff_load();
        app.toggle_diff_show_full();
        app.diff_mut().set_frame(1, 80);
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        let press = |code| KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);

        handle_key(press(KeyCode::BackTab), &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(app.inline_panel_focused(), "Shift+Tab from the left pane");

        handle_key(
            press(KeyCode::Char('j')),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert_eq!(app.diff().scroll(), 1, "scrolled the panel");
        assert_eq!(app.directory_tree().selected_idx(), 0, "not the tree");

        app.directory_tree_mut().toggle_diffs_only();
        app.directory_tree_mut().commit();
        handle_key(press(KeyCode::Esc), &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(!app.inline_panel_focused());
        assert!(app.directory_tree().diffs_only(), "the filter stays");
        assert!(!app.should_quit());
    }

    #[tokio::test]
    async fn enter_shows_loading_before_any_file_read() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("note.txt"), "left\n").unwrap();
        std::fs::write(right.path().join("note.txt"), "right\n").unwrap();
        let mut app = App::new(left.path().into(), right.path().into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: "note.txt".into(),
                name: "note.txt".into(),
                left: Some(crate::test_support::file_info(false)),
                right: Some(crate::test_support::file_info(false)),
                ..Default::default()
            }]);
        app.apply_filter();
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        handle_key(
            KeyEvent::new(KeyCode::Enter, crossterm::event::KeyModifiers::NONE),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        terminal
            .draw(|f| crate::ui::draw(f, &crate::view::assemble(&app)))
            .unwrap();
        let screen: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(screen.contains("Loading file diff"), "{screen}");
        let center: String = (7..17)
            .flat_map(|y| (0..100).map(move |x| (x, y)))
            .map(|at| terminal.backend().buffer()[at].symbol())
            .collect();
        assert!(
            center.contains("Loading file diff"),
            "loading must appear in the center, not only the footer"
        );
        assert!(!screen.contains("Both files are identical"));
        assert!(
            app.diff().rows().is_empty(),
            "Enter must not read or diff files"
        );
        // A scan finishing during the read may remove the selected tree row.
        let scan = app.scan_mut().begin();
        app.apply_scan_result(scan, crate::test_support::dir_node("root"));
        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        terminal
            .draw(|f| crate::ui::draw(f, &crate::view::assemble(&app)))
            .unwrap();
        let screen: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            screen.contains("note.txt"),
            "File Diff must retain its opened pair across a scan"
        );
        handle_key(
            KeyEvent::new(KeyCode::Esc, crossterm::event::KeyModifiers::NONE),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert_eq!(app.view_mode(), crate::app::ViewMode::DirectoryTree);
    }

    #[tokio::test]
    async fn a_cancelled_load_cannot_replace_a_new_file_diff() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("note.txt"), "left\n").unwrap();
        std::fs::write(right.path().join("note.txt"), "right\n").unwrap();
        let mut app = App::new(left.path().into(), right.path().into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: "note.txt".into(),
                name: "note.txt".into(),
                left: Some(crate::test_support::file_info(false)),
                right: Some(crate::test_support::file_info(false)),
                ..Default::default()
            }]);
        app.apply_filter();
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let mut commands = crate::commands::Commands::new(tx.clone());
        let key = |code| KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);
        handle_key_with_commands(key(KeyCode::Enter), &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        let (started_tx, started_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        crate::app::file_diff_session::run_requests_with(&mut app, &tx, move |job| {
            started_tx.send(()).unwrap();
            release_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            job.load()
        });
        started_rx.await.unwrap();
        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        terminal
            .draw(|f| crate::ui::draw(f, &crate::view::assemble(&app)))
            .unwrap();
        let initial: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(initial.contains("⠋ Loading file diff… ("));
        assert!(!initial.contains("Both files are identical"));
        // The same animation tick the event loop applies; read remains blocked.
        app.scan_mut().tick();
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        terminal.backend_mut().resize(40, 12);
        terminal
            .resize(ratatui::layout::Rect::new(0, 0, 40, 12))
            .unwrap();
        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        terminal
            .draw(|f| crate::ui::draw(f, &crate::view::assemble(&app)))
            .unwrap();
        let screen: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect();
        assert!(
            screen.contains("⠙ Loading file diff… ("),
            "animation must advance at narrow widths"
        );
        let seconds: u64 = screen
            .split("Loading file diff… (")
            .nth(1)
            .unwrap()
            .split("s)")
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(
            seconds >= 1,
            "elapsed seconds must advance while the worker is blocked"
        );
        for entry in commands.inventory(&app) {
            if matches!(
                entry.command,
                crate::commands::Command::StageLeftToRight
                    | crate::commands::Command::SaveStaged
                    | crate::commands::Command::CopyLeftToRight
            ) {
                assert_eq!(
                    entry.disabled_reason.as_deref(),
                    Some("file diff is loading")
                );
            }
        }
        // An active blocking read must not keep Back from returning immediately.
        tokio::time::timeout(
            std::time::Duration::from_millis(100),
            handle_key_with_commands(key(KeyCode::Esc), &mut app, &mut terminal, &mut commands),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(app.view_mode(), crate::app::ViewMode::DirectoryTree);
        // Reopen with changed fixture bytes while the old read is still held.
        std::fs::write(left.path().join("note.txt"), "new left\n").unwrap();
        handle_key_with_commands(key(KeyCode::Enter), &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        crate::app::file_diff_session::run_requests(&mut app, &tx);
        let event = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let AppEvent::FileDiffLoaded { generation, result } = event else {
            panic!("expected diff result")
        };
        app.apply_file_diff_result(generation, result);
        assert!(!app.diff_loading().in_progress());
        assert!(app.diff().rows().iter().any(|row| row
            .left
            .as_ref()
            .is_some_and(|line| line.text == "new left\n")));
        let rows = app.diff().rows().to_vec();
        release_tx.send(()).unwrap();
        let event = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let AppEvent::FileDiffLoaded { generation, result } = event else {
            panic!("expected stale result")
        };
        app.apply_file_diff_result(generation, result);
        assert_eq!(app.view_mode(), crate::app::ViewMode::FileDiff);
        assert_eq!(app.diff().rows(), rows);
        assert!(
            app.status_toast().is_none(),
            "cancelled errors must be silent"
        );
    }

    /// A reload — after a save conflict, or after a copy between two files —
    /// reads on a worker: the event loop's request returns while the read is
    /// still held, and the result arrives as an event.
    #[tokio::test]
    async fn a_reload_reads_on_a_worker_not_the_ui_thread() {
        let dir = tempfile::tempdir().unwrap();
        let (left, right) = (dir.path().join("a.txt"), dir.path().join("b.txt"));
        std::fs::write(&left, "a\n").unwrap();
        std::fs::write(&right, "b\n").unwrap();
        let crate::target::ComparisonTarget::Files(pair, loaded) =
            crate::target::resolve(&left, &right).unwrap()
        else {
            panic!("two files resolve to a file pair");
        };
        let mut app = App::new(left.clone(), right.clone());
        app.open_file_pair(pair, loaded);
        std::fs::write(&right, "a\n").unwrap();

        app.reload_file_diff(None).unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(8);
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let ui = std::thread::current().id();
        crate::app::file_diff_session::run_requests_with(&mut app, &tx, move |job| {
            assert_ne!(std::thread::current().id(), ui, "read on the UI thread");
            release_rx
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            job.load()
        });
        assert!(app.diff_loading().in_progress());
        assert_eq!(app.diff().buffer(crate::side::Side::Right).lines, vec!["b"]);

        release_tx.send(()).unwrap();
        let event = tokio::time::timeout(std::time::Duration::from_secs(5), rx.recv())
            .await
            .unwrap()
            .unwrap();
        let AppEvent::FileDiffLoaded { generation, result } = event else {
            panic!("expected the reload's result");
        };
        assert!(result.is_ok(), "{:?}", result.err());
        app.apply_file_diff_result(generation, result);
        assert!(!app.diff_loading().in_progress());
        assert_eq!(app.diff().buffer(crate::side::Side::Right).lines, vec!["a"]);
    }

    #[tokio::test]
    async fn scan_popup_preserves_navigation_and_does_not_click_through() {
        let mut app = App::new("/left".into(), "/right".into());
        app.directory_tree_mut().set_flat_rows(
            (0..30)
                .map(|i| crate::test_support::flat_row(&format!("file-{i}")))
                .collect(),
        );
        app.apply_filter();
        app.scan_mut().begin();
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(100, 24)).unwrap();
        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        let mut commands = crate::commands::Commands::new(tx);
        for kind in [
            MouseEventKind::Down(crossterm::event::MouseButton::Left),
            MouseEventKind::Down(crossterm::event::MouseButton::Right),
            MouseEventKind::ScrollDown,
        ] {
            handle_mouse_with_commands(
                MouseEvent {
                    kind,
                    column: 50,
                    row: 12,
                    modifiers: crossterm::event::KeyModifiers::NONE,
                },
                &mut app,
                &mut terminal,
                &mut commands,
            )
            .await
            .unwrap();
            assert_eq!(app.directory_tree().selected_idx(), 0);
            assert!(!app.palette_visible());
        }
        let key = |c| KeyEvent::new(KeyCode::Char(c), crossterm::event::KeyModifiers::NONE);
        handle_key_with_commands(key('j'), &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        assert_eq!(
            app.directory_tree().selected_idx(),
            1,
            "progress is non-modal"
        );
        handle_key_with_commands(key(';'), &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        assert!(app.palette_visible());
        assert!(!loading_shown(&app));
        handle_key_with_commands(
            KeyEvent::new(KeyCode::Esc, crossterm::event::KeyModifiers::NONE),
            &mut app,
            &mut terminal,
            &mut commands,
        )
        .await
        .unwrap();
        assert!(loading_shown(&app));
        handle_key_with_commands(key('?'), &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        assert_eq!(app.view_mode(), crate::app::ViewMode::Help);
        assert!(!loading_shown(&app));
    }

    #[tokio::test]
    async fn test_filter_bar_edits_cjk_text_by_char_not_byte() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.directory_tree_mut().open();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        for c in "你好".chars() {
            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char(c),
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
        }
        assert_eq!(app.directory_tree().input(), "你好");

        // Backspace must remove the whole trailing CJK char, not one UTF-8 byte.
        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Backspace,
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert_eq!(app.directory_tree().input(), "你");
    }

    /// `App`'s keymap drives key dispatch: a remapped chord runs the
    /// remapped Command, and the old default chord no longer does
    /// (Issue #339).
    #[tokio::test]
    async fn test_a_remapped_keymap_drives_dispatch_through_handle_key() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // `x` opens Config — remapped from the default `C` in
        // `sample_remapped_keymap`.
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_keymap(crate::keymap::sample_remapped_keymap());
        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('x'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert_eq!(app.view_mode(), app::ViewMode::ConfigMenu);

        // The old default `C` no longer does.
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_keymap(crate::keymap::sample_remapped_keymap());
        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('C'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert_eq!(app.view_mode(), app::ViewMode::DirectoryTree);
    }

    #[tokio::test]
    async fn test_theme_toggle_key_from_directory_tree() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::seeded(PathBuf::from("left"), PathBuf::from("right"));
        assert_eq!(
            app.settings().saved().theme,
            crate::theme::ThemeChoice::Light
        );
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('T'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert_eq!(
            app.settings().saved().theme,
            crate::theme::ThemeChoice::Dark
        );

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('T'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert_eq!(
            app.settings().saved().theme,
            crate::theme::ThemeChoice::Light
        );
    }

    #[tokio::test]
    async fn test_theme_toggle_key_ignored_while_filtering() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_theme(crate::theme::ThemeChoice::Dark);
        app.directory_tree_mut().open();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('T'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();

        // 'T' should be typed into the filter input, not toggle the theme (and, since
        // no toggle happened, nothing was persisted to the shared config file either).
        assert_eq!(
            app.settings().saved().theme,
            crate::theme::ThemeChoice::Dark
        );
        assert_eq!(app.directory_tree().input(), "T");
    }

    #[tokio::test]
    async fn test_config_menu_mouse_scroll_navigates_and_adjusts_diff_context() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::seeded(PathBuf::from("left"), PathBuf::from("right"));
        app.set_view_mode(app::ViewMode::ConfigMenu);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Row layout depends on which external diff tools are detected on the test
        // machine's $PATH, so look up positions rather than hardcoding indices.
        let rows = app.config_rows();
        let mouse_idx = rows
            .iter()
            .position(|r| matches!(r, app::ConfigRowKind::Mouse))
            .unwrap();
        let theme_idx = rows
            .iter()
            .position(|r| matches!(r, app::ConfigRowKind::Theme))
            .unwrap();
        let diff_context_idx = rows
            .iter()
            .position(|r| matches!(r, app::ConfigRowKind::DiffContext))
            .unwrap();

        app.config_mut().set_selected_idx(mouse_idx);
        let scroll_down = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        let scroll_up = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::ScrollUp,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };

        handle_mouse(scroll_down, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.config().selected_idx(),
            theme_idx,
            "scroll down navigates to next selectable row"
        );

        handle_mouse(scroll_up, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.config().selected_idx(),
            mouse_idx,
            "scroll up navigates to previous selectable row"
        );

        // On the Diff context row, scroll adjusts the value instead of navigating.
        app.config_mut().set_selected_idx(diff_context_idx);
        assert_eq!(app.settings().saved().diff_context, 7);
        handle_mouse(scroll_up, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.settings().saved().diff_context,
            8,
            "scroll up increases diff context"
        );
        assert_eq!(
            app.config().selected_idx(),
            diff_context_idx,
            "diff context row stays selected"
        );

        handle_mouse(scroll_down, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        handle_mouse(scroll_down, &mut app, &mut terminal, tx)
            .await
            .unwrap();
        assert_eq!(
            app.settings().saved().diff_context,
            6,
            "scroll down decreases diff context"
        );
    }

    #[tokio::test]
    async fn test_help_mouse_scroll_moves_topic_body_and_index_selection() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_view_mode(app::ViewMode::Help);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        let scroll_down = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        let scroll_up = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::ScrollUp,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };

        // A topic longer than the screen, sized the way each frame does.
        app.help_mut().select_topic(app::HelpTopic::DirectoryTree);
        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());
        app.help_mut().set_index_open(false);
        app.help_mut().set_scroll(0);
        handle_mouse(scroll_down, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.help().scroll(),
            1,
            "scroll down advances the topic body"
        );
        handle_mouse(scroll_up, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(app.help().scroll(), 0, "scroll up rewinds the topic body");
        handle_mouse(scroll_up, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.help().scroll(),
            0,
            "scroll up saturates at 0, no underflow"
        );

        app.help_mut().set_index_open(true);
        app.help_mut().set_index_sel(0);
        handle_mouse(scroll_down, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.help().index_sel(),
            1,
            "scroll down moves the index selection"
        );
        handle_mouse(scroll_up, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.help().index_sel(),
            0,
            "scroll up moves the index selection back"
        );
        handle_mouse(scroll_up, &mut app, &mut terminal, tx)
            .await
            .unwrap();
        assert_eq!(
            app.help().index_sel(),
            app::HelpTopic::all().len() - 1,
            "scroll up wraps to the last topic"
        );
    }

    #[tokio::test]
    async fn test_palette_mouse_scroll_navigates_items_without_leaking_to_background() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.directory_tree_mut().set_flat_rows(vec![
            crate::app::FlatRow {
                depth: 0,
                relative_path: PathBuf::from("a.txt"),
                name: "a.txt".to_string(),
                state: crate::diff::DiffState::DifferentNewerLeft,
                left: None,
                right: None,
                ..Default::default()
            },
            crate::app::FlatRow {
                depth: 0,
                relative_path: PathBuf::from("b.txt"),
                name: "b.txt".to_string(),
                state: crate::diff::DiffState::DifferentNewerLeft,
                left: None,
                right: None,
                ..Default::default()
            },
        ]);
        app.apply_filter();
        app.directory_tree_mut().set_selected_idx(0);
        app.open_palette();
        app.palette_mut().set_items(vec![
            crate::commands::CommandEntry {
                key: "a".to_string(),
                label: "Action A".to_string(),
                command: crate::commands::Command::Help,
                disabled_reason: None,
            },
            crate::commands::CommandEntry {
                key: "b".to_string(),
                label: "Action B".to_string(),
                command: crate::commands::Command::Quit,
                disabled_reason: None,
            },
        ]);
        app.palette_mut().set_selected_idx(0);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        let scroll_down = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::ScrollDown,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        let scroll_up = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::ScrollUp,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };

        handle_mouse(scroll_down, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert_eq!(
            app.palette().selected_idx(),
            1,
            "scroll down navigates palette items"
        );
        assert_eq!(
            app.directory_tree().selected_idx(),
            0,
            "scroll must not leak through to the background directory tree"
        );

        handle_mouse(scroll_up, &mut app, &mut terminal, tx)
            .await
            .unwrap();
        assert_eq!(
            app.palette().selected_idx(),
            0,
            "scroll up navigates palette items back"
        );
        assert_eq!(
            app.directory_tree().selected_idx(),
            0,
            "scroll must not leak through to the background directory tree"
        );
    }

    #[tokio::test]
    async fn test_diff_right_arrow_clamps_to_synced_viewport_width_not_terminal_size() {
        use crate::diff_view::{DiffLine, DiffRow};
        use ratatui::backend::TestBackend;
        use ratatui::layout::Rect;
        use ratatui::Terminal;
        use similar::ChangeTag;

        // The TestBackend is much wider than the viewport synced below, so the
        // old `terminal.size().width / 2` formula and the real, layout-derived
        // content width disagree sharply. A regression back to deriving
        // the clamp from terminal size would land far past the value asserted
        // here.
        let backend = TestBackend::new(200, 24);
        let mut terminal = Terminal::new(backend).unwrap();

        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        app.diff_mut().set_rows(vec![DiffRow::from((
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "a".repeat(100),
            }),
            Some(DiffLine {
                tag: ChangeTag::Equal,
                text: "a".repeat(100),
            }),
        ))]);
        crate::view::prepare_frame(&mut app, Rect::new(0, 0, 40, 24));
        let expected_max_h_scroll = app.diff().max_h_scroll();
        assert_ne!(
            expected_max_h_scroll, 0,
            "test setup must produce a non-trivial clamp"
        );

        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        for _ in 0..(expected_max_h_scroll + 5) {
            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Right,
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
        }

        assert_eq!(
            app.diff().h_scroll(),
            expected_max_h_scroll,
            "Right-arrow must clamp to the synced viewport width, not the terminal's actual width"
        );
    }

    #[tokio::test]
    async fn test_confirm_modal_interception_identical_across_all_view_modes() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        for view_mode in [
            crate::app::ViewMode::DirectoryTree,
            crate::app::ViewMode::FileDiff,
            crate::app::ViewMode::ConfigMenu,
            crate::app::ViewMode::Help,
        ] {
            // 'n'/Esc must dismiss the modal and clear the pending action, rather
            // than falling through to that ViewMode's own Esc handling (e.g.
            // ConfigMenu's Esc normally navigates back to the Screen below it).
            let backend = TestBackend::new(80, 24);
            let mut terminal = Terminal::new(backend).unwrap();
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.set_view_mode(view_mode);
            app.request_confirm("prompt", crate::app::ConfirmAction::CopyLeftToRight);
            let (tx, _rx) = tokio::sync::mpsc::channel(8);

            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Esc,
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx,
            )
            .await
            .unwrap();

            assert!(
                app.confirm_modal().is_none(),
                "{view_mode:?}: Esc must dismiss the confirm modal and clear the pending action"
            );
            assert_eq!(
                app.view_mode(),
                view_mode,
                "{view_mode:?}: dismissing the modal must not itself change the view mode"
            );

            // 'y' must route through execute_confirm_action (which closes the modal
            // unconditionally) rather than that ViewMode's own 'y' handling. The
            // default app has an empty `filter().rows()`, so the confirmed action is
            // a no-op and never touches the filesystem — see `execute_confirm_action`.
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.set_view_mode(view_mode);
            app.request_confirm("prompt", crate::app::ConfirmAction::CopyLeftToRight);
            let (tx, _rx) = tokio::sync::mpsc::channel(8);

            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char('y'),
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx,
            )
            .await
            .unwrap();

            assert!(
                app.confirm_modal().is_none(),
                "{view_mode:?}: 'y' must route through execute_confirm_action"
            );
        }
    }

    #[tokio::test]
    async fn test_confirm_modal_interception_identical_across_all_view_modes_for_mouse() {
        use crate::diff_view::{DiffLine, DiffRow};
        use ratatui::backend::TestBackend;
        use ratatui::layout::Rect;
        use ratatui::Terminal;
        use similar::ChangeTag;

        // Top-bar Help button (row 0, columns width-7.. for an 80-wide terminal).
        // Reached by the same `mouse.row == 0` branch regardless of view_mode,
        // so a left click here would flip view_mode to Help if the modal
        // weren't intercepting it first.
        let top_bar_help_button = (75u16, 0u16);

        for view_mode in [
            crate::app::ViewMode::DirectoryTree,
            crate::app::ViewMode::FileDiff,
            crate::app::ViewMode::ConfigMenu,
            crate::app::ViewMode::Help,
        ] {
            // Scroll must be swallowed, not fall through to that ViewMode's own
            // scroll handling (tree selection, diff scroll, config/help scroll).
            let backend = TestBackend::new(80, 24);
            let mut terminal = Terminal::new(backend).unwrap();
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.set_view_mode(view_mode);

            // Set up state where a non-intercepted ScrollDown would visibly move
            // something, so the assertion below actually distinguishes
            // "swallowed" from "handled but happened to be a no-op".
            match view_mode {
                crate::app::ViewMode::DirectoryTree => {
                    app.directory_tree_mut().set_flat_rows(vec![
                        crate::app::FlatRow {
                            depth: 0,
                            relative_path: PathBuf::from("a.txt"),
                            name: "a.txt".to_string(),
                            state: crate::diff::DiffState::DifferentNewerLeft,
                            left: None,
                            right: None,
                            ..Default::default()
                        },
                        crate::app::FlatRow {
                            depth: 0,
                            relative_path: PathBuf::from("b.txt"),
                            name: "b.txt".to_string(),
                            state: crate::diff::DiffState::DifferentNewerLeft,
                            left: None,
                            right: None,
                            ..Default::default()
                        },
                    ]);
                    app.apply_filter();
                    app.directory_tree_mut().set_selected_idx(0);
                }
                crate::app::ViewMode::FileDiff => {
                    app.diff_mut().set_rows(
                        (0..50)
                            .map(|i| {
                                DiffRow::from((
                                    Some(DiffLine {
                                        tag: ChangeTag::Equal,
                                        text: format!("line {i}"),
                                    }),
                                    Some(DiffLine {
                                        tag: ChangeTag::Equal,
                                        text: format!("line {i}"),
                                    }),
                                ))
                            })
                            .collect(),
                    );
                    crate::view::prepare_frame(&mut app, Rect::new(0, 0, 80, 10));
                    assert_ne!(
                        app.diff().max_scroll(),
                        0,
                        "test setup must produce a non-trivial vertical clamp"
                    );
                    app.diff_mut().set_scroll(0);
                }
                crate::app::ViewMode::ConfigMenu => {
                    let (config, context) = app.config_in_context_mut();
                    config.ensure_selection(context);
                }
                crate::app::ViewMode::Help => {
                    app.help_mut().set_index_open(false);
                    app.help_mut().set_scroll(0);
                }
            }

            app.request_confirm("prompt", crate::app::ConfirmAction::CopyLeftToRight);
            let before_selected_idx = app.directory_tree().selected_idx();
            let before_diff_scroll = app.diff().scroll();
            let before_config_selected_idx = app.config().selected_idx();
            let before_help_scroll = app.help().scroll();
            let (tx, _rx) = tokio::sync::mpsc::channel(8);

            handle_mouse(
                crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::ScrollDown,
                    column: 0,
                    row: 0,
                    modifiers: crossterm::event::KeyModifiers::empty(),
                },
                &mut app,
                &mut terminal,
                tx,
            )
            .await
            .unwrap();

            assert!(
                app.confirm_modal().is_some(),
                "{view_mode:?}: scroll must not dismiss the confirm modal"
            );
            match view_mode {
                crate::app::ViewMode::DirectoryTree => assert_eq!(
                    app.directory_tree().selected_idx(), before_selected_idx,
                    "{view_mode:?}: scroll while the modal is open must not move the tree selection"
                ),
                crate::app::ViewMode::FileDiff => assert_eq!(
                    app.diff().scroll(), before_diff_scroll,
                    "{view_mode:?}: scroll while the modal is open must not move the diff view"
                ),
                crate::app::ViewMode::ConfigMenu => assert_eq!(
                    app.config().selected_idx(), before_config_selected_idx,
                    "{view_mode:?}: scroll while the modal is open must not move the config selection"
                ),
                crate::app::ViewMode::Help => assert_eq!(
                    app.help().scroll(), before_help_scroll,
                    "{view_mode:?}: scroll while the modal is open must not move the help body"
                ),
            }

            // A left click on the top-bar Help button must be swallowed too, not
            // fall through to the `mouse.row == 0` handling that's checked
            // regardless of view_mode.
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.set_view_mode(view_mode);
            app.request_confirm("prompt", crate::app::ConfirmAction::CopyLeftToRight);
            let (tx, _rx) = tokio::sync::mpsc::channel(8);

            handle_mouse(
                crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: top_bar_help_button.0,
                    row: top_bar_help_button.1,
                    modifiers: crossterm::event::KeyModifiers::empty(),
                },
                &mut app,
                &mut terminal,
                tx,
            )
            .await
            .unwrap();

            assert!(
                app.confirm_modal().is_some(),
                "{view_mode:?}: a top-bar button click must not dismiss the confirm modal"
            );
            assert_eq!(
                app.view_mode(), view_mode,
                "{view_mode:?}: a top-bar button click while the modal is open must not change the view mode"
            );

            // Clicking the [x] close glyph must still dismiss the modal.
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.set_view_mode(view_mode);
            app.request_confirm("prompt", crate::app::ConfirmAction::CopyLeftToRight);
            let (tx, _rx) = tokio::sync::mpsc::channel(8);
            let modal_close_glyph = {
                let confirm = crate::view::confirm(&app).unwrap();
                let popup = crate::layout::confirm_layout(&confirm, Rect::new(0, 0, 80, 24)).popup;
                let close = crate::layout::close_button_rect(popup).unwrap();
                (close.x + 1, close.y)
            };

            handle_mouse(
                crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::Down(
                        crossterm::event::MouseButton::Left,
                    ),
                    column: modal_close_glyph.0,
                    row: modal_close_glyph.1,
                    modifiers: crossterm::event::KeyModifiers::empty(),
                },
                &mut app,
                &mut terminal,
                tx,
            )
            .await
            .unwrap();

            assert!(
                app.confirm_modal().is_none(),
                "{view_mode:?}: clicking the close glyph must dismiss the confirm modal and clear the pending confirm action"
            );
            assert_eq!(
                app.view_mode(), view_mode,
                "{view_mode:?}: dismissing the modal via the close glyph must not itself change the view mode"
            );
        }
    }

    /// Left-click the first cell where `text` is painted, well after any
    /// click before it.
    async fn click_text(
        text: &str,
        app: &mut App,
        terminal: &mut Terminal<ratatui::backend::TestBackend>,
        commands: &mut crate::commands::Commands,
    ) {
        app.lift_click_guard();
        press_at(find_text(text, app, terminal), app, terminal, commands).await;
    }

    /// Double-click the first cell where `text` is painted.
    async fn double_click_text(
        text: &str,
        app: &mut App,
        terminal: &mut Terminal<ratatui::backend::TestBackend>,
        commands: &mut crate::commands::Commands,
    ) {
        app.lift_click_guard();
        let at = find_text(text, app, terminal);
        for _ in 0..2 {
            press_at(at, app, terminal, commands).await;
            crate::view::prepare_frame(app, terminal.size().unwrap().into());
        }
    }

    fn loading_shown(app: &App) -> bool {
        matches!(
            crate::view::assemble(app).popup,
            Some(PopupView::Loading(_))
        )
    }

    /// The first cell where `text` is painted.
    fn find_text(
        text: &str,
        app: &mut App,
        terminal: &mut Terminal<ratatui::backend::TestBackend>,
    ) -> ratatui::layout::Position {
        let area: ratatui::layout::Rect = terminal.size().unwrap().into();
        crate::view::prepare_frame(app, area);
        let screen = crate::view::assemble(app);
        terminal.draw(|f| crate::ui::draw(f, &screen)).unwrap();
        let buffer = terminal.backend().buffer();
        let symbols: Vec<String> = text.chars().map(String::from).collect();
        area.positions()
            .find(|at| {
                symbols.iter().zip(at.x..).all(|(symbol, x)| {
                    buffer
                        .cell((x, at.y))
                        .is_some_and(|cell| cell.symbol() == symbol)
                })
            })
            .unwrap_or_else(|| panic!("{text:?} is not on screen: {buffer:?}"))
    }

    async fn press_at(
        at: ratatui::layout::Position,
        app: &mut App,
        terminal: &mut Terminal<ratatui::backend::TestBackend>,
        commands: &mut crate::commands::Commands,
    ) {
        handle_mouse_with_commands(
            MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: at.x,
                row: at.y,
                modifiers: crossterm::event::KeyModifiers::NONE,
            },
            app,
            terminal,
            commands,
        )
        .await
        .unwrap();
    }

    fn click_fixture() -> (
        Terminal<ratatui::backend::TestBackend>,
        crate::commands::Commands,
    ) {
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        (
            Terminal::new(ratatui::backend::TestBackend::new(100, 40)).unwrap(),
            crate::commands::Commands::new(tx),
        )
    }

    /// A click on a choice answers the dialog, but not one landing right as
    /// the dialog appears: that is the rest of the double-click that opened it.
    #[tokio::test]
    async fn clicking_a_confirm_choice_answers_it_once_the_dialog_has_settled() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "left").unwrap();
        std::fs::write(right.path().join("a.txt"), "right").unwrap();
        let read = || std::fs::read_to_string(right.path().join("a.txt")).unwrap();
        let mut app = App::new(left.path().into(), right.path().into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: "a.txt".into(),
                name: "a.txt".into(),
                state: crate::diff::DiffState::DifferentSameTime,
                left: Some(crate::test_support::file_info(false)),
                right: Some(crate::test_support::file_info(false)),
                ..Default::default()
            }]);
        app.apply_filter();
        let (mut terminal, mut commands) = click_fixture();
        let copy = crate::commands::Command::CopyLeftToRight;

        run_command(copy, &mut app, &mut terminal, &mut commands).unwrap();
        let yes = find_text("[Y]", &mut app, &mut terminal);
        press_at(yes, &mut app, &mut terminal, &mut commands).await;
        assert!(app.confirm_modal().is_some(), "too soon to be aimed at it");
        click_text("[N]", &mut app, &mut terminal, &mut commands).await;
        assert!(app.confirm_modal().is_none());
        assert_eq!(read(), "right");

        run_command(copy, &mut app, &mut terminal, &mut commands).unwrap();
        click_text("[Y]", &mut app, &mut terminal, &mut commands).await;
        assert!(app.confirm_modal().is_none());
        assert_eq!(read(), "left");
    }

    /// Each footer hint of the Directory Tree does what its key does.
    #[tokio::test]
    async fn clicking_a_tree_footer_hint_does_what_its_key_does() {
        let mut app = App::new("/left".into(), "/right".into());
        app.directory_tree_mut().set_flat_rows(vec![
            crate::test_support::flat_row("a.txt"),
            crate::test_support::flat_row("b.txt"),
        ]);
        app.apply_filter();
        let (mut terminal, mut commands) = click_fixture();

        click_text("Command Palette", &mut app, &mut terminal, &mut commands).await;
        assert!(app.palette_visible());
        click_text("[x]", &mut app, &mut terminal, &mut commands).await;
        assert!(!app.palette_visible());

        run_command(
            crate::commands::Command::Filter,
            &mut app,
            &mut terminal,
            &mut commands,
        )
        .unwrap();
        app.directory_tree_mut().input_mut().set("a");
        click_text("Ctrl+f:diffs", &mut app, &mut terminal, &mut commands).await;
        assert!(app.directory_tree().editing_diffs_only());
        click_text("Ctrl+f:diffs", &mut app, &mut terminal, &mut commands).await;
        assert!(!app.directory_tree().editing_diffs_only());
        click_text("Enter:apply", &mut app, &mut terminal, &mut commands).await;
        assert!(!app.directory_tree().active());
        assert_eq!(app.directory_tree().pattern(), "a");

        click_text("/:edit", &mut app, &mut terminal, &mut commands).await;
        assert!(app.directory_tree().active());
        app.directory_tree_mut().input_mut().set("b");
        click_text("Esc:cancel", &mut app, &mut terminal, &mut commands).await;
        assert!(!app.directory_tree().active());
        assert_eq!(app.directory_tree().pattern(), "a");

        click_text("Esc/Backspace", &mut app, &mut terminal, &mut commands).await;
        assert_eq!(app.directory_tree().pattern(), "");
        assert!(!app.should_quit());
    }

    /// The second half of a double-click never reaches the button that the
    /// first half put under the pointer.
    #[tokio::test]
    async fn double_clicking_a_hint_presses_it_once() {
        let mut app = App::new("/left".into(), "/right".into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::test_support::flat_row("a.txt")]);
        app.apply_filter();
        let (mut terminal, mut commands) = click_fixture();

        double_click_text("Command Palette", &mut app, &mut terminal, &mut commands).await;
        assert!(app.palette_visible());
        app.palette_mut().close();

        run_command(
            crate::commands::Command::Filter,
            &mut app,
            &mut terminal,
            &mut commands,
        )
        .unwrap();
        app.directory_tree_mut().input_mut().set("a");
        double_click_text("Enter:apply", &mut app, &mut terminal, &mut commands).await;
        assert!(!app.directory_tree().active(), "not reopened");
        assert_eq!(app.directory_tree().pattern(), "a", "not cleared");

        app.open_config();
        let saved = app.settings().saved().clone();
        app.open_exclusion_editor();
        let rules = app.config().exclusion_editor().unwrap().draft().len();
        click_text("⏎ ✎", &mut app, &mut terminal, &mut commands).await;
        double_click_text("Esc  abort", &mut app, &mut terminal, &mut commands).await;
        let editor = app.config().exclusion_editor().unwrap();
        assert!(!editor.editing());
        assert_eq!(editor.draft().len(), rules, "no rule deleted");
        double_click_text("Esc   ", &mut app, &mut terminal, &mut commands).await;
        assert!(app.config().exclusion_editor().is_none());
        assert_eq!(app.settings().saved(), &saved, "no setting changed");
    }

    /// A directory's marker toggles it on one click, and once on a
    /// double-click; a click on its name still only selects it.
    #[tokio::test]
    async fn clicking_a_disclosure_marker_toggles_its_directory() {
        let mut app = App::new("/left".into(), "/right".into());
        app.set_root_node(crate::test_support::nested_tree());
        let (mut terminal, mut commands) = click_fixture();
        let listed = |app: &App| crate::test_support::listed_paths(app.directory_tree());
        let all = listed(&app);

        let marker = find_text("▾ ", &mut app, &mut terminal);
        let beside = ratatui::layout::Position::new(marker.x + 2, marker.y);
        press_at(beside, &mut app, &mut terminal, &mut commands).await;
        assert_eq!(listed(&app), all);

        double_click_text("▾ ", &mut app, &mut terminal, &mut commands).await;
        let collapsed = listed(&app);
        assert!(collapsed.len() < all.len(), "{collapsed:?}");
        app.directory_tree_mut().forget_click();
        press_at(marker, &mut app, &mut terminal, &mut commands).await;
        assert_eq!(listed(&app), all);
    }

    /// The footer offers what the selected row can do, and runs it.
    #[tokio::test]
    async fn the_tree_footer_offers_what_the_selected_row_can_do() {
        let mut app = App::new("/left".into(), "/right".into());
        app.set_root_node(crate::test_support::nested_tree());
        let (mut terminal, mut commands) = click_fixture();
        let offered = |app: &App| -> Vec<&str> {
            crate::view::tree_footer_rows(app)
                .into_iter()
                .find_map(|row| match row {
                    crate::view::FooterRow::Palette { actions, .. } => {
                        Some(actions.into_iter().map(|(_, label)| label).collect())
                    }
                    _ => None,
                })
                .unwrap()
        };
        let dir = app
            .directory_tree()
            .rows()
            .iter()
            .position(|row| row.is_dir() && row.is_expanded && row.depth > 0)
            .unwrap();
        app.directory_tree_mut().select_row_at(dir);
        assert!(offered(&app).contains(&"Collapse"), "{:?}", offered(&app));
        assert!(!offered(&app).contains(&"Diff"));

        double_click_text("Collapse", &mut app, &mut terminal, &mut commands).await;
        assert!(offered(&app).contains(&"Expand"), "collapsed once");

        let mut app = App::new("/left".into(), "/right".into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                left: Some(crate::test_support::file_info(false)),
                right: None,
                state: crate::diff::DiffState::LeftOnly,
                ..crate::test_support::flat_row("a.txt")
            }]);
        app.apply_filter();
        assert_eq!(offered(&app), ["Diff", "Copy→", "Filter"]);
        click_text("Filter", &mut app, &mut terminal, &mut commands).await;
        assert!(app.directory_tree().active());
        assert!(offered(&app).is_empty(), "these keys are typed now");
    }

    /// The Inline panel on `a.txt` with a staged edit, `b.txt` listed below it.
    fn staged_panel(
        left: &std::path::Path,
        right: &std::path::Path,
    ) -> (
        App,
        Terminal<ratatui::backend::TestBackend>,
        crate::commands::Commands,
    ) {
        for name in ["a.txt", "b.txt"] {
            std::fs::write(left.join(name), "same\nL\n").unwrap();
            std::fs::write(right.join(name), "same\nR\n").unwrap();
        }
        let mut app = App::new(left.into(), right.into());
        app.directory_tree_mut().set_flat_rows(
            ["a.txt", "b.txt"]
                .map(|name| crate::app::FlatRow {
                    state: crate::diff::DiffState::DifferentSameTime,
                    left: Some(crate::test_support::file_info(false)),
                    right: Some(crate::test_support::file_info(false)),
                    ..crate::test_support::flat_row(name)
                })
                .into(),
        );
        app.apply_filter();
        let (mut terminal, mut commands) = click_fixture();
        app.toggle_inline_file_diff();
        app.prepare_tree_viewport(20, true);
        commands.sync_inline_file_diff(&mut app);
        app.finish_file_diff_load();
        app.focus_inline_panel();
        run_command(
            crate::commands::Command::StageLeftToRight,
            &mut app,
            &mut terminal,
            &mut commands,
        )
        .unwrap();
        assert!(app.has_staged_session());
        (app, terminal, commands)
    }

    /// Issue #491: the question about staged edits used to open underneath the
    /// palette, where a typed search answered it unseen.
    #[tokio::test]
    async fn the_staged_edits_question_replaces_the_palette_a_right_click_opened() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let (mut app, mut terminal, mut commands) = staged_panel(left.path(), right.path());

        let at = find_text("b.txt", &mut app, &mut terminal);
        let right_click = MouseEvent {
            kind: MouseEventKind::Down(crossterm::event::MouseButton::Right),
            column: at.x,
            row: at.y,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        handle_mouse_with_commands(right_click, &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        assert!(app.palette_visible());
        commands.sync_inline_file_diff(&mut app);

        assert!(
            app.confirm_modal().is_some(),
            "staged edits are asked about"
        );
        assert!(!app.palette_visible(), "nothing covers the question");
        find_text("Discard", &mut app, &mut terminal);
    }

    /// Typing into the palette goes on when the question interrupts it, as
    /// when a scan moves the selection: those keys must not answer it.
    #[tokio::test]
    async fn typing_does_not_answer_a_question_that_interrupts_it() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let (mut app, mut terminal, mut commands) = staged_panel(left.path(), right.path());
        app.open_palette();
        app.directory_tree_mut().select_row_at(1);
        commands.sync_inline_file_diff(&mut app);

        let key = |code| KeyEvent::new(code, crossterm::event::KeyModifiers::NONE);
        for code in [KeyCode::Char('d'), KeyCode::Char('s'), KeyCode::Enter] {
            handle_key_with_commands(key(code), &mut app, &mut terminal, &mut commands)
                .await
                .unwrap();
            assert!(app.confirm_modal().is_some(), "{code:?} answered unseen");
        }
        assert!(app.has_staged_session());

        app.lift_key_guard();
        handle_key_with_commands(
            key(KeyCode::Char('d')),
            &mut app,
            &mut terminal,
            &mut commands,
        )
        .await
        .unwrap();
        assert!(app.confirm_modal().is_none(), "a later key answers");
    }

    /// Each overlay answers its own keys, and none reach the Screen below.
    #[tokio::test]
    async fn an_open_overlay_takes_every_key() {
        async fn press(
            codes: &[KeyCode],
            app: &mut App,
            terminal: &mut Terminal<ratatui::backend::TestBackend>,
            commands: &mut crate::commands::Commands,
        ) {
            for code in codes {
                let key = KeyEvent::new(*code, crossterm::event::KeyModifiers::NONE);
                handle_key_with_commands(key, app, terminal, commands)
                    .await
                    .unwrap();
            }
        }
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        let (mut app, mut terminal, mut commands) = staged_panel(left.path(), right.path());

        app.open_palette();
        let first = app.palette().selected_idx();
        let keys = [KeyCode::Down, KeyCode::F(9)];
        press(&keys, &mut app, &mut terminal, &mut commands).await;
        assert!(app.palette().selected_idx() > first);
        press(&[KeyCode::Up], &mut app, &mut terminal, &mut commands).await;
        assert_eq!(app.palette().selected_idx(), first);
        let keys = [KeyCode::Char('q'), KeyCode::Char('x'), KeyCode::Backspace];
        press(&keys, &mut app, &mut terminal, &mut commands).await;
        assert_eq!(app.palette().query(), "q");
        assert_eq!(app.directory_tree().selected_idx(), 0);

        // The question's first choice is Save, which Enter takes.
        app.directory_tree_mut().select_row_at(1);
        commands.sync_inline_file_diff(&mut app);
        app.lift_key_guard();
        press(&[KeyCode::Down], &mut app, &mut terminal, &mut commands).await;
        assert_eq!(app.overlay(), Some(Overlay::Confirm));
        press(&[KeyCode::Enter], &mut app, &mut terminal, &mut commands).await;
        assert_eq!(app.overlay(), None);
        let saved = std::fs::read_to_string(right.path().join("a.txt")).unwrap();
        assert_eq!(saved, "same\nL\n");

        app.open_config();
        app.open_exclusion_editor();
        let row = app.config().exclusion_editor().unwrap().selected_idx();
        press(&[KeyCode::Down], &mut app, &mut terminal, &mut commands).await;
        assert_eq!(app.overlay(), Some(Overlay::ExclusionEditor));
        let now = app.config().exclusion_editor().unwrap().selected_idx();
        assert_eq!(now, row + 1);
    }

    /// Double-clicking a change block stages the side under the pointer over the
    /// other one, without saving; a single click only picks the block.
    #[tokio::test]
    async fn double_clicking_a_change_block_stages_the_side_clicked() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "L1\nsame\nL2\n").unwrap();
        std::fs::write(right.path().join("a.txt"), "R1\nsame\nR2\n").unwrap();
        for inline in [false, true] {
            for (text, side, staged) in [
                ("L2", Side::Right, ["R1", "same", "L2"]),
                ("R2", Side::Left, ["L1", "same", "R2"]),
            ] {
                let mut app = App::new(left.path().into(), right.path().into());
                app.directory_tree_mut()
                    .set_flat_rows(vec![crate::app::FlatRow {
                        state: crate::diff::DiffState::DifferentSameTime,
                        left: Some(crate::test_support::file_info(false)),
                        right: Some(crate::test_support::file_info(false)),
                        ..crate::test_support::flat_row("a.txt")
                    }]);
                app.apply_filter();
                let (mut terminal, mut commands) = click_fixture();
                if inline {
                    app.toggle_inline_file_diff();
                    app.prepare_tree_viewport(20, true);
                    app.sync_inline_file_diff();
                } else {
                    run_command(
                        crate::commands::Command::BuiltinDiff,
                        &mut app,
                        &mut terminal,
                        &mut commands,
                    )
                    .unwrap();
                }
                app.finish_file_diff_load();

                click_text(text, &mut app, &mut terminal, &mut commands).await;
                assert!(!app.diff().is_dirty(), "one click only picks");
                assert_eq!(app.diff().cursor_line(), 2, "the cursor follows");
                app.lift_click_guard();
                click_text(text, &mut app, &mut terminal, &mut commands).await;
                assert_eq!(
                    app.diff().buffer(side).lines,
                    staged,
                    "inline: {inline}, {text}"
                );
                assert!(app.confirm_modal().is_none(), "nothing is saved yet");
            }
        }

        // Two blocks clicked in quick succession are two picks.
        let mut app = App::new(left.path().into(), right.path().into());
        assert!(!app.note_hunk_click(Side::Left, 0));
        assert!(!app.note_hunk_click(Side::Left, 2));
        assert!(!app.note_hunk_click(Side::Right, 2));
        assert!(app.note_hunk_click(Side::Right, 2));
        assert!(!app.note_hunk_click(Side::Right, 2), "a third starts over");
    }

    /// Clicking a change block, on the Screen or in the Inline panel, makes it
    /// the one that is staged; a click between blocks leaves it as it was.
    #[tokio::test]
    async fn clicking_a_change_block_makes_it_the_one_staged() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "L1\nsame\nL2\n").unwrap();
        std::fs::write(right.path().join("a.txt"), "R1\nsame\nR2\n").unwrap();
        for inline in [false, true] {
            let mut app = App::new(left.path().into(), right.path().into());
            app.directory_tree_mut()
                .set_flat_rows(vec![crate::app::FlatRow {
                    state: crate::diff::DiffState::DifferentSameTime,
                    left: Some(crate::test_support::file_info(false)),
                    right: Some(crate::test_support::file_info(false)),
                    ..crate::test_support::flat_row("a.txt")
                }]);
            app.apply_filter();
            let (mut terminal, mut commands) = click_fixture();
            if inline {
                app.toggle_inline_file_diff();
                app.prepare_tree_viewport(20, true);
                app.sync_inline_file_diff();
            } else {
                run_command(
                    crate::commands::Command::BuiltinDiff,
                    &mut app,
                    &mut terminal,
                    &mut commands,
                )
                .unwrap();
            }
            app.finish_file_diff_load();

            click_text("R2", &mut app, &mut terminal, &mut commands).await;
            assert_eq!(app.inline_panel_focused(), inline);
            click_text("same", &mut app, &mut terminal, &mut commands).await;
            click_text("Hunk→", &mut app, &mut terminal, &mut commands).await;
            assert_eq!(
                app.diff().buffer(crate::side::Side::Right).lines,
                ["R1", "same", "L2"],
                "inline: {inline}"
            );

            let save = if inline { "s Save" } else { "s save" };
            click_text(save, &mut app, &mut terminal, &mut commands).await;
            assert!(app.confirm_modal().is_some(), "inline: {inline}");
        }
    }

    /// File Diff's footer stages, undoes, and leaves through the same gate
    /// as the keys it names.
    #[tokio::test]
    async fn clicking_a_file_diff_footer_hint_runs_its_command() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "same\nleft\n").unwrap();
        std::fs::write(right.path().join("a.txt"), "same\nright\n").unwrap();
        let mut app = App::new(left.path().into(), right.path().into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: "a.txt".into(),
                name: "a.txt".into(),
                state: crate::diff::DiffState::DifferentSameTime,
                left: Some(crate::test_support::file_info(false)),
                right: Some(crate::test_support::file_info(false)),
                ..Default::default()
            }]);
        app.apply_filter();
        let (mut terminal, mut commands) = click_fixture();
        run_command(
            crate::commands::Command::BuiltinDiff,
            &mut app,
            &mut terminal,
            &mut commands,
        )
        .unwrap();
        app.finish_file_diff_load();

        click_text("Next", &mut app, &mut terminal, &mut commands).await;
        click_text("Hunk→", &mut app, &mut terminal, &mut commands).await;
        assert!(app.diff().is_dirty());
        click_text("undo", &mut app, &mut terminal, &mut commands).await;
        assert!(!app.diff().is_dirty());

        click_text("Hunk→", &mut app, &mut terminal, &mut commands).await;
        click_text("back", &mut app, &mut terminal, &mut commands).await;
        assert!(app.confirm_modal().is_some(), "staged edits ask first");
        assert_eq!(app.view_mode(), app::ViewMode::FileDiff);
    }

    /// The button under the pointer is highlighted, whole and alone; a row
    /// is not a button, and with mouse support off nothing is marked.
    #[tokio::test]
    async fn the_button_under_the_pointer_is_reversed() {
        let mut app = App::new("/left".into(), "/right".into());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::test_support::flat_row("a.txt")]);
        app.apply_filter();
        let (mut terminal, mut commands) = click_fixture();
        let area: ratatui::layout::Rect = terminal.size().unwrap().into();
        async fn reversed_at(
            column: u16,
            row: u16,
            app: &mut App,
            terminal: &mut Terminal<ratatui::backend::TestBackend>,
            commands: &mut crate::commands::Commands,
        ) -> String {
            let moved = MouseEvent {
                kind: MouseEventKind::Moved,
                column,
                row,
                modifiers: crossterm::event::KeyModifiers::NONE,
            };
            handle_mouse_with_commands(moved, app, terminal, commands)
                .await
                .unwrap();
            let area = terminal.size().unwrap().into();
            crate::view::prepare_frame(app, area);
            let screen = crate::view::assemble(app);
            terminal.draw(|f| crate::ui::draw(f, &screen)).unwrap();
            let buffer = terminal.backend().buffer();
            area.positions()
                .filter(|at| {
                    buffer[*at]
                        .modifier
                        .contains(ratatui::style::Modifier::REVERSED)
                })
                .map(|at| buffer[at].symbol())
                .collect()
        }

        let footer = area.height - 1;
        assert_eq!(
            reversed_at(6, footer, &mut app, &mut terminal, &mut commands).await,
            " Enter Diff"
        );
        assert_eq!(
            reversed_at(3, 2, &mut app, &mut terminal, &mut commands).await,
            "",
            "a tree row is not a button"
        );

        reversed_at(6, footer, &mut app, &mut terminal, &mut commands).await;
        app.change_setting(crate::settings::SettingChange::Mouse(false));
        crate::view::prepare_frame(&mut app, area);
        assert_eq!(crate::view::assemble(&app).pointer, None);
    }

    /// The exclusion editor's hints, rules, and the wheel drive its draft.
    #[tokio::test]
    async fn the_exclusion_editor_answers_the_mouse() {
        let mut app = App::new("/left".into(), "/right".into());
        app.open_config();
        app.open_exclusion_editor();
        let (mut terminal, mut commands) = click_fixture();
        let editor = |app: &App| app.config().exclusion_editor().unwrap().clone();
        let rules = editor(&app).draft().to_vec();
        assert!(rules.len() > 2);

        click_text(&rules[2], &mut app, &mut terminal, &mut commands).await;
        assert_eq!(editor(&app).selected_idx(), 2);
        click_text("K ↕", &mut app, &mut terminal, &mut commands).await;
        assert_eq!(editor(&app).draft()[1], rules[2]);
        click_text("J/", &mut app, &mut terminal, &mut commands).await;
        assert_eq!(editor(&app).draft(), rules);
        click_text("d −", &mut app, &mut terminal, &mut commands).await;
        assert_eq!(editor(&app).draft().len(), rules.len() - 1);

        let wheel = MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 0,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::NONE,
        };
        handle_mouse_with_commands(wheel, &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        assert_eq!(editor(&app).selected_idx(), 1);

        // A rule being typed keeps the highlight until it is finished.
        click_text("a +", &mut app, &mut terminal, &mut commands).await;
        assert!(editor(&app).editing());
        let typing = editor(&app).selected_idx();
        click_text(&rules[0], &mut app, &mut terminal, &mut commands).await;
        handle_mouse_with_commands(wheel, &mut app, &mut terminal, &mut commands)
            .await
            .unwrap();
        assert_eq!(editor(&app).selected_idx(), typing);
        click_text("Esc  abort", &mut app, &mut terminal, &mut commands).await;
        assert!(!editor(&app).editing());

        click_text("Esc   ", &mut app, &mut terminal, &mut commands).await;
        assert!(app.config().exclusion_editor().is_none());
        assert_eq!(app.view_mode(), app::ViewMode::ConfigMenu);
    }

    #[tokio::test]
    async fn test_exclusion_editor_captures_every_mouse_event() {
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.open_config();
        app.open_exclusion_editor();
        app.lift_click_guard();
        let settings = app.settings().saved().clone();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Every row, including the top bar links and the Config close button,
        // with every button: none may reach the Config screen under the editor.
        // The columns miss the editor's own `Esc` and `^s` hints.
        for row in 0..24 {
            for column in [2, 10, 40, 66, 76] {
                for kind in [
                    MouseEventKind::Down(MouseButton::Left),
                    MouseEventKind::Down(MouseButton::Right),
                    MouseEventKind::ScrollDown,
                    MouseEventKind::ScrollUp,
                ] {
                    let event = MouseEvent {
                        kind,
                        column,
                        row,
                        modifiers: crossterm::event::KeyModifiers::empty(),
                    };
                    handle_mouse(event, &mut app, &mut terminal, tx.clone())
                        .await
                        .unwrap();
                    assert!(
                        app.config().exclusion_editor().is_some(),
                        "{kind:?} at ({column}, {row}) closed the editor"
                    );
                    assert_eq!(app.view_mode(), app::ViewMode::ConfigMenu);
                    assert!(!app.palette_visible());
                    assert_eq!(app.settings().saved(), &settings);
                }
            }
        }
    }

    /// A right click with the palette open selects the tree row under the
    /// pointer, even beneath the palette, and reopens the palette for it
    /// (Issue #239).
    #[tokio::test]
    async fn test_right_click_with_the_palette_open_targets_the_tree_row_beneath() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.directory_tree_mut().set_flat_rows(
            (0..10)
                .map(|i| crate::app::FlatRow {
                    relative_path: PathBuf::from(format!("{i}.txt")),
                    name: format!("{i}.txt"),
                    ..Default::default()
                })
                .collect(),
        );
        app.apply_filter();
        crate::view::prepare_frame(&mut app, ratatui::prelude::Rect::new(0, 0, 80, 24));
        app.open_palette();
        crate::view::prepare_frame(&mut app, ratatui::prelude::Rect::new(0, 0, 80, 24));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Row 2 + 5 is tree row 5, under the full-height palette.
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Right),
            column: 40,
            row: 7,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        handle_mouse(click, &mut app, &mut terminal, tx)
            .await
            .unwrap();

        assert_eq!(app.directory_tree().selected_idx(), 5);
        assert!(app.palette_visible());
    }

    #[tokio::test]
    async fn test_config_close_button_mouse_click_returns_to_file_diff() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        app.open_config();
        assert_eq!(app.view_mode(), crate::app::ViewMode::ConfigMenu);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Click the [x] close button (top-right, row 1, terminal width 80 -> columns
        // 75..77 per draw_close_button). Distinct from the `Esc`/`q` key path fixed above —
        // this exercises the separate mouse click-detection code in handle_mouse.
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 76,
            row: 1,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        handle_mouse(click, &mut app, &mut terminal, tx)
            .await
            .unwrap();

        // Must land back on FileDiff, not be stranded on DirectoryTree.
        assert_eq!(app.view_mode(), crate::app::ViewMode::FileDiff);
    }

    #[tokio::test]
    async fn test_topbar_config_link_mouse_click_opens_config() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Read the same rect `top_bar_links` computes rather than hardcoding a
        // column, so this test can't drift from the geometry it's exercising.
        let links = crate::layout::top_bar_links(
            Some("C"),
            Some("?"),
            ratatui::prelude::Rect::new(0, 0, 80, 1),
        );
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: links.config.x,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        handle_mouse(click, &mut app, &mut terminal, tx)
            .await
            .unwrap();

        assert_eq!(app.view_mode(), crate::app::ViewMode::ConfigMenu);
    }

    /// The links are chrome on every screen, so the one naming the screen you
    /// are on is a no-op rather than a refusal toast (Issue #282).
    #[tokio::test]
    async fn test_topbar_link_for_the_active_screen_does_nothing() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        let links = crate::layout::top_bar_links(
            Some("C"),
            Some("?"),
            ratatui::prelude::Rect::new(0, 0, 80, 1),
        );

        for (view_mode, column) in [
            (app::ViewMode::ConfigMenu, links.config.x),
            (app::ViewMode::Help, links.help.x),
        ] {
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.set_view_mode(view_mode);
            let click = crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column,
                row: 0,
                modifiers: crossterm::event::KeyModifiers::empty(),
            };
            handle_mouse(click, &mut app, &mut terminal, tx.clone())
                .await
                .unwrap();

            assert_eq!(app.view_mode(), view_mode);
            assert_eq!(app.status_toast(), None, "{view_mode:?} link toasted");
        }
    }

    #[tokio::test]
    async fn test_topbar_help_link_mouse_click_opens_help() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        let links = crate::layout::top_bar_links(
            Some("C"),
            Some("?"),
            ratatui::prelude::Rect::new(0, 0, 80, 1),
        );
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: links.help.x,
            row: 0,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        handle_mouse(click, &mut app, &mut terminal, tx)
            .await
            .unwrap();

        assert_eq!(app.view_mode(), crate::app::ViewMode::Help);
    }

    #[tokio::test]
    async fn test_file_diff_close_button_mouse_click_returns_to_directory_tree() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let info = crate::diff::FileInfo {
            is_dir: false,
            size: 3,
            modified: std::time::SystemTime::UNIX_EPOCH,
        };
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: PathBuf::from("a.txt"),
                name: "a.txt".to_string(),
                state: crate::diff::DiffState::DifferentNewerLeft,
                left: Some(info.clone()),
                right: Some(info),
                ..Default::default()
            }]);
        app.apply_filter();
        app.diff_mut()
            .set_rows(vec![crate::diff_view::DiffRow::from((
                Some(crate::diff_view::DiffLine {
                    tag: similar::ChangeTag::Delete,
                    text: "old".to_string(),
                }),
                Some(crate::diff_view::DiffLine {
                    tag: similar::ChangeTag::Insert,
                    text: "new".to_string(),
                }),
            ))]);
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Click the [x] close button. The sides differ, so the "identical"
        // notice row is absent, the header collapses to a single row, and the
        // close button sits at row 2 (terminal width 80 -> columns 75..77 per
        // draw_close_button). Regression test for #182: the hit test must
        // derive this row from `layout::diff_layout` — the single source of
        // truth shared with `ui::draw_diff_content`/`view::prepare_frame` —
        // instead of an independent, second copy of the header-height
        // calculation.
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 76,
            row: 2,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        handle_mouse(click, &mut app, &mut terminal, tx)
            .await
            .unwrap();

        assert_eq!(app.view_mode(), crate::app::ViewMode::DirectoryTree);
    }

    #[tokio::test]
    async fn test_every_file_diff_exit_path_gates_dirty_staged_changes() {
        use crate::diff::FileInfo;
        use crate::diff_view::staging::HunkCopyDirection;
        use ratatui::backend::TestBackend;
        use ratatui::prelude::Rect;
        use ratatui::Terminal;
        use std::fs::write;
        use std::time::SystemTime;
        use tempfile::tempdir;

        let left = tempdir().unwrap();
        let right = tempdir().unwrap();
        write(left.path().join("merge.txt"), "keep\nleft\n").unwrap();
        write(right.path().join("merge.txt"), "keep\nright\n").unwrap();
        let mut app = App::new(left.path().to_path_buf(), right.path().to_path_buf());
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                depth: 0,
                relative_path: PathBuf::from("merge.txt"),
                name: "merge.txt".to_string(),
                state: crate::diff::DiffState::DifferentNewerLeft,
                left: Some(FileInfo {
                    is_dir: false,
                    size: 10,
                    modified: SystemTime::UNIX_EPOCH,
                }),
                right: Some(FileInfo {
                    is_dir: false,
                    size: 11,
                    modified: SystemTime::UNIX_EPOCH,
                }),
                ..Default::default()
            }]);
        app.apply_filter();
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        app.diff_mut().set_show_full(true);
        app.refresh_file_diff().unwrap();
        app.diff_mut().set_scroll(1);
        app.stage_hunk_at_cursor(HunkCopyDirection::LeftToRight)
            .unwrap();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        crate::view::prepare_frame(&mut app, Rect::new(0, 0, 80, 24));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        for key in [KeyCode::Char('q'), KeyCode::Esc] {
            handle_key(
                KeyEvent::new(key, crossterm::event::KeyModifiers::empty()),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
            assert!(
                app.confirm_modal().is_some(),
                "{key:?} must open the dirty exit gate"
            );
            assert_eq!(app.view_mode(), crate::app::ViewMode::FileDiff);
            app.dismiss_confirm();
        }

        let layout = crate::layout::diff_layout(
            &crate::view::diff_layout_inputs(&app),
            Rect::new(0, 0, 80, 24),
        );
        // The dialogs above were only just on screen.
        app.lift_click_guard();
        handle_mouse(
            MouseEvent {
                kind: MouseEventKind::Down(crossterm::event::MouseButton::Left),
                column: 76,
                row: layout.right.y,
                modifiers: crossterm::event::KeyModifiers::empty(),
            },
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert!(
            app.confirm_modal().is_some(),
            "[x] must open the dirty exit gate"
        );
        app.dismiss_confirm();

        // The Palette's own Back entry goes through the same adapter as a key,
        // so the gate has to open there too.
        app.open_palette();
        let keymap = app.keymap().clone();
        app.palette_mut()
            .set_items(vec![crate::commands::CommandEntry::new(
                "Return to the Directory Tree",
                crate::commands::Command::Back,
                &keymap,
            )]);
        app.palette_mut().set_selected_idx(0);
        handle_key(
            KeyEvent::new(KeyCode::Enter, crossterm::event::KeyModifiers::empty()),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert!(
            app.confirm_modal().is_some(),
            "Palette Back must open the dirty exit gate"
        );
        assert_eq!(app.view_mode(), crate::app::ViewMode::FileDiff);
    }

    /// Column of the `[x]` a screen painted, and the row it landed on, read out
    /// of the rendered buffer rather than assumed.
    fn painted_close_button(
        terminal: &ratatui::Terminal<ratatui::backend::TestBackend>,
    ) -> (u16, u16) {
        let buffer = terminal.backend().buffer();
        let area = buffer.area;
        for y in 0..area.height {
            // The button hugs the right edge; anything further left is content.
            for x in area.width.saturating_sub(6)..area.width.saturating_sub(2) {
                if buffer[(x, y)].symbol() == "["
                    && buffer[(x + 1, y)].symbol() == "x"
                    && buffer[(x + 2, y)].symbol() == "]"
                {
                    return (x + 1, y);
                }
            }
        }
        panic!("no close button was painted");
    }

    async fn click_painted_close_button(app: &mut App, width: u16, height: u16) {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        crate::view::prepare_frame(app, terminal.size().unwrap().into());
        let screen = crate::view::assemble(app);
        terminal.draw(|f| crate::ui::draw(f, &screen)).unwrap();

        let (column, row) = painted_close_button(&terminal);
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column,
            row,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        handle_mouse(click, app, &mut terminal, tx).await.unwrap();
    }

    /// Clicking where Help actually painted its close button must leave the
    /// screen: painting and hit testing both read `layout::help_layout`, and a
    /// hard-coded hit test would miss the button at one of these sizes (#300).
    #[tokio::test]
    async fn test_help_close_button_click_lands_where_it_is_painted() {
        for (width, height) in [(80u16, 24u16), (60, 12), (100, 40)] {
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.open_help();
            assert_eq!(app.view_mode(), crate::app::ViewMode::Help);
            click_painted_close_button(&mut app, width, height).await;
            assert_eq!(
                app.view_mode(),
                crate::app::ViewMode::DirectoryTree,
                "Help close button missed at {width}x{height}"
            );
        }
    }

    /// Same contract for Config, which reserves a taller body than Help does.
    #[tokio::test]
    async fn test_config_close_button_click_lands_where_it_is_painted() {
        for (width, height) in [(80u16, 24u16), (60, 12), (100, 40)] {
            let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
            app.open_config();
            assert_eq!(app.view_mode(), crate::app::ViewMode::ConfigMenu);
            click_painted_close_button(&mut app, width, height).await;
            assert_eq!(
                app.view_mode(),
                crate::app::ViewMode::DirectoryTree,
                "Config close button missed at {width}x{height}"
            );
        }
    }

    #[tokio::test]
    async fn test_file_diff_close_button_mouse_click_accounts_for_identical_notice_row() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use std::time::SystemTime;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let file_info = crate::diff::FileInfo {
            is_dir: false,
            size: 3,
            modified: SystemTime::UNIX_EPOCH,
        };
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                depth: 0,
                relative_path: PathBuf::from("same.txt"),
                name: "same.txt".to_string(),
                state: crate::diff::DiffState::Identical,
                left: Some(file_info.clone()),
                right: Some(file_info),
                ..Default::default()
            }]);
        app.apply_filter();
        app.directory_tree_mut().set_selected_idx(0);
        app.diff_mut()
            .set_rows(vec![crate::diff_view::DiffRow::from((
                Some(crate::diff_view::DiffLine {
                    tag: similar::ChangeTag::Equal,
                    text: "same".to_string(),
                }),
                Some(crate::diff_view::DiffLine {
                    tag: similar::ChangeTag::Equal,
                    text: "same".to_string(),
                }),
            ))]);
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        // Both sides are present with no differing lines, so `diff_layout` renders
        // the "files are identical" notice, growing the header to 2 rows and
        // pushing the close button down to row 3 instead of row 2. A hard-coded
        // hit-test (rather than one reading `layout::diff_layout`) would miss this.
        let click = crossterm::event::MouseEvent {
            kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Left),
            column: 76,
            row: 3,
            modifiers: crossterm::event::KeyModifiers::empty(),
        };
        handle_mouse(click, &mut app, &mut terminal, tx)
            .await
            .unwrap();

        assert_eq!(app.view_mode(), crate::app::ViewMode::DirectoryTree);
    }

    /// Issue #234: in the Directory Tree `l`/`r` expand and re-scan, so carrying that
    /// muscle memory into File Diff must not arm a whole-file overwrite. Only the
    /// uppercase twins may request a copy.
    #[tokio::test]
    async fn test_file_diff_lowercase_l_and_r_do_not_request_a_whole_file_copy() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use std::time::SystemTime;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let file_info = crate::diff::FileInfo {
            is_dir: false,
            size: 3,
            modified: SystemTime::UNIX_EPOCH,
        };
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                depth: 0,
                relative_path: PathBuf::from("a.txt"),
                name: "a.txt".to_string(),
                state: crate::diff::DiffState::DifferentSameTime,
                left: Some(file_info.clone()),
                right: Some(file_info),
                ..Default::default()
            }]);
        app.apply_filter();
        app.directory_tree_mut().set_selected_idx(0);
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        for c in ['l', 'r'] {
            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char(c),
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
            assert!(
                app.confirm_modal().is_none(),
                "lowercase `{c}` must stay unbound in File Diff"
            );
        }

        for (c, expected) in [
            ('L', app::ConfirmAction::CopyRightToLeft),
            ('R', app::ConfirmAction::CopyLeftToRight),
        ] {
            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char(c),
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
            assert_eq!(
                app.confirm_modal().and_then(|m| m.default_action()),
                Some(expected),
                "uppercase `{c}` must still arm the whole-file copy"
            );
            app.dismiss_confirm();
        }
    }

    /// Issue #233: with a filter applied, `Esc` is the natural "cancel / clear"
    /// gesture, so it must clear the filter instead of quitting the app outright.
    /// With nothing left to dismiss it still quits.
    #[tokio::test]
    async fn test_esc_clears_an_applied_filter_before_it_quits() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        let esc = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Esc,
            crossterm::event::KeyModifiers::empty(),
        );

        // A committed pattern is dismissible, so Esc clears it rather than quitting.
        app.directory_tree_mut().open();
        app.directory_tree_mut().input_mut().set("iis".to_string());
        app.directory_tree_mut().commit();
        assert_eq!(app.directory_tree().pattern(), "iis");

        handle_key(esc, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(
            !app.should_quit(),
            "Esc must not quit while a filter pattern is applied"
        );
        assert!(app.directory_tree().pattern().is_empty());

        // Diffs-only alone is dismissible too.
        app.directory_tree_mut().toggle_diffs_only();
        app.directory_tree_mut().commit();
        handle_key(esc, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(
            !app.should_quit(),
            "Esc must not quit while diffs-only is applied"
        );
        assert!(!app.directory_tree().diffs_only());

        // Nothing left to dismiss — Esc falls through to quit.
        handle_key(esc, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(
            app.should_quit(),
            "Esc must request quit once nothing remains"
        );

        // `q` is unlayered: it quits even with a filter applied.
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.directory_tree_mut().open();
        app.directory_tree_mut().input_mut().set("iis".to_string());
        app.directory_tree_mut().commit();
        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('q'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert!(app.should_quit(), "`q` must still request quit directly");
    }

    /// Issue #236: while the filter bar is open, every unmodified printable
    /// character must reach the query — `f` toggled diffs-only and `;` opened the
    /// menu, so filtering for `config`, `footer`, or `Fast` was impossible.
    #[tokio::test]
    async fn test_filter_input_accepts_every_printable_character() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.directory_tree_mut().open();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        for c in "config;F".chars() {
            handle_key(
                crossterm::event::KeyEvent::new(
                    crossterm::event::KeyCode::Char(c),
                    crossterm::event::KeyModifiers::empty(),
                ),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
        }

        assert_eq!(app.directory_tree().input(), "config;F");
        assert!(
            !app.palette_visible(),
            "`;` must be typed, not open the menu, while the filter bar is open"
        );
        assert!(
            !app.directory_tree().editing_diffs_only(),
            "plain `f`/`F` must not toggle diffs-only any more"
        );
    }

    /// Issue #236: diffs-only moved to `Ctrl+f`, and commits together with the query.
    #[tokio::test]
    async fn test_filter_ctrl_f_drafts_diffs_only_and_commits_with_the_query() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.directory_tree_mut().open();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        let ctrl_f = crossterm::event::KeyEvent::new(
            crossterm::event::KeyCode::Char('f'),
            crossterm::event::KeyModifiers::CONTROL,
        );
        handle_key(ctrl_f, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(
            app.directory_tree().editing_diffs_only(),
            "the badge follows Ctrl+f"
        );
        assert!(
            !app.directory_tree().diffs_only(),
            "nothing is applied until the query is committed"
        );
        assert_eq!(
            app.directory_tree().input(),
            "",
            "Ctrl+f must not leave an `f` in the query"
        );

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert!(
            app.directory_tree().diffs_only(),
            "Enter commits both together"
        );

        // Esc restores the diffs-only value from before the editing session.
        app.directory_tree_mut().open();
        handle_key(ctrl_f, &mut app, &mut terminal, tx.clone())
            .await
            .unwrap();
        assert!(!app.directory_tree().editing_diffs_only());
        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Esc,
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert!(
            app.directory_tree().diffs_only(),
            "Esc restores the committed diffs-only value"
        );
    }

    /// Issue #238: the Directory Tree `c` key runs the one flow — persist,
    /// adopt, and leave exactly one background rescan for the event loop.
    #[tokio::test]
    async fn test_scan_mode_key_persists_and_starts_exactly_one_rescan() {
        use crate::settings::ScanMode;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::seeded(PathBuf::from("left"), PathBuf::from("right"));
        assert_eq!(app.settings().scan_mode(), ScanMode::Precise);
        let before = app.scan().generation();
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('c'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();

        assert_eq!(app.settings().scan_mode(), ScanMode::Fast);
        assert_eq!(
            app.saved_settings().scan_mode,
            ScanMode::Fast,
            "the new mode is persisted"
        );
        assert_eq!(
            app.take_pending(),
            (Some(crate::scan::ScanJob::Full), None),
            "exactly one background rescan"
        );
        assert_eq!(app.scan().generation(), before, "the event loop starts it");
    }

    /// Issue #239: every launcher opens the same palette, plain characters always
    /// edit the query, and `Ctrl+p` toggles the open palette closed.
    #[tokio::test]
    async fn test_palette_launchers_and_query_input() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        let press = |code, modifiers| crossterm::event::KeyEvent::new(code, modifiers);
        let none = crossterm::event::KeyModifiers::empty();
        let ctrl = crossterm::event::KeyModifiers::CONTROL;

        // `;` opens it.
        handle_key(
            press(KeyCode::Char(';'), none),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert!(app.palette_visible());

        // Plain characters — including `j`, `k`, and `;` — edit the query rather
        // than navigating or re-launching.
        for c in "j;k".chars() {
            handle_key(
                press(KeyCode::Char(c), none),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
        }
        assert_eq!(app.palette().query(), "j;k");

        // Ctrl+p toggles the open palette closed.
        handle_key(
            press(KeyCode::Char('p'), ctrl),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert!(!app.palette_visible());

        // Ctrl+p opens the same surface, with the query cleared.
        handle_key(
            press(KeyCode::Char('p'), ctrl),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();
        assert!(app.palette_visible());
        assert!(app.palette().query().is_empty());

        // Esc closes.
        handle_key(press(KeyCode::Esc, none), &mut app, &mut terminal, tx)
            .await
            .unwrap();
        assert!(!app.palette_visible());
    }

    /// Issue #239: the filter bar and the confirm modal keep complete input
    /// capture — no launcher may interrupt them.
    #[tokio::test]
    async fn test_palette_launchers_never_interrupt_a_text_input_or_modal() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        let ctrl = crossterm::event::KeyModifiers::CONTROL;
        let none = crossterm::event::KeyModifiers::empty();

        app.directory_tree_mut().open();
        for (code, modifiers) in [(KeyCode::Char(';'), none), (KeyCode::Char('p'), ctrl)] {
            handle_key(
                crossterm::event::KeyEvent::new(code, modifiers),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
            assert!(!app.palette_visible(), "the filter bar keeps input capture");
        }
        app.directory_tree_mut().cancel();

        app.request_confirm("Overwrite?", app::ConfirmAction::CopyLeftToRight);
        for (code, modifiers) in [(KeyCode::Char(';'), none), (KeyCode::Char('p'), ctrl)] {
            handle_key(
                crossterm::event::KeyEvent::new(code, modifiers),
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
            assert!(!app.palette_visible(), "the modal keeps input capture");
            assert!(app.confirm_modal().is_some());
        }
    }

    /// Issue #239: a right-click in the Directory Tree selects the pointed row
    /// first, so the palette is built for that row.
    #[tokio::test]
    async fn test_right_click_selects_the_pointed_row_before_opening_the_palette() {
        use crate::diff::FileInfo;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use std::time::SystemTime;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        let info = FileInfo {
            is_dir: false,
            size: 1,
            modified: SystemTime::UNIX_EPOCH,
        };
        app.directory_tree_mut().set_flat_rows(
            ["a.txt", "b.txt", "c.txt"]
                .iter()
                .map(|name| crate::app::FlatRow {
                    depth: 0,
                    relative_path: PathBuf::from(name),
                    name: name.to_string(),
                    state: crate::diff::DiffState::DifferentSameTime,
                    left: Some(info.clone()),
                    right: Some(info.clone()),
                    ..Default::default()
                })
                .collect(),
        );
        app.apply_filter();
        crate::view::prepare_frame(&mut app, ratatui::layout::Rect::new(0, 0, 80, 24));
        app.directory_tree_mut().set_selected_idx(0);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        handle_mouse(
            crossterm::event::MouseEvent {
                kind: crossterm::event::MouseEventKind::Down(crossterm::event::MouseButton::Right),
                column: 10,
                // Row 2 is the first tree row; row 4 is the third.
                row: 4,
                modifiers: crossterm::event::KeyModifiers::empty(),
            },
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();

        assert_eq!(
            app.directory_tree().selected_idx(),
            2,
            "the pointed row is selected first"
        );
        assert!(app.palette_visible());
        assert!(
            app.palette()
                .items()
                .iter()
                .any(|a| a.command == crate::commands::Command::BuiltinDiff && a.enabled()),
            "the inventory is built for the newly selected file row"
        );
    }

    /// Issue #239: Enter over an unavailable command says why instead of doing
    /// nothing — a background rescan can disable the highlighted row while the
    /// palette is open, and a silent no-op would look like a broken key.
    #[tokio::test]
    async fn test_palette_enter_on_an_unavailable_command_reports_the_reason() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.open_palette();
        let keymap = app.keymap().clone();
        let mut entry = crate::commands::CommandEntry::new(
            "Open built-in Diff view",
            crate::commands::Command::BuiltinDiff,
            &keymap,
        );
        entry.disabled_reason = Some("no row is selected".to_string());
        app.palette_mut().set_items(vec![entry]);
        app.palette_mut().set_selected_idx(0);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Enter,
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();

        assert!(app.palette_visible(), "the palette stays open");
        let (msg, is_error) = app.status_toast().unwrap();
        assert!(!is_error, "unavailability is informational: {msg}");
        assert!(msg.contains("no row is selected"), "{msg}");
    }

    /// Issue #239: the mouse wheel drives the same selection and viewport the
    /// keyboard does, on an inventory taller than the popup.
    #[tokio::test]
    async fn test_palette_mouse_wheel_scrolls_the_viewport_on_a_long_inventory() {
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;

        // A short terminal makes the real Directory Tree inventory overflow.
        let backend = TestBackend::new(100, 12);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.open_palette();
        let visible_rows = crate::layout::palette_layout(
            app.palette().items().len(),
            ratatui::layout::Rect::new(0, 0, 100, 12),
        )
        .visible_rows();
        assert!(
            app.palette().items().len() > visible_rows,
            "the test needs an inventory taller than the popup"
        );

        let (tx, _rx) = tokio::sync::mpsc::channel(8);
        for _ in 0..visible_rows {
            handle_mouse(
                crossterm::event::MouseEvent {
                    kind: crossterm::event::MouseEventKind::ScrollDown,
                    column: 0,
                    row: 0,
                    modifiers: crossterm::event::KeyModifiers::empty(),
                },
                &mut app,
                &mut terminal,
                tx.clone(),
            )
            .await
            .unwrap();
        }

        crate::view::prepare_frame(&mut app, terminal.size().unwrap().into());

        let selected = app.palette().selected_idx();
        let offset = app.palette().scroll_offset();
        assert!(
            offset > 0,
            "the wheel scrolled the viewport, not just the cursor"
        );
        assert!(
            (offset..offset + visible_rows).contains(&selected),
            "selection {selected} must stay inside the {visible_rows}-row window at {offset}"
        );
    }

    /// Issue #239: File Diff gained direct `D` / `E` bindings to match the palette
    /// entries. `$EDITOR` is mocked with a command whose effect on the file is
    /// observable, so this proves the key really reaches the editor handoff.
    #[cfg(unix)]
    #[tokio::test]
    #[allow(clippy::await_holding_lock)]
    async fn test_file_diff_e_key_launches_the_external_editor() {
        use crate::diff::FileInfo;
        use ratatui::backend::TestBackend;
        use ratatui::Terminal;
        use std::time::SystemTime;

        let _guard = crate::test_support::lock_env_tests();
        std::env::remove_var("VISUAL");
        std::env::set_var("EDITOR", "truncate -s 0");

        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "content").unwrap();
        std::fs::write(right.path().join("a.txt"), "other").unwrap();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        let mut app = App::new(left.path().to_path_buf(), right.path().to_path_buf());
        let info = FileInfo {
            is_dir: false,
            size: 7,
            modified: SystemTime::UNIX_EPOCH,
        };
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                depth: 0,
                relative_path: PathBuf::from("a.txt"),
                name: "a.txt".to_string(),
                state: crate::diff::DiffState::DifferentSameTime,
                left: Some(info.clone()),
                right: Some(info),
                ..Default::default()
            }]);
        app.apply_filter();
        app.directory_tree_mut().set_selected_idx(0);
        app.focus_left_pane();
        app.set_view_mode(crate::app::ViewMode::FileDiff);
        let (tx, _rx) = tokio::sync::mpsc::channel(8);

        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('E'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx.clone(),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(left.path().join("a.txt")).unwrap(),
            "",
            "`E` in File Diff must hand the focused side's file to $EDITOR"
        );
        assert_eq!(app.view_mode(), crate::app::ViewMode::FileDiff);

        // `D` shares the same dispatch line; with external diff tool disabled
        // it is a harmless no-op that keeps the diff session.
        app.set_external_diff_tool(crate::settings::DiffToolSetting::Disabled);
        handle_key(
            crossterm::event::KeyEvent::new(
                crossterm::event::KeyCode::Char('D'),
                crossterm::event::KeyModifiers::empty(),
            ),
            &mut app,
            &mut terminal,
            tx,
        )
        .await
        .unwrap();
        assert_eq!(app.view_mode(), crate::app::ViewMode::FileDiff);
    }
}
