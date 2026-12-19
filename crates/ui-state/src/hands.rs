/// How far a mouse has to move before it counts as used, so a knocked table does not.
const NUDGE: f32 = 24.0;

/// What was used last, which decides whether a text field brings up the on-screen keyboard.
/// Touch and a gamepad need it. A mouse or a keyboard means there are real keys.
#[derive(Default)]
pub struct Hands {
    desk: bool,
    asked: bool,
    from: Option<(f32, f32)>,
}

impl Hands {
    pub fn away(&mut self) {
        *self = Self::default();
    }

    pub fn typed(&mut self) {
        self.desk = true;
        self.asked = false;
    }

    pub fn clicked(&mut self) {
        self.desk = true;
    }

    /// Returns whether the mouse has just taken over from touch or a gamepad.
    pub fn moved(&mut self, x: f32, y: f32) -> bool {
        if self.desk {
            return false;
        }
        let from = *self.from.get_or_insert((x, y));
        if (x - from.0).hypot(y - from.1) < NUDGE {
            return false;
        }
        self.clicked();
        true
    }

    /// For a field that opens by itself.
    pub fn need_keys(&self) -> bool {
        !self.desk
    }

    /// For a field that was picked. Picking it again with the mouse, with nothing typed in between,
    /// brings the keyboard up: there may be no real one.
    pub fn pick_field(&mut self) -> bool {
        !self.desk || std::mem::replace(&mut self.asked, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_and_a_gamepad_get_the_keyboard() {
        let mut hands = Hands::default();
        assert!(hands.need_keys() && hands.pick_field());
        hands.typed();
        hands.away();
        assert!(hands.need_keys() && hands.pick_field());
    }

    #[test]
    fn real_keys_never_bring_it_up() {
        let mut hands = Hands::default();
        for _ in 0..3 {
            hands.typed();
            assert!(!hands.need_keys() && !hands.pick_field());
        }
    }

    #[test]
    fn a_mouse_brings_it_up_only_when_the_field_is_picked_again() {
        let mut hands = Hands::default();
        hands.clicked();
        assert!(!hands.need_keys());
        assert!(!hands.pick_field());
        hands.clicked();
        assert!(hands.pick_field());
        hands.typed();
        hands.clicked();
        assert!(!hands.pick_field());
    }

    #[test]
    fn a_nudged_mouse_does_not_take_over() {
        let mut hands = Hands::default();
        assert!(!hands.moved(100.0, 100.0));
        assert!(!hands.moved(110.0, 100.0));
        assert!(hands.need_keys());
        assert!(hands.moved(100.0, 130.0));
        assert!(!hands.need_keys());
        assert!(!hands.moved(400.0, 400.0));
        hands.away();
        assert!(!hands.moved(400.0, 400.0));
        assert!(hands.need_keys());
    }
}
