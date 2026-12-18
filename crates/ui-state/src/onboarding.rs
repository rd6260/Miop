use crate::input::Key;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Welcome,
    Layout,
    Profile,
    Wifi,
    Time,
    Library,
    Theme,
    Accounts,
    Player,
    Sources,
}

/// This PC's steps come first, then the profile's, then the stick's.
const ORDER: [Step; 10] = [
    Step::Welcome,
    Step::Layout,
    Step::Profile,
    Step::Wifi,
    Step::Time,
    Step::Library,
    Step::Theme,
    Step::Accounts,
    Step::Player,
    Step::Sources,
];

/// What still needs setting up, which decides the steps shown.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plan {
    /// This PC was never set up.
    pub machine: bool,
    /// The signed-in profile was just made.
    pub profile: bool,
    /// The stick was never set up.
    pub stick: bool,
    pub wifi: bool,
    /// Profiles can be kept, so one has to be picked.
    pub profiles: bool,
    pub signed_in: bool,
}

impl Plan {
    pub fn shows(self, step: Step) -> bool {
        match step {
            Step::Welcome | Step::Layout | Step::Library => self.machine,
            Step::Wifi => self.machine && self.wifi,
            Step::Profile => self.profiles && !self.signed_in,
            Step::Time => self.machine || self.profile,
            Step::Theme | Step::Accounts | Step::Player => self.profile,
            Step::Sources => self.stick,
        }
    }
}

fn at(step: Step) -> usize {
    ORDER.iter().position(|s| *s == step).unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    Start,
    Layout,
    Zone,
    Clock,
    Titles(usize),
    Field,
    Add,
    Repo(usize),
    Everything,
    Chosen,
    Row(usize),
    Option(usize),
    Back,
    Skip,
    Next,
}

impl Stop {
    pub fn is_nav(self) -> bool {
        matches!(self, Stop::Back | Stop::Skip | Stop::Next)
    }
}

pub const PLAYER_OPTIONS: usize = 4;

/// Kept by this PC: it was set up, and the step setting up stopped at.
pub const ONBOARDED: &str = "onboarded";
pub const STEP: &str = "onboarding_step";
/// Kept by the profile: its own steps were done.
pub const PROFILE_ONBOARDED: &str = "profile_onboarded";
/// Kept by the stick: its own steps were done.
pub const STICK_ONBOARDED: &str = "stick_onboarded";

fn parse(saved: Option<&str>) -> Option<Step> {
    ORDER.into_iter().find(|s| Some(saved_name(*s)) == saved)
}

/// Where setting up starts at boot, if anything is left. A step saved past the profile waits for
/// the sign-in; [`after_profile`] picks it up again.
pub fn start_step(plan: Plan, saved: Option<&str>) -> Option<Step> {
    match parse(saved).filter(|s| plan.machine && plan.shows(*s)) {
        Some(step) if plan.shows(Step::Profile) && at(step) > at(Step::Profile) => {
            Some(Step::Profile)
        }
        Some(step) => Some(step),
        None => ORDER.into_iter().find(|s| plan.shows(*s)),
    }
}

/// The step after signing in: the one setting up stopped at, or the next one shown.
pub fn after_profile(plan: Plan, saved: Option<&str>) -> Option<Step> {
    parse(saved)
        .filter(|s| plan.machine && plan.shows(*s) && at(*s) > at(Step::Profile))
        .or_else(|| next(Step::Profile, plan))
}

pub fn steps(plan: Plan) -> Vec<Step> {
    ORDER
        .into_iter()
        .filter(|s| *s != Step::Welcome && plan.shows(*s))
        .collect()
}

pub fn next(step: Step, plan: Plan) -> Option<Step> {
    ORDER
        .into_iter()
        .skip_while(|s| *s != step)
        .skip(1)
        .find(|s| plan.shows(*s))
}

pub fn previous(step: Step, plan: Plan) -> Option<Step> {
    ORDER
        .into_iter()
        .rev()
        .skip_while(|s| *s != step)
        .skip(1)
        .find(|s| plan.shows(*s))
}

pub fn is_last(step: Step, plan: Plan) -> bool {
    next(step, plan).is_none()
}

pub fn stops(step: Step, items: usize, last: bool) -> Vec<Stop> {
    let mut stops = match step {
        Step::Welcome => return vec![Stop::Start, Stop::Layout],
        Step::Layout | Step::Wifi | Step::Theme | Step::Accounts | Step::Profile => {
            return Vec::new();
        }
        Step::Time => vec![
            Stop::Zone,
            Stop::Clock,
            Stop::Titles(0),
            Stop::Titles(1),
            Stop::Titles(2),
        ],
        Step::Sources => [Stop::Field, Stop::Add]
            .into_iter()
            .chain((0..items).map(Stop::Repo))
            .collect(),
        Step::Library => [Stop::Chosen, Stop::Everything]
            .into_iter()
            .chain((0..items).map(Stop::Row))
            .chain([Stop::Add])
            .collect(),
        Step::Player => (0..PLAYER_OPTIONS).map(Stop::Option).collect(),
    };
    stops.push(Stop::Back);
    if !last {
        stops.push(Stop::Skip);
    }
    stops.push(Stop::Next);
    stops
}

