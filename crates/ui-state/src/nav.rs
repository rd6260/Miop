use crate::input::{Input, Key};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListNav {
    len: usize,
    index: usize,
}

impl ListNav {
    pub fn new(len: usize) -> Self {
        Self { len, index: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn index(&self) -> usize {
        self.index
    }

    pub fn select(&mut self, index: usize) {
        self.index = index.min(self.len.saturating_sub(1));
    }

    pub fn resize(&mut self, len: usize) {
        self.len = len;
        self.select(self.index);
    }

    pub fn up(&mut self) -> bool {
        self.step(-1)
    }

    pub fn down(&mut self) -> bool {
        self.step(1)
    }

    pub fn page(&mut self, rows: isize) -> bool {
        self.step(rows)
    }

    pub fn home(&mut self) -> bool {
        self.jump(0)
    }

    pub fn end(&mut self) -> bool {
        self.jump(self.len.saturating_sub(1))
    }

    fn step(&mut self, delta: isize) -> bool {
        let target =
            (self.index as isize + delta).clamp(0, self.len.saturating_sub(1) as isize) as usize;
        self.jump(target)
    }

    fn jump(&mut self, target: usize) -> bool {
        let changed = target != self.index && !self.is_empty();
        if changed {
            self.index = target;
        }
        changed
    }
}

/// Where an arrow key goes in a grid, or `None` at its edge.
pub fn grid_step(index: usize, len: usize, cols: usize, key: Key) -> Option<usize> {
    match key {
        Key::Left if !index.is_multiple_of(cols) => Some(index - 1),
        Key::Right if !(index + 1).is_multiple_of(cols) && index + 1 < len => Some(index + 1),
        Key::Up => index.checked_sub(cols),
        Key::Down if index + cols < len => Some(index + cols),
        _ => None,
    }
}

const PAGE_ROWS: isize = 8;

pub fn toolbar_step(
    at: Option<usize>,
    len: usize,
    list_top: bool,
    key: Key,
) -> Option<Option<usize>> {
    match (at, key) {
        (None, Key::Up) if list_top && len > 0 => Some(Some(0)),
        (None, _) => None,
        (Some(i), Key::Left) => Some(Some(i.saturating_sub(1))),
        (Some(i), Key::Right) => Some(Some((i + 1).min(len.saturating_sub(1)))),
        (Some(_), Key::Down) => Some(None),
        (Some(i), Key::Up) => Some(Some(i)),
        (Some(_), _) => None,
    }
}

impl ListNav {
    pub fn apply(&mut self, input: Input) -> bool {
        match input.key {
            Key::Up => self.up(),
            Key::Down => self.down(),
            Key::PageUp => self.page(-PAGE_ROWS),
            Key::PageDown => self.page(PAGE_ROWS),
            Key::Home => self.home(),
            Key::End => self.end(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_moves_in_all_four_directions_and_stops_at_its_edges() {
        let go = |at, key| grid_step(at, 6, 3, key);
        assert_eq!(go(0, Key::Right), Some(1));
        assert_eq!(go(0, Key::Down), Some(3));
        assert_eq!(go(4, Key::Up), Some(1));
        assert_eq!(go(4, Key::Left), Some(3));
        assert_eq!(go(2, Key::Right), None);
        assert_eq!(go(3, Key::Left), None);
        assert_eq!(go(1, Key::Up), None);
        assert_eq!(go(5, Key::Down), None);
    }

    #[test]
    fn clamps_at_both_ends() {
        let mut nav = ListNav::new(3);
        assert!(!nav.up());
        assert!(nav.down());
        assert!(nav.down());
        assert!(!nav.down());
        assert_eq!(nav.index(), 2);
    }

    #[test]
    fn empty_list_never_moves() {
        let mut nav = ListNav::new(0);
        assert!(!nav.down());
        assert!(!nav.end());
        assert_eq!(nav.index(), 0);
    }

    #[test]
    fn paging_and_jumps() {
        let mut nav = ListNav::new(20);
        assert!(nav.page(8));
        assert_eq!(nav.index(), 8);
        assert!(nav.end());
        assert_eq!(nav.index(), 19);
        assert!(!nav.page(8));
        assert!(nav.home());
        assert_eq!(nav.index(), 0);
    }

    #[test]
    fn up_from_the_top_row_reaches_the_toolbar_and_down_leaves_it() {
        assert_eq!(toolbar_step(None, 2, true, Key::Up), Some(Some(0)));
        assert_eq!(toolbar_step(None, 2, false, Key::Up), None);
        assert_eq!(toolbar_step(None, 0, true, Key::Up), None);
        assert_eq!(toolbar_step(Some(0), 2, true, Key::Right), Some(Some(1)));
        assert_eq!(toolbar_step(Some(1), 2, true, Key::Right), Some(Some(1)));
        assert_eq!(toolbar_step(Some(1), 2, true, Key::Left), Some(Some(0)));
        assert_eq!(toolbar_step(Some(1), 2, true, Key::Up), Some(Some(1)));
        assert_eq!(toolbar_step(Some(1), 2, true, Key::Down), Some(None));
        assert_eq!(toolbar_step(Some(1), 2, true, Key::Enter), None);
    }

    #[test]
    fn keys_drive_the_nav() {
        let mut nav = ListNav::new(5);
        assert!(nav.apply(Input::plain(Key::Down)));
        assert_eq!(nav.index(), 1);
        assert!(nav.apply(Input::plain(Key::End)));
        assert_eq!(nav.index(), 4);
        assert!(!nav.apply(Input::plain(Key::Left)));
    }
}
