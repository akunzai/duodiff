//! What each left click means, given the ones just before it: on its own, the
//! second half of a double-click, or not meant for what is now under the
//! pointer. The only place that times clicks; what a double-click does is up
//! to `input`.

use crate::layout::HitTarget;
use crate::side::Side;
use std::time::{Duration, Instant};

/// Two clicks on one [`Place`] closer together than this are a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// What two clicks must share to be a double-click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Target(HitTarget),
    /// One side of the change block starting at this row, whichever of its
    /// lines is clicked.
    ChangeBlock(Side, usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Single,
    Double,
    /// Too soon after the screen changed to have been aimed at what it shows.
    Ignored,
}

/// The clicks so far, as far as the next one depends on them.
#[derive(Debug, Default)]
pub struct Clicks {
    /// The last click, until a second one makes it a double-click.
    last: Option<(Place, Instant)>,
    screen_changed_at: Option<Instant>,
}

impl Clicks {
    /// Read a click on `place` at `now`; `None` is a click on nothing.
    pub fn read(&mut self, place: Option<Place>, now: Instant) -> Click {
        let recent = |at: Instant| now.duration_since(at) < DOUBLE_CLICK;
        if self.screen_changed_at.is_some_and(recent) {
            return Click::Ignored;
        }
        let last = self.last.take();
        if last.is_some_and(|(last, at)| Some(last) == place && recent(at)) {
            return Click::Double;
        }
        self.last = place.map(|place| (place, now));
        Click::Single
    }

    /// Something else came under the pointer at `now`: ignore clicks for a
    /// moment, so the second half of a double-click cannot press what the
    /// first half, or a new dialog, put there.
    pub fn screen_changed(&mut self, now: Instant) {
        self.last = None;
        self.screen_changed_at = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW: Option<Place> = Some(Place::Target(HitTarget::TreeRow(1)));

    fn read_all(clicks: &[(Option<Place>, u64)]) -> Vec<Click> {
        let start = Instant::now();
        let mut reader = Clicks::default();
        clicks
            .iter()
            .map(|(place, ms)| reader.read(*place, start + Duration::from_millis(*ms)))
            .collect()
    }

    #[test]
    fn a_double_click_is_two_quick_clicks_on_one_place() {
        use Click::{Double, Single};
        let marker = Some(Place::Target(HitTarget::TreeMarker(1)));
        let left = Some(Place::ChangeBlock(Side::Left, 0));
        let right = Some(Place::ChangeBlock(Side::Right, 0));
        let below = Some(Place::ChangeBlock(Side::Right, 2));
        for (clicks, expected) in [
            (vec![(ROW, 0), (ROW, 399)], vec![Single, Double]),
            (vec![(ROW, 0), (ROW, 400)], vec![Single, Single]),
            (vec![(ROW, 0), (marker, 100)], vec![Single, Single]),
            (vec![(left, 0), (right, 100)], vec![Single, Single]),
            (vec![(right, 0), (below, 100)], vec![Single, Single]),
            (vec![(None, 0), (None, 100)], vec![Single, Single]),
            // A third click starts over, and one elsewhere breaks the pair.
            (
                vec![(ROW, 0), (ROW, 100), (ROW, 200), (ROW, 300)],
                vec![Single, Double, Single, Double],
            ),
            (
                vec![(ROW, 0), (None, 100), (ROW, 200)],
                vec![Single, Single, Single],
            ),
        ] {
            assert_eq!(read_all(&clicks), expected, "{clicks:?}");
        }
    }

    #[test]
    fn a_click_right_after_the_screen_changes_is_ignored() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut clicks = Clicks::default();
        assert_eq!(clicks.read(ROW, at(0)), Click::Single);
        clicks.screen_changed(at(10));
        assert_eq!(clicks.read(ROW, at(100)), Click::Ignored);
        assert_eq!(clicks.read(ROW, at(409)), Click::Ignored);
        assert_eq!(clicks.read(ROW, at(410)), Click::Single);
    }
}