pub fn first_stop(step: Step) -> Option<Stop> {
    match step {
        Step::Welcome => Some(Stop::Start),
        Step::Layout | Step::Wifi | Step::Theme | Step::Accounts | Step::Profile => None,
        _ => Some(Stop::Next),
    }
}

pub fn move_focus(stops: &[Stop], at: Option<Stop>, delta: isize) -> Option<Stop> {
    let from = at.and_then(|s| stops.iter().position(|x| *x == s))?;
    let to = (from as isize + delta).clamp(0, stops.len() as isize - 1) as usize;
    stops.get(to).copied()
}

pub fn move_sources(stops: &[Stop], at: Option<Stop>, key: Key) -> Option<Stop> {
    let repos = stops.iter().filter(|s| matches!(s, Stop::Repo(_))).count();
    let below_field = if repos > 0 { Stop::Repo(0) } else { Stop::Next };
    let above_nav = repos.checked_sub(1).map_or(Stop::Field, Stop::Repo);
    let to = match (at?, key) {
        (Stop::Field, Key::Right) => Stop::Add,
        (Stop::Add, Key::Left) => Stop::Field,
        (Stop::Field | Stop::Add, Key::Down) => below_field,
        (Stop::Repo(0), Key::Up) => Stop::Field,
        (Stop::Repo(i), Key::Up) => Stop::Repo(i - 1),
        (Stop::Repo(i), Key::Down) if i + 1 < repos => Stop::Repo(i + 1),
        (Stop::Repo(_), Key::Down) => Stop::Next,
        (nav, Key::Up) if nav.is_nav() => above_nav,
        (nav, Key::Left | Key::Right) if nav.is_nav() => {
            let row: Vec<Stop> = stops.iter().copied().filter(|s| s.is_nav()).collect();
            let delta = if key == Key::Left { -1 } else { 1 };
            return move_focus(&row, Some(nav), delta);
        }
        (stay, _) => stay,
    };
    Some(to)
}

pub fn label(step: Step) -> &'static str {
    match step {
        Step::Welcome => "Welcome",
        Step::Layout => "Keyboard",
        Step::Profile => "Profile",
        Step::Wifi => "Wi-Fi",
        Step::Time => "Time and titles",
        Step::Theme => "Theme",
        Step::Accounts => "Accounts",
        Step::Sources => "Sources",
        Step::Library => "Library",
        Step::Player => "Player",
    }
}

