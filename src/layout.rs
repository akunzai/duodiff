//! Pure screen geometry shared by frame preparation, rendering, and mouse hit
//! testing.
//!
//! A screen whose rows can be clicked returns its rows already placed — which
//! row sits on which line, wrapped to the width it is painted at — and the
//! painter and [`hit_test`] both read that placement. Neither computes a
//! row's position from its own count of lines.

use crate::commands::Command;
use crate::hints::Hint;
use crate::side::Side;
use crate::view::{
    BaseScreenView, ConfigRowView, ConfigView, ConfirmChoiceView, ConfirmView, HelpTopicView,
    HelpView, PopupView, ScreenView,
};
use ratatui::layout::{Constraint, Direction, Layout, Position, Rect};

/// The three regions every screen carries: a top bar naming the screen, the
/// content, and a footer.
///
/// Help and Config read their geometry from here so painting and mouse hit
/// testing cannot disagree about where the content starts (Issue #300).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenLayout {
    pub top_bar: Rect,
    pub body: Rect,
    pub footer: Rect,
}

/// Geometry of the Help screen, under a footer of `footer_rows`.
pub fn help_layout(footer_rows: u16, area: Rect) -> ScreenLayout {
    screen_layout(0, footer_rows, area)
}

/// Geometry of the Config screen, which keeps room for its settings list,
/// under a footer of `footer_rows`.
pub fn config_layout(footer_rows: u16, area: Rect) -> ScreenLayout {
    screen_layout(5, footer_rows, area)
}

/// One painted line of the Config list: which Config row it belongs to and,
/// for a row that wraps, the chunk of it this line shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigLine {
    pub row: usize,
    /// `Some` for a wrapped row's chunk; a one-line row is formatted by the
    /// painter from the row itself.
    pub chunk: Option<String>,
}

/// The Config list placed inside its bordered body: every line in painted
/// order, so painting and [`hit_test`] cannot disagree about which row sits
/// on which line.
#[derive(Clone, Debug)]
pub struct ConfigListLayout {
    /// The body less its border, where the lines go.
    pub list: Rect,
    pub lines: Vec<ConfigLine>,
    /// How many lines are scrolled off the top.
    pub scroll: usize,
}

impl ConfigListLayout {
    /// The lines that fit in the list, each with the one-row rect it is
    /// painted in.
    pub fn visible(&self) -> impl Iterator<Item = (Rect, &ConfigLine)> {
        let list = self.list;
        self.lines
            .iter()
            .skip(self.scroll)
            .take(usize::from(list.height))
            .enumerate()
            .map(move |(offset, line)| {
                let y = list.y + u16::try_from(offset).unwrap_or(u16::MAX);
                (Rect::new(list.x, y, list.width, 1), line)
            })
    }

    /// The Config row painted on terminal row `y`, if any.
    pub fn row_at(&self, y: u16) -> Option<usize> {
        if !rows_contain(self.list, y) {
            return None;
        }
        self.lines
            .get(self.scroll + usize::from(y - self.list.y))
            .map(|line| line.row)
    }

    /// The lines that must be on screen while row `selected` is selected:
    /// the row itself and whatever sits between it and the selectable row
    /// before it, such as the header naming its group. The last selectable
    /// row also brings the read-only rows after it, as far as they fit below
    /// it, since no other selection can.
    pub fn reveal(&self, view: &ConfigView) -> std::ops::Range<usize> {
        let selected = view.selected_idx;
        let from_row = view.rows[..selected.min(view.rows.len())]
            .iter()
            .rposition(|row| row.control.is_selectable())
            .map_or(0, |previous| previous + 1);
        let start = self
            .lines
            .iter()
            .position(|line| line.row >= from_row)
            .unwrap_or(self.lines.len());
        let Some(first) = self.lines.iter().position(|line| line.row == selected) else {
            return start..start;
        };
        let last_selectable = !view
            .rows
            .iter()
            .skip(selected + 1)
            .any(|row| row.control.is_selectable());
        let end = if last_selectable {
            self.lines.len().min(first + usize::from(self.list.height))
        } else {
            self.lines
                .iter()
                .rposition(|line| line.row == selected)
                .map_or(first + 1, |last| last + 1)
        };
        start..end.max(first + 1)
    }
}

/// Place `view`'s rows inside the Config `body`, wrapping each multi-line row
/// to the list's width.
pub fn config_list_layout(view: &ConfigView, body: Rect) -> ConfigListLayout {
    let list = inner(body);
    let width = usize::from(list.width).max(1);
    let mut lines = Vec::new();
    for (row, config_row) in view.rows.iter().enumerate() {
        match &config_row.view {
            ConfigRowView::MutedLines(raw_lines) => {
                for raw in raw_lines {
                    for chunk in crate::wrap::lines(raw, width) {
                        lines.push(ConfigLine {
                            row,
                            chunk: Some(chunk),
                        });
                    }
                }
            }
            _ => lines.push(ConfigLine { row, chunk: None }),
        }
    }
    ConfigListLayout {
        list,
        lines,
        scroll: view.scroll,
    }
}

/// Help's body placed inside its border: which topic-index entry or topic
/// line sits on each row, shared by painting and [`hit_test`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelpBodyLayout {
    /// The body less its border.
    pub text: Rect,
    /// The first entry or line painted.
    pub first: usize,
    /// How many entries or lines there are.
    pub count: usize,
}

impl HelpBodyLayout {
    /// The entries or lines that fit, each with the one-row rect it is
    /// painted in.
    pub fn visible(&self) -> impl Iterator<Item = (Rect, usize)> {
        let text = self.text;
        (self.first..self.count)
            .take(usize::from(text.height))
            .enumerate()
            .map(move |(offset, index)| {
                let y = text.y + u16::try_from(offset).unwrap_or(u16::MAX);
                (Rect::new(text.x, y, text.width, 1), index)
            })
    }

    /// The entry or line painted on terminal row `y`, if any.
    pub fn index_at(&self, y: u16) -> Option<usize> {
        if !rows_contain(self.text, y) {
            return None;
        }
        let index = self.first + usize::from(y - self.text.y);
        (index < self.count).then_some(index)
    }
}

/// Place Help's topic index, or its open topic's lines, inside `body`.
pub fn help_body_layout(view: &HelpView<'_>, body: Rect) -> HelpBodyLayout {
    let text = inner(body);
    if view.index_open {
        // Scrolled only as far as keeps the selected topic on the last row.
        let first = (view.index_sel + 1).saturating_sub(usize::from(text.height));
        HelpBodyLayout {
            text,
            first,
            count: HelpTopicView::all().len(),
        }
    } else {
        HelpBodyLayout {
            text,
            first: usize::from(view.scroll),
            count: view.lines.len(),
        }
    }
}

/// One row of top bar, `footer_rows` of footer, and `min_body` rows of
/// content the footer may not eat into.
fn screen_layout(min_body: u16, footer_rows: u16, area: Rect) -> ScreenLayout {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(min_body),
            Constraint::Length(footer_rows),
        ])
        .split(area);
    ScreenLayout {
        top_bar: chunks[0],
        body: chunks[1],
        footer: chunks[2],
    }
}

/// Rect of a screen's close button within `area`, or `None` when `area` is too
/// narrow to carry one.
///
/// Single owner of that geometry: painting (`ui::draw_close_button`) and
/// [`hit_test`] must agree on it.
pub fn close_button_rect(area: Rect) -> Option<Rect> {
    if area.width < 6 {
        return None;
    }
    Some(Rect {
        x: area.x + area.width.saturating_sub(5),
        y: area.y,
        width: 3,
        height: 1,
    })
}

