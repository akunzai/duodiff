//! The gutter beside each File Diff pane's text: how wide it is decides the
//! text width File Diff wraps and scrolls by (`diff_text_width`), so it lives
//! with the rows; `ui` paints what goes in it.

/// Text columns that must remain after the full gutter; otherwise hide the
/// line number and separator but keep the `+` / `-` / `…` marker.
const MIN_DIFF_TEXT_COLUMNS: usize = 8;

/// Fixed per-pane gutter: right-aligned source line number, marker, separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DiffGutter {
    pub(crate) show_numbers: bool,
    pub(crate) number_width: usize,
    /// Columns occupied by the gutter, including trailing space before text.
    pub(crate) width: usize,
}

/// Gutter for a pane whose file has `line_count` lines and `pane_inner_width`
/// columns inside the border.
pub(crate) fn diff_gutter(line_count: usize, pane_inner_width: usize) -> DiffGutter {
    let number_width = line_count.max(1).to_string().len();
    let full_width = number_width + 5;
    if pane_inner_width.saturating_sub(full_width) < MIN_DIFF_TEXT_COLUMNS {
        DiffGutter {
            show_numbers: false,
            number_width: 0,
            width: 2,
        }
    } else {
        DiffGutter {
            show_numbers: true,
            number_width,
            width: full_width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diff_gutter_width_follows_line_count() {
        let g = diff_gutter(9, 40);
        assert!(g.show_numbers);
        assert_eq!(g.number_width, 1);
        assert_eq!(g.width, 6);
        let g = diff_gutter(100, 40);
        assert_eq!(g.number_width, 3);
        assert_eq!(g.width, 8);
    }

    #[test]
    fn test_diff_gutter_hides_numbers_when_fewer_than_eight_text_columns() {
        let g = diff_gutter(1000, 16);
        assert!(!g.show_numbers);
        assert_eq!(g.width, 2);
        let g = diff_gutter(1000, 17);
        assert!(g.show_numbers);
        assert_eq!(g.width, 9);
    }
}