pub fn saved_name(step: Step) -> &'static str {
    match step {
        Step::Welcome => "welcome",
        Step::Layout => "layout",
        Step::Profile => "profile",
        Step::Wifi => "wifi",
        Step::Time => "time",
        Step::Theme => "theme",
        Step::Accounts => "accounts",
        Step::Sources => "sources",
        Step::Library => "library",
        Step::Player => "player",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NEW: Plan = Plan {
        machine: true,
        profile: false,
        stick: true,
        wifi: true,
        profiles: true,
        signed_in: false,
    };

    fn signed_in(plan: Plan, made: bool) -> Plan {
        Plan {
            signed_in: true,
            profile: made,
            ..plan
        }
    }

    #[test]
    fn a_new_machine_starts_with_the_welcome() {
        assert_eq!(start_step(NEW, None), Some(Step::Welcome));
        assert_eq!(start_step(NEW, Some("garbage")), Some(Step::Welcome));
    }

    #[test]
    fn a_restart_before_the_profile_resumes_and_after_it_signs_in_first() {
        assert_eq!(start_step(NEW, Some("layout")), Some(Step::Layout));
        assert_eq!(start_step(NEW, Some("wifi")), Some(Step::Profile));
        assert_eq!(
            after_profile(signed_in(NEW, false), Some("library")),
            Some(Step::Library)
        );
        assert_eq!(after_profile(signed_in(NEW, false), None), Some(Step::Wifi));
    }

    #[test]
    fn a_set_up_pc_asks_only_for_the_profile() {
        let known = Plan {
            machine: false,
            stick: false,
            ..NEW
        };
        assert_eq!(start_step(known, Some("wifi")), Some(Step::Profile));
        assert_eq!(after_profile(signed_in(known, false), None), None);
        assert_eq!(start_step(signed_in(known, false), None), None);
        let made = signed_in(known, true);
        assert_eq!(after_profile(made, None), Some(Step::Time));
        assert_eq!(
            steps(made),
            [Step::Time, Step::Theme, Step::Accounts, Step::Player]
        );
    }

    #[test]
    fn without_profiles_the_profile_step_is_left_out() {
        let ram = Plan {
            profiles: false,
            profile: true,
            ..NEW
        };
        assert!(!steps(ram).contains(&Step::Profile));
        assert_eq!(next(Step::Layout, ram), Some(Step::Wifi));
    }

    #[test]
    fn the_steps_come_in_the_agreed_order() {
        assert_eq!(
            steps(NEW),
            [
                Step::Layout,
                Step::Profile,
                Step::Wifi,
                Step::Time,
                Step::Library,
                Step::Sources
            ]
        );
        assert_eq!(
            steps(signed_in(NEW, true)),
            [
                Step::Layout,
                Step::Wifi,
                Step::Time,
                Step::Library,
                Step::Theme,
                Step::Accounts,
                Step::Player,
                Step::Sources
            ]
        );
        let wired = Plan { wifi: false, ..NEW };
        assert!(!steps(wired).contains(&Step::Wifi));
    }

    #[test]
    fn back_undoes_next_and_never_returns_to_the_profile_once_signed_in() {
        for plan in [
            NEW,
            signed_in(NEW, true),
            signed_in(NEW, false),
            Plan { wifi: false, ..NEW },
        ] {
            for step in ORDER.into_iter().filter(|s| plan.shows(*s)) {
                if let Some(after) = next(step, plan) {
                    assert_eq!(previous(after, plan), Some(step));
                }
            }
        }
        assert_eq!(
            previous(Step::Wifi, signed_in(NEW, true)),
            Some(Step::Layout)
        );
        assert_eq!(previous(Step::Welcome, NEW), None);
    }

    #[test]
    fn every_step_but_the_last_can_be_skipped() {
        for step in [Step::Time, Step::Sources, Step::Library] {
            assert!(stops(step, 0, false).contains(&Stop::Skip));
        }
        let last = stops(Step::Sources, 0, true);
        assert!(!last.contains(&Stop::Skip));
        assert_eq!(last[last.len() - 2..], [Stop::Back, Stop::Next]);
        assert!(is_last(Step::Sources, NEW));
        assert!(is_last(
            Step::Player,
            Plan {
                stick: false,
                ..signed_in(NEW, true)
            }
        ));
    }

    #[test]
    fn a_new_step_starts_on_next_and_focus_moves_through_its_stops() {
        let stops = stops(Step::Library, 2, false);
        assert_eq!(first_stop(Step::Library), Some(Stop::Next));
        assert_eq!(move_focus(&stops, Some(Stop::Next), -1), Some(Stop::Skip));
        assert_eq!(move_focus(&stops, Some(Stop::Next), 1), Some(Stop::Next));
        assert_eq!(
            move_focus(&stops, Some(Stop::Everything), 1),
            Some(Stop::Row(0))
        );
        assert_eq!(move_focus(&stops, Some(Stop::Row(1)), 1), Some(Stop::Add));
        assert_eq!(
            move_focus(&stops, Some(Stop::Chosen), -1),
            Some(Stop::Chosen)
        );
        assert_eq!(first_stop(Step::Welcome), Some(Stop::Start));
        assert_eq!(move_focus(&[], Some(Stop::Start), 1), None);
    }

    #[test]
    fn sources_arrows_follow_the_layout() {
        let two = stops(Step::Sources, 2, false);
        let go = |at, key| move_sources(&two, Some(at), key);
        assert_eq!(go(Stop::Field, Key::Left), Some(Stop::Field));
        assert_eq!(go(Stop::Field, Key::Right), Some(Stop::Add));
        assert_eq!(go(Stop::Field, Key::Down), Some(Stop::Repo(0)));
        assert_eq!(go(Stop::Add, Key::Left), Some(Stop::Field));
        assert_eq!(go(Stop::Add, Key::Down), Some(Stop::Repo(0)));
        assert_eq!(go(Stop::Repo(0), Key::Up), Some(Stop::Field));
        assert_eq!(go(Stop::Repo(0), Key::Down), Some(Stop::Repo(1)));
        assert_eq!(go(Stop::Repo(1), Key::Down), Some(Stop::Next));
        assert_eq!(go(Stop::Next, Key::Up), Some(Stop::Repo(1)));
        assert_eq!(go(Stop::Next, Key::Left), Some(Stop::Skip));
        assert_eq!(go(Stop::Back, Key::Left), Some(Stop::Back));
        assert_eq!(go(Stop::Back, Key::Down), Some(Stop::Back));
        let empty = stops(Step::Sources, 0, false);
        assert_eq!(
            move_sources(&empty, Some(Stop::Field), Key::Down),
            Some(Stop::Next)
        );
        assert_eq!(
            move_sources(&empty, Some(Stop::Skip), Key::Up),
            Some(Stop::Field)
        );
    }
}