#[derive(Clone, Copy, Debug)]
pub struct TreeLayoutInputs {
    /// How many rows the footer's view lists.
    pub footer_rows: u16,
    /// Whether the inline File Diff panel has something to show for the
    /// selected row (`App::inline_file_diff_state`). The panel still hides
    /// when the terminal is too short for both it and the tree
    /// ([`MIN_PANEL_ROWS`] each) — a data want is not a layout guarantee.
    pub inline_panel_requested: bool,
    /// The panel's share of the body height, within
    /// [`crate::settings::INLINE_DIFF_HEIGHT_MIN`]..=[`crate::settings::INLINE_DIFF_HEIGHT_MAX`]
    /// (`AppSettings::inline_diff_height_percent`).
    pub inline_panel_percent: u8,
    /// What the panel's File Diff is laid out by, once it is ready to paint
    /// one; `None` while it loads or reports why it cannot.
    pub inline_diff: Option<DiffLayoutInputs>,
}

/// The fewest rows either the tree or the inline panel is shown with; below
/// this the inline panel hides and the tree keeps the whole body, rather
/// than painting either one unusably short.
pub const MIN_PANEL_ROWS: u16 = 5;

pub struct TreeLayout {
    pub top_bar: Rect,
    pub left: Rect,
    pub indicator: Rect,
    pub right: Rect,
    pub footer: Rect,
    /// The inline File Diff panel, when both it has something to show and
    /// the terminal is tall enough for it alongside the tree.
    pub inline: Option<InlinePanelLayout>,
    /// Whether the terminal has room for the panel beside the tree, asked
    /// even while it shows nothing, so focus does not hinge on a load in
    /// flight.
    pub inline_fits: bool,
}

/// The inline File Diff panel's place: its bordered area and, once its diff
/// is ready, that diff's layout inside the border — computed by the same
/// function from the same inputs for frame preparation, which sizes the
/// viewport by it, and for the painter, which draws into it.
pub struct InlinePanelLayout {
    pub area: Rect,
    pub diff: Option<DiffLayout>,
}

pub fn tree_layout(inputs: &TreeLayoutInputs, area: Rect) -> TreeLayout {
    let footer_height = inputs.footer_rows;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(footer_height),
        ])
        .split(area);
    let split = split_inline_panel(inputs.inline_panel_percent, chunks[1]);
    let inline_fits = split.is_some();
    let (tree_area, inline) = match split.filter(|_| inputs.inline_panel_requested) {
        Some((tree_area, area)) => {
            let diff = inputs
                .inline_diff
                .map(|diff| inline_diff_layout(&diff, inner(area)));
            (tree_area, Some(InlinePanelLayout { area, diff }))
        }
        None => (chunks[1], None),
    };
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(30),
            Constraint::Length(4),
            Constraint::Min(30),
        ])
        .split(tree_area);
    TreeLayout {
        top_bar: chunks[0],
        left: body[0],
        indicator: body[1],
        right: body[2],
        footer: chunks[2],
        inline,
        inline_fits,
    }
}

/// Split the Directory Tree's body into the tree's share and the inline
/// panel's, or `None` when the two cannot both keep [`MIN_PANEL_ROWS`].
fn split_inline_panel(percent: u8, available: Rect) -> Option<(Rect, Rect)> {
    let percent = u32::from(percent.clamp(
        crate::settings::INLINE_DIFF_HEIGHT_MIN,
        crate::settings::INLINE_DIFF_HEIGHT_MAX,
    ));
    let inline_height = ((u32::from(available.height) * percent) / 100) as u16;
    let tree_height = available.height.saturating_sub(inline_height);
    if inline_height < MIN_PANEL_ROWS || tree_height < MIN_PANEL_ROWS {
        return None;
    }
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(tree_height),
            Constraint::Length(inline_height),
        ])
        .split(available);
    Some((chunks[0], chunks[1]))
}

#[derive(Clone, Copy, Debug)]
pub struct DiffLayoutInputs {
    pub has_changes: bool,
    /// Whether there is a pair to show — the same answer that gives File
    /// Diff its info, from `view`. Without one, no panes are painted.
    pub has_pair: bool,
    /// How many rows the footer's view lists.
    pub footer_rows: u16,
}

pub struct DiffLayout {
    pub top_bar: Rect,
    pub notice: Rect,
    pub info_left: Rect,
    pub info_right: Rect,
    pub left: Rect,
    pub right: Rect,
    pub footer: Rect,
    pub show_identical: bool,
}

impl DiffLayout {
    /// `(height, width)` of each pane's text, inside its border — what File
    /// Diff scrolls and wraps by.
    pub fn pane_text_size(&self) -> (usize, usize) {
        let text = inner(self.left);
        (usize::from(text.height), usize::from(text.width))
    }

    /// The line of either pane painted at `at`, counted from the top one.
    fn line_at(&self, at: Position) -> Option<HitTarget> {
        [(Side::Left, self.left), (Side::Right, self.right)]
            .into_iter()
            .map(|(side, pane)| (side, inner(pane)))
            .find(|(_, text)| text.contains(at))
            .map(|(side, text)| HitTarget::DiffLine(side, usize::from(at.y - text.y)))
    }
}

/// Columns each level of the tree is indented by.
pub(crate) const TREE_INDENT: usize = 2;
/// Columns a row's disclosure marker takes, the gap after it included.
pub(crate) const TREE_MARKER_WIDTH: usize = 2;

/// The columns of `side`'s pane that show `row`'s disclosure marker, if that
/// side has one: a directory in the unfiltered tree, whose rows are nested.
fn tree_marker_columns(
    row: &crate::view::TreeRowView<'_>,
    side: Side,
    is_filter_active: bool,
) -> Option<std::ops::Range<usize>> {
    let info = match side {
        Side::Left => row.left,
        Side::Right => row.right,
    }?;
    let start = row.depth * TREE_INDENT;
    (info.is_dir && !is_filter_active).then(|| start..start + TREE_MARKER_WIDTH)
}

pub fn diff_layout(inputs: &DiffLayoutInputs, area: Rect) -> DiffLayout {
    layout_diff(inputs, area, 1)
}

/// File Diff inside the Inline panel: no top bar of its own, so the diff
/// starts on the panel's first row (#466).
fn inline_diff_layout(inputs: &DiffLayoutInputs, area: Rect) -> DiffLayout {
    layout_diff(inputs, area, 0)
}

