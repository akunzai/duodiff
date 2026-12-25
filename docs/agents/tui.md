# TUI Architecture and Invariants

duodiff uses crossterm, ratatui, and tokio. Its state and event loop live in `src/main.rs`, `src/app.rs`, `src/event.rs`, and `src/input.rs`, with the sub-states `App` composes — the Directory Tree, File Diff, Config, Help, and the Command Palette — each in its own module under `src/app/`, as are the Compared pair and the copy, external-diff, and editor plans built from it (`src/app/compared_pair.rs`) and File Diff's loading and saving (`src/app/file_diff_session.rs`), the Inline panel — how the shared session follows the selected row, what the panel shows, and its toggle, focus request, fit, and per-row error (`src/app/inline_file_diff.rs`), and which Screen is shown and where Back leads (`src/app/navigation.rs`); handing the terminal to an external tool and back lives in `src/terminal.rs`; the background scan's lifecycle and task live in `src/scan.rs`; key bindings live in `src/keymap.rs`; diffing lives in `src/diff.rs`, `src/diff_view/` (the aligned rows, with the gutter width they wrap by in `gutter.rs` and hunk staging in `staging.rs`), and `src/diff_tool.rs`; a file's text as File Diff loads, edits, and writes it back lives in `src/text.rs`; view assembly and geometry live in `src/view.rs` and `src/layout.rs`; what a session starts from — the config, keymap, detected tools, and command-line overrides, resolved once — lives in `src/startup.rs`; rendering and configuration live in `src/ui.rs` (the Screen dispatch and the chrome every Screen shares — top bar, footer, loading, close button — with each Screen's painting under `src/ui/`: `tree.rs`, `file_diff.rs`, `help.rs`, `config.rs`, and `overlay.rs` for the Command Palette and confirm dialog), `src/theme.rs`, `src/settings.rs`, and `src/text_input.rs`; what Help says on each topic lives in `src/help.rs`; the key hints a click also runs, as lines the painter and hit testing share, live in `src/hints.rs`; writing to either root on disk — copies and saves — lives in `src/write.rs`; display width and line breaking live in `src/wrap.rs`; fitting text to a width lives in `src/fit.rs`.

Use `App` and `ViewMode` in `src/app.rs`, `DirectoryTreeState` and `FlatRow` in `src/app/directory_tree.rs`, `Keymap` in `src/keymap.rs`, `SettingsState` in `src/settings.rs`, `DiffRow` in `src/diff_view/mod.rs`, `ScreenView` in `src/view.rs`, and `topic_lines` in `src/help.rs` as the primary code references.

## Runtime invariants

- **TTY recovery**: Leave raw mode and the alternate screen on every exit path; run the event loop only through `run_app`.
- **Editor handoff**: Leave the TUI before spawning an external diff tool or editor, then restore it immediately.
- **Flat-row render**: Draw from `app.directory_tree().rows()`, which each tree change relists once; walking the tree on every frame becomes O(N²).
- **Diff-once**: Populate file-diff rows when entering `FileDiff`; keep file reads and diffing out of the draw loop. `view::diff` lends the painter only the rows the panes show, through `FileDiffState::window`; lending all of them makes every frame as slow as the file is long.
- **Focus green**: The focused pane border — left, right, or the inline File Diff panel — follows `focus_left_pane`, `focus_right_pane`, `focus_inline_panel`, and `cycle_tree_focus`. The panel's focus is derived (`App::inline_panel_focused`: it asked, and it is shown), never reset from frame preparation.
- **Modal capture**: While `confirm_modal().is_some()`, route all keyboard and mouse input to the modal; rescan after a confirmed copy.

## Architecture decisions

Read the relevant accepted ADR before changing `App` state shape or UI layout/draw seams, including simplify/ponytail cuts. Surface any conflict instead of silently reversing the decision:

- `docs/adr/0001-centralize-view-assembly.md` — frames prepare App presentation state, assemble a borrowed ScreenView, then render it through the pure UI seam.
- `docs/adr/0002-app-substate-and-view-dual-path.md` — Private sub-state and domain methods remain; test fixtures and the View/LayoutInputs dual path remain.
- `docs/adr/0003-centralize-command-semantics.md` — Command inventory, availability, execution, confirmation, and outcomes share one deep module interface.
- `docs/adr/0004-comparison-target.md` — File Diff reads its file pair from the comparison target, so a session started on two files has no Directory Tree behind it.
- `docs/adr/0005-directory-tree-apart-from-the-scan.md` — `DirectoryTreeState` owns the tree, expand state, rows, filter, and cursor and keeps them consistent; `ScanState` owns only the scan's lifecycle.
- `docs/adr/0006-scan-takes-its-roots-as-arguments.md` — a scan keeps its roots and ignore rules as arguments; do not bundle them into a parameter object until a scan can come from another kind of source.
- `docs/adr/0007-file-diff-loads-and-saves-in-one-place.md` — `FileDiffSession` owns File Diff's content, background load, and staged save; after startup every read of the pair goes through one background load, and a failed or cancelled reload keeps what was shown.
- `docs/adr/0008-share-file-diff-across-presentations.md` — the inline File Diff panel and full-screen File Diff present the same `FileDiffSession`; one background load per selected row, not one per presentation.
- `docs/adr/0009-inline-panel-follows-the-selection-by-polling.md` — the event loop asks the Inline panel once per pass; the panel module turns the facts into a decision, `App` carries it out, and a failed load is reported where the user is when it lands.
