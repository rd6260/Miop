use std::time::Duration;

use miop_system::pad::{Family, PadButton};

use crate::pad::{Shape, glyph};
use crate::padmap::PadMap;

/// The test page answers with this text, so anything else came from the network in between.
const EXPECTED: &str = "success";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    Offline,
    Silent,
    Online,
    Portal,
}

pub fn judge(status: u16, body: &str) -> Reading {
    match status {
        200 if body.trim() == EXPECTED => Reading::Online,
        200 if body.trim().is_empty() => Reading::Silent,
        200..=399 | 511 => Reading::Portal,
        _ => Reading::Silent,
    }
}

pub fn next_check(last: Reading, window: bool) -> Duration {
    Duration::from_secs(match last {
        _ if window => 3,
        Reading::Portal | Reading::Silent => 10,
        Reading::Online | Reading::Offline => 60,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Found,
    Passed,
    Gone,
}

#[derive(Debug, Default)]
pub struct Portal {
    found: bool,
}

impl Portal {
    pub fn found(&self) -> bool {
        self.found
    }

    pub fn heard(&mut self, reading: Reading) -> Option<Change> {
        let (found, change) = match reading {
            Reading::Portal => (true, Change::Found),
            Reading::Online => (false, Change::Passed),
            Reading::Offline => (false, Change::Gone),
            Reading::Silent => return None,
        };
        let changed = self.found != found;
        self.found = found;
        changed.then_some(change)
    }
}

pub fn command(button: PadButton) -> Option<&'static str> {
    Some(match button {
        PadButton::South => "a",
        PadButton::East => "b",
        PadButton::West => "x",
        PadButton::North => "y",
        PadButton::Start => "start",
        PadButton::Up => "up",
        PadButton::Down => "down",
        PadButton::Left => "left",
        PadButton::Right => "right",
        _ => return None,
    })
}

pub fn names(family: Family, map: PadMap) -> String {
    let name = |button| {
        let glyph = glyph(family, map.physical(button));
        match glyph.shape {
            Shape::Text => glyph.text,
            Shape::Cross => "\u{2715}",
            Shape::Circle => "\u{25cb}",
            Shape::Square => "\u{25a1}",
            Shape::Triangle => "\u{25b3}",
        }
    };
    let order = [
        PadButton::South,
        PadButton::East,
        PadButton::West,
        PadButton::North,
    ];
    format!("names {}", order.map(name).join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_expected_text_means_online() {
        assert_eq!(judge(200, "success\n"), Reading::Online);
        assert_eq!(judge(200, "<html>Welcome</html>"), Reading::Portal);
        assert_eq!(judge(302, ""), Reading::Portal);
        assert_eq!(judge(511, "log in"), Reading::Portal);
        assert_eq!(judge(200, ""), Reading::Silent);
        assert_eq!(judge(404, "gone"), Reading::Silent);
        assert_eq!(judge(503, "busy"), Reading::Silent);
    }

    #[test]
    fn a_portal_is_announced_once_until_it_is_passed() {
        let mut portal = Portal::default();
        assert_eq!(portal.heard(Reading::Online), None);
        assert_eq!(portal.heard(Reading::Portal), Some(Change::Found));
        assert_eq!(portal.heard(Reading::Portal), None);
        assert_eq!(portal.heard(Reading::Silent), None);
        assert!(portal.found());
        assert_eq!(portal.heard(Reading::Online), Some(Change::Passed));
        assert!(!portal.found());
        assert_eq!(portal.heard(Reading::Portal), Some(Change::Found));
    }

    #[test]
    fn leaving_the_network_forgets_its_portal() {
        let mut portal = Portal::default();
        assert_eq!(portal.heard(Reading::Offline), None);
        portal.heard(Reading::Portal);
        assert_eq!(portal.heard(Reading::Offline), Some(Change::Gone));
        assert!(!portal.found());
    }

    #[test]
    fn checks_are_quick_only_while_someone_waits() {
        assert!(next_check(Reading::Portal, true) < next_check(Reading::Portal, false));
        assert!(next_check(Reading::Portal, false) < next_check(Reading::Online, false));
    }

    #[test]
    fn buttons_are_named_as_on_the_gamepad() {
        let map = PadMap::default();
        assert_eq!(names(Family::Xbox, map), "names A B X Y");
        assert_eq!(names(Family::Nintendo, map), "names B A Y X");
        assert_eq!(
            names(Family::PlayStation, map),
            "names \u{2715} \u{25cb} \u{25a1} \u{25b3}"
        );
        assert_eq!(command(PadButton::South), Some("a"));
        assert_eq!(command(PadButton::Lb), None);
    }
}
