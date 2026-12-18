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

/// Wi-Fi comes before the profile: making one ends with signing in to its accounts, which needs
/// the internet.
const ORDER: [Step; 10] = [
    Step::Welcome,
    Step::Layout,
    Step::Wifi,
    Step::Profile,
    Step::Accounts,
    Step::Time,
    Step::Library,
    Step::Theme,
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
    let saved = parse(saved).filter(|_| plan.machine);
    if plan.shows(Step::Profile) && saved.is_some_and(|s| at(s) > at(Step::Profile)) {
        return Some(Step::Profile);
    }
    saved
        .filter(|s| plan.shows(*s))
        .or_else(|| ORDER.into_iter().find(|s| plan.shows(*s)))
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

/// The buttons at the bottom of a step.
pub fn nav_row(back: bool, skip: bool, next: bool) -> Vec<Stop> {
    [(Stop::Back, back), (Stop::Skip, skip), (Stop::Next, next)]
        .into_iter()
        .filter_map(|(stop, shown)| shown.then_some(stop))
        .collect()
}

/// What can be focused on a step, in rows: up and down go from row to row, left and right move
/// inside one. The steps in [`has_own_list`] move through their list themselves and only have the
/// buttons here.
pub fn rows(step: Step, items: usize, back: bool, skip: bool) -> Vec<Vec<Stop>> {
    let single = |stop: Stop| vec![stop];
    let mut rows: Vec<Vec<Stop>> = match step {
        Step::Welcome => return vec![single(Stop::Start), single(Stop::Layout)],
        Step::Layout | Step::Wifi | Step::Theme | Step::Accounts | Step::Profile => Vec::new(),
        Step::Time => vec![
            single(Stop::Zone),
            single(Stop::Clock),
            (0..3).map(Stop::Titles).collect(),
        ],
        Step::Sources => [vec![Stop::Field, Stop::Add]]
            .into_iter()
            .chain((0..items).map(|i| single(Stop::Repo(i))))
            .collect(),
        Step::Library => [vec![Stop::Chosen, Stop::Everything]]
            .into_iter()
            .chain((0..items).map(|i| single(Stop::Row(i))))
            .chain([single(Stop::Add)])
            .collect(),
        Step::Player => (0..PLAYER_OPTIONS)
            .map(|i| single(Stop::Option(i)))
            .collect(),
    };
    rows.push(nav_row(back, skip, true));
    rows
}

pub fn has_own_list(step: Step) -> bool {
    matches!(
        step,
        Step::Layout | Step::Wifi | Step::Theme | Step::Accounts
    )
}

pub fn first_stop(step: Step) -> Option<Stop> {
    match step {
        Step::Welcome => Some(Stop::Start),
        Step::Profile => None,
        _ if has_own_list(step) => None,
        _ => Some(Stop::Next),
    }
}

/// Moves the focus with an arrow key. Entering the buttons lands on the last one, which is Next;
/// entering another row lands on what is chosen in it, if anything.
pub fn move_focus(rows: &[Vec<Stop>], at: Option<Stop>, key: Key, chosen: &[Stop]) -> Option<Stop> {
    let enter = |row: &Vec<Stop>| {
        if row.first().is_some_and(|s| s.is_nav()) {
            return row.last().copied();
        }
        row.iter()
            .find(|s| chosen.contains(s))
            .or(row.first())
            .copied()
    };
    let found = at.and_then(|stop| {
        rows.iter()
            .enumerate()
            .find_map(|(r, row)| Some((r, row.iter().position(|s| *s == stop)?)))
    });
    let Some((r, c)) = found else {
        return rows.last().and_then(enter);
    };
    match key {
        Key::Left => rows[r].get(c.saturating_sub(1)).copied(),
        Key::Right => rows[r].get(c + 1).copied().or(at),
        Key::Up if r > 0 => enter(&rows[r - 1]),
        Key::Down if r + 1 < rows.len() => enter(&rows[r + 1]),
        _ => at,
    }
}

pub fn label(step: Step) -> &'static str {
    match step {
        Step::Welcome => "Welcome",
        Step::Layout => "Keyboard",
        Step::Profile => "Profile",
        Step::Wifi => "Wi-Fi",
        Step::Time => "Time and titles",
        Step::Theme => "Theme",
        // Connecting accounts is the end of making a profile.
        Step::Accounts => "Profile",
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
        assert_eq!(start_step(NEW, Some("wifi")), Some(Step::Wifi));
        assert_eq!(start_step(NEW, Some("accounts")), Some(Step::Profile));
        assert_eq!(start_step(NEW, Some("time")), Some(Step::Profile));
        assert_eq!(
            after_profile(signed_in(NEW, false), Some("library")),
            Some(Step::Library)
        );
        assert_eq!(after_profile(signed_in(NEW, false), None), Some(Step::Time));
        assert_eq!(
            after_profile(signed_in(NEW, true), None),
            Some(Step::Accounts),
            "a new profile goes straight on to its accounts"
        );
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
        assert_eq!(after_profile(made, None), Some(Step::Accounts));
        assert_eq!(
            steps(made),
            [Step::Accounts, Step::Time, Step::Theme, Step::Player]
        );
        assert_eq!(label(Step::Accounts), label(Step::Profile));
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
                Step::Wifi,
                Step::Profile,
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
                Step::Accounts,
                Step::Time,
                Step::Library,
                Step::Theme,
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
            previous(Step::Accounts, signed_in(NEW, true)),
            Some(Step::Wifi)
        );
        assert_eq!(previous(Step::Welcome, NEW), None);
    }

    #[test]
    fn the_last_step_is_known() {
        assert!(is_last(Step::Sources, NEW));
        assert!(is_last(
            Step::Player,
            Plan {
                stick: false,
                ..signed_in(NEW, true)
            }
        ));
    }

    const ARROWS: [Key; 4] = [Key::Up, Key::Down, Key::Left, Key::Right];

    fn walk(rows: &[Vec<Stop>], at: Stop, keys: &[Key], chosen: &[Stop]) -> Stop {
        keys.iter().fold(at, |at, key| {
            move_focus(rows, Some(at), *key, chosen).unwrap()
        })
    }

    #[test]
    fn going_down_lands_on_next_and_the_buttons_are_one_row() {
        for step in [Step::Time, Step::Library, Step::Player, Step::Sources] {
            let rows = rows(step, 0, true, true);
            assert_eq!(walk(&rows, rows[0][0], &[Key::Down; 9], &[]), Stop::Next);
            assert_eq!(walk(&rows, Stop::Next, &[Key::Left], &[]), Stop::Skip);
            assert_eq!(walk(&rows, Stop::Next, &[Key::Left; 4], &[]), Stop::Back);
            assert_eq!(walk(&rows, Stop::Back, &[Key::Right; 4], &[]), Stop::Next);
            assert!(!walk(&rows, Stop::Back, &[Key::Up], &[]).is_nav());
        }
    }

    #[test]
    fn title_languages_are_one_row_entered_at_the_chosen_one() {
        let rows = rows(Step::Time, 0, true, false);
        let chosen = [Stop::Titles(1)];
        assert_eq!(
            walk(&rows, Stop::Clock, &[Key::Down], &chosen),
            Stop::Titles(1)
        );
        assert_eq!(
            walk(&rows, Stop::Titles(1), &[Key::Right], &chosen),
            Stop::Titles(2)
        );
        assert_eq!(
            walk(&rows, Stop::Titles(2), &[Key::Down], &chosen),
            Stop::Next
        );
        assert_eq!(
            walk(&rows, Stop::Next, &[Key::Up], &chosen),
            Stop::Titles(1)
        );
        assert_eq!(
            walk(&rows, Stop::Titles(0), &[Key::Up], &chosen),
            Stop::Clock
        );
    }

    #[test]
    fn library_choices_are_one_row() {
        let rows = rows(Step::Library, 2, true, false);
        let go = |at, key| walk(&rows, at, &[key], &[Stop::Everything]);
        assert_eq!(go(Stop::Chosen, Key::Right), Stop::Everything);
        assert_eq!(go(Stop::Everything, Key::Left), Stop::Chosen);
        assert_eq!(go(Stop::Chosen, Key::Down), Stop::Row(0));
        assert_eq!(go(Stop::Row(0), Key::Up), Stop::Everything);
        assert_eq!(go(Stop::Row(1), Key::Down), Stop::Add);
        assert_eq!(go(Stop::Add, Key::Down), Stop::Next);
    }

    #[test]
    fn sources_arrows_follow_the_layout() {
        let two = rows(Step::Sources, 2, true, false);
        let go = |at, key| walk(&two, at, &[key], &[]);
        assert_eq!(go(Stop::Field, Key::Right), Stop::Add);
        assert_eq!(go(Stop::Add, Key::Left), Stop::Field);
        assert_eq!(go(Stop::Field, Key::Down), Stop::Repo(0));
        assert_eq!(go(Stop::Add, Key::Down), Stop::Repo(0));
        assert_eq!(go(Stop::Repo(0), Key::Up), Stop::Field);
        assert_eq!(go(Stop::Repo(1), Key::Down), Stop::Next);
        assert_eq!(go(Stop::Next, Key::Up), Stop::Repo(1));
        assert_eq!(go(Stop::Next, Key::Left), Stop::Back);
    }

    #[test]
    fn focus_stays_on_the_step_and_comes_back_when_its_stop_is_gone() {
        for step in ORDER {
            let rows = rows(step, 1, true, false);
            for stop in rows.iter().flatten() {
                for key in ARROWS {
                    let to = move_focus(&rows, Some(*stop), key, &[]).unwrap();
                    assert!(rows.iter().flatten().any(|s| *s == to));
                }
            }
        }
        let rows = rows(Step::Library, 0, false, false);
        assert_eq!(
            move_focus(&rows, Some(Stop::Row(4)), Key::Up, &[]),
            Some(Stop::Next)
        );
        assert_eq!(move_focus(&[], Some(Stop::Start), Key::Down, &[]), None);
    }
}