fn layout_diff(inputs: &DiffLayoutInputs, area: Rect, top_bar_rows: u16) -> DiffLayout {
    let show_identical = !inputs.has_changes && inputs.has_pair;
    let header_height = top_bar_rows + u16::from(show_identical);
    let footer_height = inputs.footer_rows;
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(header_height),
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(footer_height),
        ])
        .split(area);
    let header = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(top_bar_rows), Constraint::Min(0)])
        .split(chunks[0]);
    let info = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(chunks[1]);
    let body = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(chunks[2]);
    DiffLayout {
        top_bar: header[0],
        notice: header[1],
        info_left: info[0],
        info_right: info[1],
        left: body[0],
        right: body[1],
        footer: chunks[3],
        show_identical,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExclusionEditorLayout {
    pub popup: Rect,
    pub hint: Rect,
    pub list: Rect,
}

impl ExclusionEditorLayout {
    pub fn visible_rows(&self) -> usize {
        self.list.height as usize
    }
}

pub fn exclusion_editor_layout(item_count: usize, area: Rect) -> ExclusionEditorLayout {
    const MIN_WIDTH: u16 = 32;
    const MAX_WIDTH: u16 = 96;
    const CHROME_HEIGHT: u16 = 3;
    let width = area
        .width
        .saturating_sub(4)
        .clamp(MIN_WIDTH, MAX_WIDTH)
        .min(area.width);
    let wanted = CHROME_HEIGHT.saturating_add(item_count.max(1) as u16);
    let height = wanted
        .min(area.height.saturating_sub(2))
        .max(CHROME_HEIGHT.min(area.height));
    let popup = centered_rect(width, height, area);
    let inner = Rect {
        x: popup.x.saturating_add(1),
        y: popup.y.saturating_add(1),
        width: popup.width.saturating_sub(2),
        height: popup.height.saturating_sub(2),
    };
    let hint = Rect {
        height: inner.height.min(1),
        ..inner
    };
    let list = Rect {
        y: inner.y.saturating_add(hint.height),
        height: inner.height.saturating_sub(hint.height),
        ..inner
    };
    ExclusionEditorLayout { popup, hint, list }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaletteLayout {
    pub popup: Rect,
    pub query: Rect,
    pub separator: Rect,
    pub list: Rect,
}

pub const PALETTE_MAX_WIDTH: u16 = 96;

impl PaletteLayout {
    pub fn visible_rows(&self) -> usize {
        self.list.height as usize
    }
}

pub fn palette_layout(item_count: usize, area: Rect) -> PaletteLayout {
    const MIN_WIDTH: u16 = 40;
    const CHROME_HEIGHT: u16 = 4;
    let width = (area.width * 4 / 5)
        .clamp(MIN_WIDTH, PALETTE_MAX_WIDTH)
        .min(area.width);
    let wanted_rows = (item_count.max(1) as u16).saturating_add(CHROME_HEIGHT);
    let height = wanted_rows
        .min(area.height)
        .max(CHROME_HEIGHT.min(area.height));
    let popup = centered_rect(width, height, area);
    let inner = Rect {
        x: popup.x.saturating_add(1),
        y: popup.y.saturating_add(1),
        width: popup.width.saturating_sub(2),
        height: popup.height.saturating_sub(2),
    };
    let query = Rect {
        height: inner.height.min(1),
        ..inner
    };
    let separator = Rect {
        y: inner.y.saturating_add(1),
        height: inner.height.saturating_sub(1).min(1),
        ..inner
    };
    let list = Rect {
        y: inner.y.saturating_add(2),
        height: inner.height.saturating_sub(2),
        ..inner
    };
    PaletteLayout {
        popup,
        query,
        separator,
        list,
    }
}

// Fixed spacing around the top bar's right-aligned Config/Help column: a
// leading space, a two-space gap between the links, and a trailing space.
// Named so `ui::draw_top_bar_content` (render) and `top_bar_links` (hit-test)
// read from the same source and cannot drift apart.
const TOPBAR_LEAD_SPACE: u16 = 1;
pub(crate) const TOPBAR_GAP: &str = "  ";
const TOPBAR_TRAIL_SPACE: u16 = 1;

/// The top bar's `[left title, right Config/Help column]` split. Shared by
/// `ui::draw_top_bar_content` (render) and `top_bar_links` (hit-test) so the column
/// boundary itself — not just the text within it — cannot drift between them.
pub(crate) fn top_bar_columns(area: Rect) -> (Rect, Rect) {
    let layout = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(30), Constraint::Length(22)])
        .split(area);
    (layout[0], layout[1])
}

/// One top bar link's text, derived from the keymap so the label always
/// names the key that actually triggers it (Issue #339). `key` is `None`
/// when the Command has no key — the link still renders, just without a key
/// to highlight, and stays clickable.
///
/// The default keymap's Config ("C") and Help ("?") chords render as the
/// canonical embed (e.g. "(C)onfig"); any other chord — or no chord at all —
/// falls back to `Label (key)` / `Label`, so a remap never claims a key it
/// does not have.
#[cfg_attr(test, derive(Debug, PartialEq))]
pub(crate) struct TopBarLink {
    /// `(text, highlighted)` pairs `draw_top_bar_content` renders in order;
    /// `top_bar_links` sums their widths for the same Rect.
    pub(crate) parts: Vec<(String, bool)>,
}

impl TopBarLink {
    fn new(key: Option<&str>, canonical_key: &str, embed_suffix: &str, label: &str) -> Self {
        let parts = match key {
            Some(k) if k == canonical_key => vec![
                ("(".to_string(), false),
                (k.to_string(), true),
                (format!("){embed_suffix}"), false),
            ],
            Some(k) => vec![
                (format!("{label} ("), false),
                (k.to_string(), true),
                (")".to_string(), false),
            ],
            None => vec![(label.to_string(), false)],
        };
        Self { parts }
    }

    fn width(&self) -> u16 {
        self.parts
            .iter()
            .map(|(text, _)| crate::wrap::display_width(text) as u16)
            .sum()
    }
}

pub(crate) fn top_bar_links_text(
    config_key: Option<&str>,
    help_key: Option<&str>,
) -> (TopBarLink, TopBarLink) {
    (
        TopBarLink::new(config_key, "C", "onfig", "Config"),
        TopBarLink::new(help_key, "?", "Help", "Help"),
    )
}

/// The clickable Rects for the top bar's Config/Help links, derived from the
/// same [`TopBarLink`] text `ui::draw_top_bar_content` renders — so the two
/// cannot drift apart. `area` is the top-bar's Rect (row 0, full width) —
/// same `Constraint::Length(22)` right column `draw_top_bar_content` splits
/// out. Each link's Rect covers its own text (e.g. "(C)onfig" or "Config
/// (x)"), not the surrounding lead space / gap / trailing space.
pub struct TopBarLinks {
    pub config: Rect,
    pub help: Rect,
}

pub fn top_bar_links(config_key: Option<&str>, help_key: Option<&str>, area: Rect) -> TopBarLinks {
    let (_, col) = top_bar_columns(area);
    let (config_link, help_link) = top_bar_links_text(config_key, help_key);
    let config_width = config_link.width();
    let help_width = help_link.width();

    let total_width = TOPBAR_LEAD_SPACE
        + config_width
        + TOPBAR_GAP.len() as u16
        + help_width
        + TOPBAR_TRAIL_SPACE;
    let text_start = col.x + col.width.saturating_sub(total_width);

    let config_x = text_start + TOPBAR_LEAD_SPACE;
    let help_x = config_x + config_width + TOPBAR_GAP.len() as u16;

    TopBarLinks {
        config: Rect {
            x: config_x,
            y: col.y,
            width: config_width,
            height: 1,
        },
        help: Rect {
            x: help_x,
            y: col.y,
            width: help_width,
            height: 1,
        },
    }
}

/// Horizontal and vertical padding between the confirm popup's border and its
/// text, so a path never runs into the frame.
pub(crate) const CONFIRM_PAD_X: u16 = 2;
pub(crate) const CONFIRM_PAD_Y: u16 = 1;
/// The popup tracks three quarters of the terminal between these bounds, so a
/// long path stays on one line without the dialog sprawling on a large screen.
const CONFIRM_MIN_WIDTH: u16 = 52;
const CONFIRM_MAX_WIDTH: u16 = 96;
/// Blank columns between two adjacent choice chips.
pub(crate) const CONFIRM_BUTTON_GAP: usize = 2;

/// One row of the confirm popup's body, in paint order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfirmRow {
    Headline(String),
    Text(String),
    Blank,
    /// The choices, by index into [`ConfirmView::choices`], sharing one row.
    Choices(std::ops::Range<usize>),
}

/// Geometry of the confirm popup: its rect and the wrapped body that sized it.
///
/// The painter draws these rows and hit testing reads the same rect, so the
/// close button is where it is painted (the popup's height follows the body).
#[derive(Clone, Debug)]
pub struct ConfirmLayout {
    pub popup: Rect,
    pub rows: Vec<ConfirmRow>,
}

