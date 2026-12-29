//! Selection jumps for scrollable lists: Page Up, Page Down, Home, End.

use ratatui::layout::Rect;

/// Where a jump moves the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Jump {
    /// One visible height up.
    PageUp,
    /// One visible height down.
    PageDown,
    /// First row.
    Home,
    /// Last row.
    End,
}

impl Jump {
    /// True when the jump moves toward the end of the list.
    #[must_use]
    pub const fn forward(self) -> bool {
        matches!(self, Self::PageDown | Self::End)
    }
}

/// Rows a bordered pane shows: its height minus the two border rows, at least one.
///
/// ```
/// use ferrosonic::app::paging::pane_rows;
/// use ratatui::layout::Rect;
/// assert_eq!(pane_rows(Rect::new(0, 0, 40, 12)), 10);
/// assert_eq!(pane_rows(Rect::default()), 1);
/// ```
#[must_use]
pub fn pane_rows(area: Rect) -> usize {
    usize::from(area.height.saturating_sub(2)).max(1)
}

/// Row selected after `jump` in a list of `len` rows showing `height` rows; stays inside `0..len`. None for an empty list.
///
/// ```
/// use ferrosonic::app::paging::{jump_index, Jump};
/// assert_eq!(jump_index(Some(3), 100, 10, Jump::PageDown), Some(13));
/// assert_eq!(jump_index(Some(95), 100, 10, Jump::PageDown), Some(99));
/// assert_eq!(jump_index(Some(3), 100, 10, Jump::PageUp), Some(0));
/// assert_eq!(jump_index(None, 0, 10, Jump::End), None);
/// ```
#[must_use]
pub fn jump_index(sel: Option<usize>, len: usize, height: usize, jump: Jump) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let cur = sel.unwrap_or(0).min(last);
    let step = height.max(1);
    Some(match jump {
        Jump::PageUp => cur.saturating_sub(step),
        Jump::PageDown => cur.saturating_add(step).min(last),
        Jump::Home => 0,
        Jump::End => last,
    })
}

/// The row above or below `sel` in a list of `len` rows, clamped at both ends.
/// Without a selection it is the first row.
///
/// ```
/// use ferrosonic::app::paging::step_index;
/// assert_eq!(step_index(Some(1), 3, true), Some(2));
/// assert_eq!(step_index(Some(2), 3, true), Some(2));
/// assert_eq!(step_index(Some(0), 3, false), Some(0));
/// assert_eq!(step_index(None, 3, false), Some(0));
/// assert_eq!(step_index(None, 0, true), None);
/// ```
#[must_use]
pub const fn step_index(sel: Option<usize>, len: usize, down: bool) -> Option<usize> {
    match sel {
        None if len > 0 => Some(0),
        Some(i) if down && i + 1 < len => Some(i + 1),
        Some(i) if !down && i > 0 => Some(i - 1),
        _ => sel,
    }
}

/// Nearest row to `target` that passes `selectable`, looking in the jump direction first, then back.
///
/// ```
/// use ferrosonic::app::paging::settle;
/// assert_eq!(settle(2, 5, true, |i| i != 2 && i != 3), Some(4));
/// assert_eq!(settle(4, 5, true, |i| i < 2), Some(1));
/// assert_eq!(settle(0, 3, false, |_| false), None);
/// ```
pub fn settle(
    target: usize,
    len: usize,
    forward: bool,
    selectable: impl Fn(usize) -> bool,
) -> Option<usize> {
    let ahead = || (target..len).find(|&i| selectable(i));
    let behind = || {
        (0..=target.min(len.saturating_sub(1)))
            .rev()
            .find(|&i| selectable(i))
    };
    if forward {
        ahead().or_else(behind)
    } else {
        behind().or_else(ahead)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_moves_clamp_at_both_ends() {
        let len = 25;
        assert_eq!(jump_index(Some(0), len, 10, Jump::PageUp), Some(0));
        assert_eq!(jump_index(Some(24), len, 10, Jump::PageDown), Some(24));
        assert_eq!(jump_index(Some(20), len, 10, Jump::PageDown), Some(24));
        assert_eq!(jump_index(Some(24), len, 10, Jump::PageUp), Some(14));
    }

    #[test]
    fn no_selection_starts_from_the_top() {
        assert_eq!(jump_index(None, 30, 10, Jump::PageDown), Some(10));
        assert_eq!(jump_index(None, 30, 10, Jump::PageUp), Some(0));
        assert_eq!(jump_index(None, 30, 10, Jump::End), Some(29));
    }

    #[test]
    fn stale_selection_past_the_end_is_clamped() {
        assert_eq!(jump_index(Some(90), 5, 10, Jump::PageUp), Some(0));
        assert_eq!(jump_index(Some(90), 5, 10, Jump::PageDown), Some(4));
    }

    #[test]
    fn zero_height_still_moves_one_row() {
        assert_eq!(jump_index(Some(2), 9, 0, Jump::PageDown), Some(3));
    }

    #[test]
    fn empty_list_selects_nothing() {
        for j in [Jump::PageUp, Jump::PageDown, Jump::Home, Jump::End] {
            assert_eq!(jump_index(Some(0), 0, 10, j), None);
        }
    }

    #[test]
    fn settle_skips_headers_in_both_directions() {
        let header = |i: usize| !i.is_multiple_of(4);
        assert_eq!(settle(8, 12, true, header), Some(9));
        assert_eq!(settle(8, 12, false, header), Some(7));
        assert_eq!(settle(0, 12, false, header), Some(1));
        assert_eq!(settle(11, 12, true, |i| i == 4), Some(4));
    }
}
