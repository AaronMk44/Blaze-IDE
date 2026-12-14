//! Lines picked in the code viewer by clicking line numbers (Shift+click for a range), for
//! "Add lines to Claude" and "Open in editor at line". Lines count from 1.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinePick {
    /// The line clicked without Shift; None when nothing is picked.
    anchor: Option<u32>,
    /// The other end (the anchor itself for one line).
    end: u32,
}

impl LinePick {
    /// A click on line number `line`. With Shift and a pick, the pick runs from the line
    /// first clicked to this one; otherwise just this line is picked.
    pub fn click(&mut self, line: u32, shift: bool) {
        if !(shift && self.anchor.is_some()) {
            self.anchor = Some(line);
        }
        self.end = line;
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The picked lines, lowest first.
    pub fn range(&self) -> Option<(u32, u32)> {
        let anchor = self.anchor?;
        Some((anchor.min(self.end), anchor.max(self.end)))
    }

    pub fn contains(&self, line: u32) -> bool {
        self.range()
            .is_some_and(|(first, last)| (first..=last).contains(&line))
    }

    /// The lines a right-click on `clicked` is about: the pick, else that line.
    pub fn lines_for(&self, clicked: u32) -> (u32, u32) {
        self.range().unwrap_or((clicked, clicked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicking_a_line_number_picks_it() {
        let mut p = LinePick::default();
        assert_eq!(p.range(), None);
        p.click(12, false);
        assert_eq!(p.range(), Some((12, 12)));
        assert!(p.contains(12) && !p.contains(11) && !p.contains(13));
        p.click(30, false);
        assert_eq!(p.range(), Some((30, 30)), "a plain click starts again");
    }

    #[test]
    fn shift_click_picks_the_range_either_way() {
        let mut p = LinePick::default();
        p.click(20, false);
        p.click(10, true);
        assert_eq!(p.range(), Some((10, 20)));
        p.click(25, true);
        assert_eq!(
            p.range(),
            Some((20, 25)),
            "extends from the first clicked line"
        );
        assert!(p.contains(20) && p.contains(25) && !p.contains(19));
    }

    #[test]
    fn shift_click_with_nothing_picked_picks_one_line() {
        let mut p = LinePick::default();
        p.click(7, true);
        assert_eq!(p.range(), Some((7, 7)));
    }

    #[test]
    fn clear_drops_the_pick() {
        let mut p = LinePick::default();
        p.click(3, false);
        p.clear();
        assert_eq!(p.range(), None);
        assert!(!p.contains(3));
    }

    #[test]
    fn menu_lines_use_the_pick_or_the_clicked_line() {
        let mut p = LinePick::default();
        assert_eq!(p.lines_for(7), (7, 7));
        p.click(10, false);
        p.click(20, true);
        assert_eq!(p.lines_for(7), (10, 20));
    }
}