impl ConfirmLayout {
    /// The choice whose chip is painted at `at`, by index into
    /// [`ConfirmView::choices`]. A row of chips is centered as ratatui centers
    /// a line, and one the popup has no room for is not painted.
    pub fn choice_at(&self, choices: &[ConfirmChoiceView<'_>], at: Position) -> Option<usize> {
        let body = Rect {
            x: self.popup.x + 1 + CONFIRM_PAD_X,
            y: self.popup.y + 1 + CONFIRM_PAD_Y,
            width: self.popup.width.saturating_sub(2 + 2 * CONFIRM_PAD_X),
            height: self.popup.height.saturating_sub(2 + 2 * CONFIRM_PAD_Y),
        };
        if !body.contains(at) {
            return None;
        }
        let ConfirmRow::Choices(range) = self.rows.get(usize::from(at.y - body.y))? else {
            return None;
        };
        let width = |i: usize| crate::wrap::display_width(&confirm_chip_text(&choices[i]));
        let row_width =
            range.clone().map(width).sum::<usize>() + CONFIRM_BUTTON_GAP * (range.len() - 1);
        let column = usize::from(at.x - body.x);
        let mut start = (usize::from(body.width) / 2).saturating_sub(row_width / 2);
        for i in range.clone() {
            let end = start + width(i);
            if (start..end).contains(&column) {
                return Some(i);
            }
            start = end + CONFIRM_BUTTON_GAP;
        }
        None
    }
}

pub fn confirm_layout(view: &ConfirmView<'_>, area: Rect) -> ConfirmLayout {
    let width = (area.width * 3 / 4)
        .clamp(CONFIRM_MIN_WIDTH, CONFIRM_MAX_WIDTH)
        .min(area.width);
    // Two borders plus the horizontal padding on each side.
    let inner_width = (width as usize)
        .saturating_sub(2 + 2 * CONFIRM_PAD_X as usize)
        .max(1);

    let mut rows = Vec::new();
    if !view.headline.is_empty() {
        for chunk in crate::wrap::lines(view.headline, inner_width) {
            rows.push(ConfirmRow::Headline(chunk));
        }
        if !view.lines.is_empty() {
            rows.push(ConfirmRow::Blank);
        }
    }
    for line in view.lines {
        if line.is_empty() {
            rows.push(ConfirmRow::Blank);
            continue;
        }
        for chunk in crate::wrap::lines_with_hanging_indent(line, inner_width) {
            rows.push(ConfirmRow::Text(chunk));
        }
    }
    if !rows.is_empty() {
        rows.push(ConfirmRow::Blank);
    }
    rows.extend(
        confirm_choice_rows(&view.choices, inner_width)
            .into_iter()
            .map(ConfirmRow::Choices),
    );

    // Two borders plus the vertical padding above and below the body.
    let height = (rows.len() as u16 + 2 + 2 * CONFIRM_PAD_Y).min(area.height);
    ConfirmLayout {
        popup: centered_rect(width, height, area),
        rows,
    }
}

/// The label a choice chip shows, e.g. ` [Y] Yes `.
pub(crate) fn confirm_chip_text(choice: &ConfirmChoiceView<'_>) -> String {
    format!(" [{}] {} ", choice.key.to_ascii_uppercase(), choice.label)
}

/// Group the choice chips into rows, wrapping onto further rows rather than
/// clipping when they do not all fit — every way out of a dialog has to stay
/// reachable on a small terminal (Issue #235).
pub(crate) fn confirm_choice_rows(
    choices: &[ConfirmChoiceView<'_>],
    inner_width: usize,
) -> Vec<std::ops::Range<usize>> {
    let mut rows = Vec::new();
    let mut start = 0usize;
    let mut used = 0usize;
    for (i, choice) in choices.iter().enumerate() {
        let chip_width = crate::wrap::display_width(&confirm_chip_text(choice));
        if i > start && used + CONFIRM_BUTTON_GAP + chip_width > inner_width {
            rows.push(start..i);
            start = i;
            used = 0;
        } else if i > start {
            used += CONFIRM_BUTTON_GAP;
        }
        used += chip_width;
    }
    if start < choices.len() {
        rows.push(start..choices.len());
    }
    rows
}

/// What a mouse position lands on in a painted frame.
///
/// Names the thing under the pointer, not what to do about it: the mouse
/// adapter maps each target to a Command or a state change, because that
/// depends on application state this module does not see (ADR-0003).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HitTarget {
    /// Inside the Confirm popup or the exclusion editor's reach but on nothing
    /// clickable: a modal absorbs every position it does not claim.
    Modal,
    /// A progress popup with no mouse action; do not click the rows beneath it.
    Loading,
    ConfirmClose,
    /// An index into the Confirm dialog's choices.
    ConfirmChoice(usize),
    TopBarLink(Command),
    /// Inside the Command Palette but on nothing clickable.
    Palette,
    PaletteClose,
    /// An index into the palette's items, scroll applied; may be past the end.
    PaletteItem(usize),
    PaletteOutside,
    /// The close button of Help, Config, or File Diff.
    ScreenClose,
    /// An index into the Directory Tree's rows, scroll applied; may be past the end.
    TreeRow(usize),
    /// The disclosure marker of the directory at this index into the rows.
    TreeMarker(usize),
    /// A line of that side's File Diff pane, counted from the top one shown, on the
    /// Screen or in the Inline panel; may be past the diff's end.
    DiffLine(Side, usize),
    /// The inline File Diff panel below the tree panes, but on no diff line.
    InlinePanel,
    /// An index into the Config rows.
    ConfigRow(usize),
    /// An index into the Help topic index.
    HelpTopic(usize),
    RepositoryLink,
    /// An index into the exclusion editor's rules, scroll applied; may be past the end.
    ExclusionRow(usize),
    /// A key hint in the footer or the exclusion editor.
    Hint(Hint),
}

/// Resolve `(column, row)` against `screen` painted into `area`: the popup or
/// exclusion editor first, then the top bar, then the base screen. A top bar link outside
/// the palette stays reachable while it is open.
pub fn hit_test(screen: &ScreenView<'_>, area: Rect, column: u16, row: u16) -> Option<HitTarget> {
    let at = Position::new(column, row);
    if let Some(PopupView::Confirm(confirm)) = &screen.popup {
        let layout = confirm_layout(confirm, area);
        return Some(if close_button_contains(layout.popup, at) {
            HitTarget::ConfirmClose
        } else {
            layout
                .choice_at(&confirm.choices, at)
                .map_or(HitTarget::Modal, HitTarget::ConfirmChoice)
        });
    }
    if let BaseScreenView::Config(config) = &screen.base {
        if let Some(editor) = &config.exclusion_editor {
            let layout = exclusion_editor_layout(editor.draft.len(), area);
            let target = if layout.hint.contains(at) {
                crate::hints::exclusion_editor(editor.editing, editor.theme)
                    .at(column - layout.hint.x)
                    .map(HitTarget::Hint)
            } else {
                layout.list.contains(at).then(|| {
                    HitTarget::ExclusionRow(editor.scroll_offset + usize::from(row - layout.list.y))
                })
            };
            return Some(target.unwrap_or(HitTarget::Modal));
        }
    }

    // The palette covers the top bar too when it runs the full height.
    if let Some(PopupView::Palette(palette)) = &screen.popup {
        let layout = palette_layout(palette.items.len(), area);
        if layout.popup.contains(at) {
            return Some(if close_button_contains(layout.popup, at) {
                HitTarget::PaletteClose
            } else if layout.list.contains(at) {
                HitTarget::PaletteItem(palette.scroll_offset + usize::from(row - layout.list.y))
            } else {
                HitTarget::Palette
            });
        }
    }

    if matches!(screen.popup, Some(PopupView::Loading(_))) && loading_popup(area).contains(at) {
        return Some(HitTarget::Loading);
    }

    let (top_bar, footer_area, footer) = match &screen.base {
        BaseScreenView::DirectoryTree(view) => {
            let layout = tree_layout(&view.layout_inputs, area);
            (layout.top_bar, layout.footer, &view.footer)
        }
        BaseScreenView::FileDiff(view) => {
            let layout = diff_layout(&view.layout_inputs, area);
            (layout.top_bar, layout.footer, &view.footer)
        }
        BaseScreenView::Config(view) => {
            let layout = config_layout(view.footer.height(), area);
            (layout.top_bar, layout.footer, &view.footer)
        }
        BaseScreenView::Help(view) => {
            let layout = help_layout(view.footer.height(), area);
            (layout.top_bar, layout.footer, &view.footer)
        }
    };
    if top_bar.contains(at) {
        let links = top_bar_links(
            screen.top_bar.config_key.as_deref(),
            screen.top_bar.help_key.as_deref(),
            top_bar,
        );
        return if links.config.contains(at) {
            Some(HitTarget::TopBarLink(Command::Config))
        } else if links.help.contains(at) {
            Some(HitTarget::TopBarLink(Command::Help))
        } else {
            None
        };
    }
    if matches!(screen.popup, Some(PopupView::Palette(_))) {
        return Some(HitTarget::PaletteOutside);
    }
    if footer_area.contains(at) {
        let row = footer.rows.get(usize::from(row - footer_area.y))?;
        return crate::hints::footer_row(row, footer, usize::from(footer_area.width))
            .at(column - footer_area.x)
            .map(HitTarget::Hint);
    }

    match &screen.base {
        BaseScreenView::DirectoryTree(view) => {
            let layout = tree_layout(&view.layout_inputs, area);
            if let Some(panel) = layout.inline.filter(|panel| panel.area.contains(at)) {
                let line = panel.diff.and_then(|diff| diff.line_at(at));
                return Some(line.unwrap_or(HitTarget::InlinePanel));
            }
            // Rows span the full width: both panes and the indicator between
            // them show the same row.
            let list = inner(layout.left);
            let offset = usize::from(row.checked_sub(list.y)?);
            if offset >= view.content.visible_height {
                return None;
            }
            let index = view.content.scroll_offset + offset;
            let on_marker = view.content.rows.get(index).is_some_and(|row| {
                Side::BOTH.into_iter().any(|side| {
                    let pane = inner(match side {
                        Side::Left => layout.left,
                        Side::Right => layout.right,
                    });
                    pane.contains(at)
                        && tree_marker_columns(&row, side, view.content.is_filter_active)
                            .is_some_and(|columns| columns.contains(&usize::from(at.x - pane.x)))
                })
            });
            Some(if on_marker {
                HitTarget::TreeMarker(index)
            } else {
                HitTarget::TreeRow(index)
            })
        }
        BaseScreenView::FileDiff(view) => {
            // With nothing to show, the painter draws no panes and no close
            // button, so nothing here is a target.
            if !view.layout_inputs.has_pair {
                return None;
            }
            let layout = diff_layout(&view.layout_inputs, area);
            if close_button_contains(layout.right, at) {
                return Some(HitTarget::ScreenClose);
            }
            layout.line_at(at)
        }
        BaseScreenView::Config(view) => {
            let body = config_layout(view.footer.height(), area).body;
            if close_button_contains(body, at) {
                return Some(HitTarget::ScreenClose);
            }
            config_list_layout(&view.content, body)
                .row_at(row)
                .map(HitTarget::ConfigRow)
        }
        BaseScreenView::Help(view) => {
            let body = help_layout(view.footer.height(), area).body;
            if close_button_contains(body, at) {
                return Some(HitTarget::ScreenClose);
            }
            let layout = help_body_layout(&view.content, body);
            let index = layout.index_at(row)?;
            if view.content.index_open {
                return Some(HitTarget::HelpTopic(index));
            }
            // The URL follows the line's two-column indent.
            let link = matches!(
                view.content.lines.get(index),
                Some(crate::help::HelpLine::Link(_))
            );
            (link && column >= layout.text.x + 2).then_some(HitTarget::RepositoryLink)
        }
    }
}

/// The cells of the button painted at `at`: the key hint, dialog choice, close
/// button, disclosure marker, or link a click there would press. List rows are
/// not buttons.
pub fn button_at(screen: &ScreenView<'_>, area: Rect, at: Position) -> Option<Rect> {
    let target = hit_test(screen, area, at.x, at.y).filter(|target| {
        matches!(
            target,
            HitTarget::ConfirmClose
                | HitTarget::ConfirmChoice(_)
                | HitTarget::TopBarLink(_)
                | HitTarget::PaletteClose
                | HitTarget::ScreenClose
                | HitTarget::TreeMarker(_)
                | HitTarget::Hint(_)
        )
    })?;
    // A button is one unbroken run of cells on one row, so walk out to its
    // ends rather than have every target carry its own rect.
    let same = |x: &u16| hit_test(screen, area, *x, at.y) == Some(target);
    let left = (area.x..at.x).rev().take_while(same).last().unwrap_or(at.x);
    let right = (at.x..area.right()).take_while(same).last().unwrap_or(at.x);
    Some(Rect::new(left, at.y, right - left + 1, 1))
}

fn close_button_contains(area: Rect, at: Position) -> bool {
    close_button_rect(area).is_some_and(|button| button.contains(at))
}

/// `area` less its one-cell border.
pub(crate) fn inner(area: Rect) -> Rect {
    Rect {
        x: area.x.saturating_add(1),
        y: area.y.saturating_add(1),
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}

fn rows_contain(area: Rect, row: u16) -> bool {
    row >= area.y && row < area.y + area.height
}

/// Shared geometry for painting and swallowing clicks on the progress popup.
pub(crate) fn loading_popup(area: Rect) -> Rect {
    centered_rect(area.width.min(54), area.height.min(7), area)
}

/// Center a `width` x `height` popup inside `parent`.
///
/// Private so every popup's rect comes from its own layout function, which
/// painting and [`hit_test`] share.
fn centered_rect(width: u16, height: u16, parent: Rect) -> Rect {
    let rows = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length((parent.height.saturating_sub(height)) / 2),
            Constraint::Length(height),
            Constraint::Min(0),
        ])
        .split(parent);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Length((parent.width.saturating_sub(width)) / 2),
            Constraint::Length(width),
            Constraint::Min(0),
        ])
        .split(rows[1])[1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, ViewMode};
    use ratatui::backend::TestBackend;
    use ratatui::Terminal;
    use std::path::PathBuf;

    const AREA: Rect = Rect {
        x: 0,
        y: 0,
        width: 80,
        height: 24,
    };

    fn app_on(view_mode: ViewMode) -> App {
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        if view_mode == ViewMode::FileDiff {
            // File Diff paints its panes, and the close button on them, only
            // for a row with content.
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
            app.directory_tree_mut().set_selected_idx(0);
        }
        app.set_view_mode(view_mode);
        crate::view::prepare_frame(&mut app, AREA);
        app
    }

    /// Paint `screen` the way the event loop does and return every cell that
    /// starts a `[x]` close button: one set into a border, unlike Config's
    /// `[x]` checkboxes.
    fn painted_close_buttons(screen: &ScreenView<'_>) -> Vec<Position> {
        let mut terminal = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
        terminal.draw(|f| crate::ui::draw(f, screen)).unwrap();
        let buffer = terminal.backend().buffer();
        let symbol = |x: u16, y: u16| buffer.cell((x, y)).map(|c| c.symbol().to_string());
        let mut found = Vec::new();
        for y in 0..AREA.height {
            for x in 1..AREA.width.saturating_sub(2) {
                if symbol(x - 1, y).as_deref() == Some("─")
                    && symbol(x, y).as_deref() == Some("[")
                    && symbol(x + 1, y).as_deref() == Some("x")
                    && symbol(x + 2, y).as_deref() == Some("]")
                {
                    found.push(Position::new(x, y));
                }
            }
        }
        found
    }

    fn hit(screen: &ScreenView<'_>, at: Position) -> Option<HitTarget> {
        hit_test(screen, AREA, at.x, at.y)
    }

    /// The Inline panel is not a Screen, so it has no Back to close it
    /// with: it paints no close button, which would not be a close target
    /// (#466).
    #[test]
    fn the_inline_panel_paints_no_close_button() {
        let left = tempfile::tempdir().unwrap();
        let right = tempfile::tempdir().unwrap();
        std::fs::write(left.path().join("a.txt"), "one\ntwo\n").unwrap();
        std::fs::write(right.path().join("a.txt"), "one\nTWO\n").unwrap();
        let mut app = App::new(left.path().to_path_buf(), right.path().to_path_buf());
        let info = crate::test_support::file_info(false);
        app.directory_tree_mut()
            .set_flat_rows(vec![crate::app::FlatRow {
                relative_path: PathBuf::from("a.txt"),
                name: "a.txt".to_string(),
                left: Some(info.clone()),
                right: Some(info),
                ..Default::default()
            }]);
        app.apply_filter();
        app.toggle_inline_file_diff();
        app.sync_inline_file_diff();
        app.finish_file_diff_load();
        crate::view::prepare_frame(&mut app, AREA);
        let screen = crate::view::assemble(&app);
        let BaseScreenView::DirectoryTree(view) = &screen.base else {
            panic!("on the Directory Tree");
        };
        assert!(
            tree_layout(&view.layout_inputs, AREA)
                .inline
                .is_some_and(|panel| panel.diff.is_some()),
            "the panel shows its diff"
        );
        assert_eq!(painted_close_buttons(&screen), Vec::new());
    }

    /// Every close button the painter draws is a close target on all three of
    /// its cells, on every screen that has one.
    #[test]
    fn a_painted_close_button_is_a_close_target() {
        for view_mode in [ViewMode::FileDiff, ViewMode::ConfigMenu, ViewMode::Help] {
            let app = app_on(view_mode);
            let screen = crate::view::assemble(&app);
            let buttons = painted_close_buttons(&screen);
            assert_eq!(buttons.len(), 1, "{view_mode:?}: {buttons:?}");
            for dx in 0..3 {
                let at = Position::new(buttons[0].x + dx, buttons[0].y);
                assert_eq!(
                    hit(&screen, at),
                    Some(HitTarget::ScreenClose),
                    "{view_mode:?}"
                );
            }
        }

        let mut app = app_on(ViewMode::DirectoryTree);
        app.open_palette();
        crate::view::prepare_frame(&mut app, AREA);
        let screen = crate::view::assemble(&app);
        let popup = palette_layout(palette_view(&screen).items.len(), AREA).popup;
        let buttons: Vec<_> = painted_close_buttons(&screen)
            .into_iter()
            .filter(|at| popup.contains(*at))
            .collect();
        assert_eq!(buttons.len(), 1, "{buttons:?}");
        assert_eq!(hit(&screen, buttons[0]), Some(HitTarget::PaletteClose));
    }

    /// A File Diff with nothing to show paints no panes, so no close button,
    /// and the spot where one would sit is not a target.
    #[test]
    fn an_empty_file_diff_has_no_close_target() {
        let mut app = App::new(PathBuf::from("left"), PathBuf::from("right"));
        app.set_view_mode(ViewMode::FileDiff);
        crate::view::prepare_frame(&mut app, AREA);
        let screen = crate::view::assemble(&app);
        assert!(painted_close_buttons(&screen).is_empty());
        let right = diff_layout(&crate::view::diff_layout_inputs(&app), AREA).right;
        let spot = close_button_rect(right).unwrap();
        assert_eq!(hit(&screen, spot.as_position()), None);
    }

    /// The Confirm popup sizes itself to its body, so a body taller than a
    /// one-line prompt moves the close button — and the target moves with it.
    #[test]
    fn the_confirm_close_target_follows_the_painted_close_button() {
        let app = app_on(ViewMode::DirectoryTree);
        let lines = vec![
            "From   /a/very/long/source/path/that/wraps/onto/a/second/row/of/the/popup.txt"
                .to_string(),
            String::new(),
            "To     /dst.txt".to_string(),
        ];
        let choices = vec![
            ConfirmChoiceView {
                key: 'y',
                label: "Copy",
            },
            ConfirmChoiceView {
                key: 'n',
                label: "Cancel",
            },
        ];
        let mut screen = crate::view::assemble(&app);
        screen.popup = Some(PopupView::Confirm(ConfirmView {
            title: "Confirm",
            headline: "Replace the destination?",
            lines: &lines,
            choices,
            theme: crate::theme::Theme::DARK,
        }));

        let popup = confirm_layout(confirm_view(&screen), AREA).popup;
        assert!(popup.height > 7, "the body must be taller than a prompt");
        let buttons: Vec<_> = painted_close_buttons(&screen)
            .into_iter()
            .filter(|at| popup.contains(*at))
            .collect();
        assert_eq!(buttons.len(), 1, "the popup paints its close button");
        assert_eq!(hit(&screen, buttons[0]), Some(HitTarget::ConfirmClose));

        // Every other position, the top bar included, is absorbed.
        for (x, y) in [(0, 0), (75, 0), (popup.x, popup.y), (40, 23)] {
            assert_eq!(hit(&screen, Position::new(x, y)), Some(HitTarget::Modal));
        }
    }

    /// The cells a disclosure marker is painted in are its target, in both
    /// panes and at every depth, and no other cell is.
    #[test]
    fn a_painted_disclosure_marker_is_its_target() {
        let mut app = app_on(ViewMode::DirectoryTree);
        app.set_root_node(crate::test_support::nested_tree());
        crate::view::prepare_frame(&mut app, AREA);
        let screen = crate::view::assemble(&app);
        let mut terminal = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
        terminal.draw(|f| crate::ui::draw(f, &screen)).unwrap();
        let buffer = terminal.backend().buffer();
        let is_marker = |at: Position| matches!(buffer[at].symbol(), "▸" | "▾");
        assert!(AREA.positions().filter(|at| is_marker(*at)).count() > 2);
        for at in AREA.positions() {
            let painted = is_marker(at) || (at.x > 0 && is_marker(Position::new(at.x - 1, at.y)));
            let target = matches!(hit(&screen, at), Some(HitTarget::TreeMarker(_)));
            assert_eq!(target, painted, "{at:?}");
        }
    }

    /// Every painted cell of a footer hint, and no other cell, is that hint,
    /// after wide characters and on a terminal too narrow for them all.
    #[test]
    fn a_painted_footer_hint_is_its_target() {
        let mut app = app_on(ViewMode::DirectoryTree);
        app.directory_tree_mut().open();
        app.directory_tree_mut().input_mut().set("中文");
        for (width, expected) in [
            (80, vec!["Enter:apply", "Esc:cancel", "Ctrl+f:diffs only"]),
            (45, vec!["Enter:apply", "Esc:cancel"]),
        ] {
            let area = Rect { width, ..AREA };
            crate::view::prepare_frame(&mut app, area);
            let screen = crate::view::assemble(&app);
            let mut terminal = Terminal::new(TestBackend::new(width, area.height)).unwrap();
            terminal.draw(|f| crate::ui::draw(f, &screen)).unwrap();
            let buffer = terminal.backend().buffer();
            let mut painted: Vec<(Hint, String)> = Vec::new();
            for at in area.positions() {
                let Some(HitTarget::Hint(hint @ Hint::Press(_))) =
                    hit_test(&screen, area, at.x, at.y)
                else {
                    continue;
                };
                match painted.last_mut() {
                    Some((last, text)) if *last == hint => text.push_str(buffer[at].symbol()),
                    _ => painted.push((hint, buffer[at].symbol().to_string())),
                }
            }
            let labels: Vec<_> = painted.iter().map(|(_, text)| text.as_str()).collect();
            assert_eq!(labels, expected, "at width {width}");
        }
    }

    fn confirm_view<'a>(screen: &'a ScreenView<'_>) -> &'a ConfirmView<'a> {
        match &screen.popup {
            Some(PopupView::Confirm(confirm)) => confirm,
            other => panic!("expected a confirmation, not {other:?}"),
        }
    }

    fn palette_view<'a>(screen: &'a ScreenView<'_>) -> &'a crate::view::PaletteView<'a> {
        match &screen.popup {
            Some(PopupView::Palette(palette)) => palette,
            other => panic!("expected the palette, not {other:?}"),
        }
    }

    /// Every painted cell of a choice chip, and no other cell, picks that
    /// choice, on one row or wrapped onto several.
    #[test]
    fn a_painted_choice_chip_is_its_choice_target() {
        let app = app_on(ViewMode::DirectoryTree);
        let lines = vec!["To     /dst.txt".to_string()];
        for labels in [
            vec!["Copy", "Cancel"],
            vec!["Save staged changes", "Discard staged changes", "Cancel"],
        ] {
            let mut screen = crate::view::assemble(&app);
            screen.popup = Some(PopupView::Confirm(ConfirmView {
                title: "Confirm",
                headline: "Replace the destination?",
                lines: &lines,
                choices: ('a'..)
                    .zip(&labels)
                    .map(|(key, label)| ConfirmChoiceView { key, label })
                    .collect(),
                theme: crate::theme::Theme::DARK,
            }));
            let mut terminal = Terminal::new(TestBackend::new(AREA.width, AREA.height)).unwrap();
            terminal.draw(|f| crate::ui::draw(f, &screen)).unwrap();
            let buffer = terminal.backend().buffer();

            let mut hits = vec![String::new(); labels.len()];
            for at in AREA.positions() {
                if let Some(HitTarget::ConfirmChoice(i)) = hit(&screen, at) {
                    hits[i].push_str(buffer[at].symbol());
                }
            }
            let chips: Vec<String> = confirm_view(&screen)
                .choices
                .iter()
                .map(confirm_chip_text)
                .collect();
            assert_eq!(hits, chips);
        }
    }

    #[test]
    fn the_exclusion_editor_absorbs_every_position_it_does_not_claim() {
        let mut app = app_on(ViewMode::ConfigMenu);
        app.open_exclusion_editor();
        let screen = crate::view::assemble(&app);
        let rules = app.config().exclusion_editor().unwrap().draft().len();
        let layout = exclusion_editor_layout(rules, AREA);
        for at in AREA.positions() {
            let target = hit(&screen, at);
            if layout.list.contains(at) {
                assert!(matches!(target, Some(HitTarget::ExclusionRow(_))));
            } else if !layout.hint.contains(at) {
                assert_eq!(target, Some(HitTarget::Modal), "{at:?}");
            }
        }
    }

    /// The palette covers the top bar when it runs the full height; where it
    /// does not, the top bar links stay reachable while it is open.
    #[test]
    fn the_palette_is_hit_above_the_top_bar_it_covers() {
        let tall = Rect::new(0, 0, 80, 60);
        let mut app = app_on(ViewMode::DirectoryTree);
        app.open_palette();
        crate::view::prepare_frame(&mut app, tall);
        let screen = crate::view::assemble(&app);
        let items = palette_view(&screen).items.len();
        let layout = palette_layout(items, tall);
        assert!(
            layout.popup.y > 0,
            "a tall terminal leaves the top bar clear"
        );
        let links = top_bar_links(Some("C"), Some("?"), Rect::new(0, 0, tall.width, 1));
        let hit_tall = |at: Position| hit_test(&screen, tall, at.x, at.y);

        assert_eq!(
            hit_tall(links.config.as_position()),
            Some(HitTarget::TopBarLink(Command::Config))
        );
        assert_eq!(
            hit_tall(links.help.as_position()),
            Some(HitTarget::TopBarLink(Command::Help))
        );
        assert_eq!(hit_tall(Position::new(0, 0)), None);
        assert_eq!(
            hit_tall(Position::new(0, tall.height - 1)),
            Some(HitTarget::PaletteOutside)
        );
        assert_eq!(
            hit_tall(layout.list.as_position()),
            Some(HitTarget::PaletteItem(0))
        );
        assert_eq!(
            hit_tall(layout.query.as_position()),
            Some(HitTarget::Palette)
        );

        // On a short terminal the palette's top border is the first row.
        let mut app = app_on(ViewMode::DirectoryTree);
        app.open_palette();
        crate::view::prepare_frame(&mut app, AREA);
        let screen = crate::view::assemble(&app);
        let layout = palette_layout(palette_view(&screen).items.len(), AREA);
        assert_eq!(layout.popup.y, 0, "the palette must cover the top bar");
        let close = close_button_rect(layout.popup).unwrap();
        assert_eq!(
            hit(&screen, close.as_position()),
            Some(HitTarget::PaletteClose)
        );
    }

    /// Tree rows start under the pane border and stop at the viewport, across
    /// both panes and the indicator column between them.
    #[test]
    fn tree_rows_fill_the_viewport_below_the_pane_border() {
        let app = app_on(ViewMode::DirectoryTree);
        let screen = crate::view::assemble(&app);
        let pane = tree_layout(&crate::view::tree_layout_inputs(&app), AREA).left;
        let visible = app.directory_tree().visible_height() as u16;
        assert!(visible > 0);

        assert_eq!(hit(&screen, Position::new(3, pane.y)), None);
        for x in [1, AREA.width / 2, AREA.width - 2] {
            assert_eq!(
                hit(&screen, Position::new(x, pane.y + 1)),
                Some(HitTarget::TreeRow(0))
            );
        }
        assert_eq!(
            hit(&screen, Position::new(3, pane.y + visible)),
            Some(HitTarget::TreeRow(visible as usize - 1))
        );
        assert_eq!(hit(&screen, Position::new(3, pane.y + 1 + visible)), None);
    }

    #[test]
    fn config_rows_start_under_the_body_border() {
        let app = app_on(ViewMode::ConfigMenu);
        let screen = crate::view::assemble(&app);
        let body = config_layout(1, AREA).body;

        assert_eq!(
            hit(&screen, Position::new(3, body.y + 1)),
            Some(HitTarget::ConfigRow(0))
        );
        assert_eq!(
            hit(&screen, Position::new(3, body.y + 4)),
            Some(HitTarget::ConfigRow(3))
        );
        // The bottom border and the footer below it are not rows.
        assert_eq!(hit(&screen, Position::new(3, body.bottom() - 1)), None);
        assert_eq!(
            hit(&screen, Position::new(3, AREA.height - 1)),
            Some(HitTarget::Hint(Hint::OpenPalette))
        );
        assert_eq!(
            hit(&screen, Position::new(AREA.width - 1, AREA.height - 1)),
            None
        );
    }

    /// A row that wraps onto several lines pushes every row after it down by
    /// as many lines as it paints, for clicks as for painting.
    #[test]
    fn config_rows_after_a_wrapped_row_sit_where_they_are_painted() {
        use crate::view::{ConfigControl, ConfigRow, ConfigRowView};
        let view = ConfigView {
            rows: vec![
                ConfigRow {
                    view: ConfigRowView::Header("Exclusions"),
                    control: ConfigControl::None,
                },
                ConfigRow {
                    view: ConfigRowView::MutedLines(vec![
                        "Sources".into(),
                        "Left".into(),
                        "Right".into(),
                    ]),
                    control: ConfigControl::None,
                },
                ConfigRow {
                    view: ConfigRowView::Value("Diff context".into()),
                    control: ConfigControl::Adjust,
                },
            ],
            selected_idx: 2,
            scroll: 0,
            theme: crate::theme::Theme::DARK,
            back_key: None,
        };
        let layout = config_list_layout(&view, Rect::new(0, 1, 40, 10));
        let rows: Vec<usize> = layout.lines.iter().map(|line| line.row).collect();
        assert_eq!(rows, vec![0, 1, 1, 1, 2]);

        let top = layout.list.y;
        assert_eq!(layout.row_at(top), Some(0));
        assert_eq!(layout.row_at(top + 3), Some(1));
        assert_eq!(layout.row_at(top + 4), Some(2));
        assert_eq!(layout.row_at(top + 5), None);
        let painted: Vec<u16> = layout.visible().map(|(area, _)| area.y).collect();
        assert_eq!(painted, (top..top + 5).collect::<Vec<_>>());
    }

    #[test]
    fn help_hits_a_topic_in_the_index_and_the_repository_link_in_about() {
        let mut app = app_on(ViewMode::Help);
        app.help_mut().set_index_open(true);
        let screen = crate::view::assemble(&app);
        let text = inner(help_layout(1, AREA).body);
        assert_eq!(
            hit(&screen, Position::new(5, text.y + 2)),
            Some(HitTarget::HelpTopic(2))
        );

        let mut app = app_on(ViewMode::Help);
        app.help_mut().set_index_open(false);
        app.help_mut().select_topic(crate::app::HelpTopic::About);
        let screen = crate::view::assemble(&app);
        let link = crate::help::link_row(&crate::view::help_lines(&app)).unwrap();
        let link_row = text.y + u16::try_from(link).unwrap();
        assert_eq!(
            hit(&screen, Position::new(text.x + 2, link_row)),
            Some(HitTarget::RepositoryLink)
        );
        assert_eq!(hit(&screen, Position::new(text.x + 1, link_row)), None);
        assert_eq!(hit(&screen, Position::new(text.x + 2, link_row + 1)), None);
    }

    /// An unbound Config still renders — and stays clickable — as the bare
    /// label, with no key to highlight (Issue #339).
    #[test]
    fn top_bar_link_with_no_key_renders_the_bare_label() {
        let link = TopBarLink::new(None, "C", "onfig", "Config");
        assert_eq!(link.parts, vec![("Config".to_string(), false)]);
        assert_eq!(link.width(), 6);
    }

    #[test]
    fn screen_layout_gives_the_body_everything_between_top_bar_and_footer() {
        for layout in [
            help_layout(1, Rect::new(0, 0, 80, 24)),
            config_layout(1, Rect::new(0, 0, 80, 24)),
        ] {
            assert_eq!(layout.top_bar, Rect::new(0, 0, 80, 1));
            assert_eq!(layout.body, Rect::new(0, 1, 80, 22));
            assert_eq!(layout.footer, Rect::new(0, 23, 80, 1));
        }
    }

    #[test]
    fn help_layout_keeps_its_footer_on_a_short_terminal() {
        let layout = help_layout(1, Rect::new(0, 0, 80, 3));
        assert_eq!(layout.top_bar.height, 1);
        assert_eq!(layout.body.height, 1);
        assert_eq!(layout.footer, Rect::new(0, 2, 80, 1));
    }

    #[test]
    fn config_layout_reserves_room_for_its_settings_list() {
        // Config asks for five body rows; Help asks for none, so on a terminal
        // that cannot satisfy both the two screens differ on purpose.
        let short = Rect::new(0, 0, 80, 6);
        assert!(config_layout(1, short).body.height >= help_layout(1, short).body.height);
        assert_eq!(config_layout(1, Rect::new(0, 0, 80, 20)).body.height, 18);
    }

    #[test]
    fn close_button_sits_inside_the_top_right_of_its_area() {
        let button = close_button_rect(Rect::new(0, 1, 80, 22)).expect("wide enough");
        assert_eq!(button, Rect::new(75, 1, 3, 1));
    }

    #[test]
    fn close_button_is_dropped_when_the_area_is_too_narrow() {
        assert_eq!(close_button_rect(Rect::new(0, 1, 5, 22)), None);
    }

    #[test]
    fn tree_layout_splits_off_the_inline_panel_when_requested_and_it_fits() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: true,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 80, 24));
        let inline = layout.inline.expect("tall enough for both").area;
        assert!(layout.left.height >= MIN_PANEL_ROWS);
        assert!(inline.height >= MIN_PANEL_ROWS);
        // The tree body and the panel share the body height exactly, below
        // the panel.
        assert_eq!(inline.y, layout.left.y + layout.left.height);
        assert_eq!(
            layout.left.height + inline.height,
            24 - 1 - inputs.footer_rows
        );
    }

    #[test]
    fn tree_layout_hides_the_inline_panel_when_the_terminal_is_too_short() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: true,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        // A body of 8 rows splits into 4/4, under MIN_PANEL_ROWS either side.
        let layout = tree_layout(&inputs, Rect::new(0, 0, 80, 10));
        assert!(layout.inline.is_none());
        assert_eq!(layout.left.height, 8);
    }

    #[test]
    fn tree_layout_gives_the_tree_the_whole_body_when_the_panel_is_not_requested() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 80, 24));
        assert!(layout.inline.is_none());
        assert_eq!(layout.left.height, 24 - 1 - inputs.footer_rows);
    }

    #[test]
    fn tree_layout_places_the_inline_diff_inside_the_panel_border() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: true,
            inline_panel_percent: 50,
            inline_diff: Some(DiffLayoutInputs {
                has_changes: true,
                has_pair: true,
                footer_rows: 0,
            }),
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 80, 30));
        let panel = layout.inline.expect("tall enough for both");
        let diff = panel.diff.expect("the panel's diff is ready");
        let border = inner(panel.area);
        for rect in [diff.notice, diff.info_left, diff.left, diff.right] {
            assert!(
                border.contains(rect.as_position()),
                "{rect:?} in {border:?}"
            );
            assert!(rect.bottom() <= border.bottom() && rect.right() <= border.right());
        }
        assert_eq!(diff.footer.height, 0, "the panel has no footer of its own");
    }

    /// The panel has no top bar of its own: its diff starts on the first
    /// row inside the border instead of leaving it blank (#466).
    #[test]
    fn the_inline_diff_starts_on_the_panels_first_inner_row() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: true,
            inline_panel_percent: 50,
            inline_diff: Some(DiffLayoutInputs {
                has_changes: true,
                has_pair: true,
                footer_rows: 0,
            }),
        };
        let panel = tree_layout(&inputs, Rect::new(0, 0, 80, 30))
            .inline
            .expect("tall enough for both");
        let diff = panel.diff.expect("the panel's diff is ready");
        assert_eq!(diff.info_left.y, inner(panel.area).y);
        assert_eq!(diff.top_bar.height, 0);
    }

    #[test]
    fn tree_layout_has_no_inline_diff_until_it_is_ready() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: true,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 80, 24));
        assert!(layout
            .inline
            .expect("a loading panel still has its place")
            .diff
            .is_none());
    }

    #[test]
    fn tree_layout_says_whether_the_panel_fits_even_when_it_is_not_requested() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: false,
            inline_panel_percent: 50,
            inline_diff: None,
        };
        assert!(tree_layout(&inputs, Rect::new(0, 0, 80, 24)).inline_fits);
        assert!(!tree_layout(&inputs, Rect::new(0, 0, 80, 10)).inline_fits);
    }

    #[test]
    fn tree_layout_clamps_an_out_of_range_percent() {
        let inputs = TreeLayoutInputs {
            footer_rows: 1,
            inline_panel_requested: true,
            inline_panel_percent: 255,
            inline_diff: None,
        };
        let layout = tree_layout(&inputs, Rect::new(0, 0, 80, 24));
        let inline = layout
            .inline
            .expect("clamped to the maximum, not refused")
            .area;
        let body = 24 - 1 - inputs.footer_rows;
        assert_eq!(inline.height, body * 80 / 100);
    }

    #[test]
    fn diff_layout_reserves_identical_notice_and_footer_rows() {
        let layout = diff_layout(
            &DiffLayoutInputs {
                has_changes: false,
                has_pair: true,
                footer_rows: 3,
            },
            Rect::new(0, 0, 100, 20),
        );

        assert!(layout.show_identical);
        assert_eq!(layout.notice.height, 1);
        assert_eq!(layout.footer.height, 3);
        // The text each pane scrolls and wraps is the pane less its border.
        assert_eq!(
            layout.pane_text_size(),
            (
                usize::from(layout.left.height - 2),
                usize::from(layout.left.width - 2)
            )
        );
    }
}
