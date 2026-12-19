use miop_anilist::TitleLanguage;
use miop_sources::drives;
use miop_system::{local_hm, timezone};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::settingsui::{choice, close, to_row};
use super::{App, post, with_app};
use crate::input::{Input, Key};
use crate::library_pick::{self, Drive, Pick};
use crate::nav::grid_step;
use crate::onboarding::{self, Step, Stop};
use crate::screen::{Action, Screen};
use crate::settings::{FoldersState, Item, PageRow};
use crate::{LibraryRowData, Onboarding, ext_page, fmt};

/// How many themes the theme step shows side by side.
const THEME_COLS: usize = 3;

#[derive(Default)]
pub(super) struct Setup {
    pub(super) focus: Option<Stop>,
    pub(super) osk: bool,
    drives: Option<Vec<Drive>>,
    scanning: bool,
    pick: Pick,
    picked: bool,
    offered: Vec<std::path::PathBuf>,
}
use crate::wifi_screen::HiddenStep;

impl App {
    pub(super) fn first_run_view(&self) -> bool {
        match self.screen {
            Screen::Wifi if self.net.password_for.is_some() => true,
            Screen::Keyboard
            | Screen::Theme
            | Screen::Wifi
            | Screen::SignInStep
            | Screen::Onboarding => self.onboarding.is_some(),
            _ => false,
        }
    }

    pub(super) fn password_card(&self) -> bool {
        self.screen == Screen::Wifi && self.net.password_for.is_some()
    }

    pub(super) fn sync_onboarding(&mut self) {
        let Some(ui) = self.ui() else { return };
        let plan = self.plan();
        let mut steps = onboarding::steps(plan);
        let step = self.onboarding.unwrap_or(Step::Layout);
        if step == Step::Profile && !steps.contains(&Step::Profile) {
            steps.clear();
        }
        let at = steps.iter().position(|s| *s == step).unwrap_or(0);
        let labels: Vec<SharedString> = if self.onboarding.is_some() {
            steps.iter().map(|s| onboarding::label(*s).into()).collect()
        } else {
            Vec::new()
        };
        if let Some(network) = self
            .net
            .password_for
            .clone()
            .filter(|_| self.screen == Screen::Wifi)
        {
            let signal = match network.bars {
                0..=1 => "weak signal",
                2 => "fair signal",
                _ => "strong signal",
            };
            let shown = |part: &str| {
                if self.net.show_password {
                    part.to_string()
                } else {
                    "\u{2022}".repeat(part.chars().count())
                }
            };
            let (before, after) =
                super::field::split_at_caret(&self.net.password, self.net.pw_caret);
            let (value, after) = (shown(before), shown(after));
            let error = self.net.list.error.as_deref().map_or(String::new(), |e| {
                e.strip_prefix(&format!("{}: ", network.ssid))
                    .unwrap_or(e)
                    .to_string()
            });
            let g = ui.global::<Onboarding>();
            g.set_kind(3);
            let (stop, nav) = match self.net.pw_focus {
                None => (0, -1),
                Some(Stop::Back) => (-1, 0),
                Some(Stop::Next) => (-1, 2),
                Some(_) => (1, -1),
            };
            g.set_stop(stop);
            g.set_nav_stop(nav);
            g.set_step_index(at as i32);
            g.set_labels(ModelRc::new(VecModel::from(labels)));
            let hidden = self.net.hidden.as_ref();
            let security = hidden.is_some_and(|h| h.step == HiddenStep::Security);
            let secured = hidden.is_none_or(|h| h.secured);
            g.set_plain(hidden.is_some_and(|h| h.step == HiddenStep::Name));
            g.set_options(ModelRc::new(VecModel::from(if security {
                close(vec![
                    choice(0, "wifi", "Open", "", !secured, false),
                    choice(1, "lock", "Password", "", secured, false),
                ])
            } else {
                Vec::new()
            })));
            g.set_option(i32::from(secured));
            match hidden {
                Some(h) => {
                    g.set_network(h.title().into());
                    g.set_detail(h.detail().into());
                }
                None => {
                    g.set_network(network.ssid.as_str().into());
                    g.set_detail(format!("Secured, {signal}").into());
                }
            }
            g.set_value(value.into());
            g.set_after(after.into());
            g.set_revealed(self.net.show_password);
            g.set_error(error.into());
            g.set_join(
                if self.net.list.busy.is_some() {
                    "Joining..."
                } else if hidden.is_some_and(|h| {
                    h.step == HiddenStep::Name || h.step == HiddenStep::Security && h.secured
                }) {
                    "Next"
                } else {
                    "Join"
                }
                .into(),
            );
            return;
        }
        let mut rows = Vec::new();
        let mut selected: i32 = 0;
        let mut note = String::new();
        let kind = match step {
            Step::Welcome => 5,
            Step::Profile => 10,
            Step::Layout => {
                let current = self
                    .store
                    .setting("kb_layout")
                    .ok()
                    .flatten()
                    .unwrap_or_else(|| self.current_layout_code());
                rows = close(
                    self.choices
                        .kb_search
                        .hits
                        .iter()
                        .enumerate()
                        .map(|(row, &i)| {
                            let l = &miop_system::LAYOUTS[i];
                            choice(row, "keyboard", l.name, l.code, l.code == current, false)
                        })
                        .collect(),
                );
                selected = self.choices.kb_search.nav.index() as i32;
                0
            }
            Step::Wifi => {
                if self.net.list.networks.is_empty() {
                    rows = close(vec![choice(
                        0,
                        "wifi-low",
                        &self.net.list.note(),
                        "",
                        false,
                        false,
                    )]);
                } else {
                    rows = close(
                        self.net
                            .list
                            .networks
                            .iter()
                            .enumerate()
                            .map(|(i, n)| {
                                let sub = if n.connected {
                                    "Connected"
                                } else if n.known {
                                    "Saved"
                                } else if n.secured {
                                    "Secured"
                                } else {
                                    "Open"
                                };
                                let icon = if n.bars >= 3 { "wifi" } else { "wifi-low" };
                                choice(i, icon, &n.ssid, sub, n.connected, n.secured)
                            })
                            .collect(),
                    );
                    selected = if self.net.picked {
                        self.net.list.nav.index() as i32
                    } else {
                        -1
                    };
                    note = self
                        .net
                        .list
                        .busy
                        .clone()
                        .or_else(|| self.net.list.error.clone())
                        .unwrap_or_default();
                }
                1
            }
            Step::Theme => 2,
            Step::Accounts => {
                selected = self.focused_account().map_or(-1, |i| i as i32);
                4
            }
            Step::Time => 6,
            Step::Sources => 7,
            Step::Library => 8,
            Step::Player => 9,
        };
        let g = ui.global::<Onboarding>();
        g.set_kind(kind);
        g.set_step_index(at as i32);
        g.set_labels(ModelRc::new(VecModel::from(labels)));
        g.set_rows(ModelRc::new(VecModel::from(rows)));
        g.set_selected(selected);
        g.set_typed(self.choices.kb_test.as_str().into());
        g.set_kb_query(self.choices.kb_search.query.as_str().into());
        g.set_kb_searching(self.choices.kb_searching);
        g.set_osk(self.layout_osk());
        g.set_note(note.into());
        g.set_can_back(onboarding::previous(step, plan).is_some());
        g.set_layout(self.layout_name().into());
        let (stop, nav) = self.setup_focus(step);
        g.set_stop(stop);
        g.set_nav_stop(nav);
        g.set_last(onboarding::is_last(step, plan));
        g.set_can_skip(self.step_skips(step));
        g.set_account_note(
            match self.profile_name() {
                Some((name, _)) => {
                    format!("Optional. Only for {name}: every profile has its own.")
                }
                None => "Optional. You can do this later in Settings.".to_owned(),
            }
            .into(),
        );
        self.sync_setup(&g, step);
        let (lines, done) = self.sign_in_lines();
        g.set_account_lines(ModelRc::new(VecModel::from(lines)));
        g.set_account_done(ModelRc::new(VecModel::from(done)));
    }

    pub(super) fn onboarding_goto(&mut self, index: usize) {
        if self.password_card() || self.onboarding.is_none() {
            return;
        }
        let steps = onboarding::steps(self.plan());
        let Some(step) = steps.get(index).copied() else {
            return;
        };
        if self.onboarding == Some(Step::Profile) {
            return;
        }
        if self.onboarding == Some(Step::Wifi) {
            self.leave_wifi();
        }
        self.remember_step(Some(step));
        self.begin_onboarding(step);
    }

    fn onboarding_row(&mut self, index: usize) {
        if self.ignore_input {
            return;
        }
        if self.screen == Screen::Wifi && !(self.net.picked && self.net.list.nav.index() == index) {
            if index < self.net.list.networks.len() {
                self.setup.focus = None;
                self.net.list.nav.select(index);
                self.net.picked = true;
                self.show_screen();
            }
            return;
        }
        self.select(index);
        let action = self.activate(index);
        self.after_action(action);
    }

    pub(super) fn layout_osk(&self) -> bool {
        self.choices.kb_osk && self.screen == Screen::Keyboard
    }

    fn picked_network(&self) -> Option<usize> {
        if self.onboarding != Some(Step::Wifi) || self.screen != Screen::Wifi || !self.net.picked {
            return None;
        }
        let i = self.net.list.nav.index();
        self.net
            .list
            .networks
            .get(i)
            .filter(|n| !n.connected)
            .map(|_| i)
    }

    pub(super) fn onboarding_back(&mut self) {
        if self.password_card() {
            self.cancel_password();
            return;
        }
        let Some(step) = self.onboarding else { return };
        if step == Step::Wifi {
            self.leave_wifi();
        }
        if step == Step::Profile {
            self.profile_activate(Stop::Back);
            return;
        }
        if let Some(previous) = onboarding::previous(step, self.plan()) {
            self.begin_onboarding(previous);
        }
    }

    /// Skip only stays where it does something Next does not: on Wi-Fi, Next joins the picked
    /// network.
    fn step_skips(&self, step: Step) -> bool {
        step == Step::Wifi && !self.net.list.networks.iter().any(|n| n.connected)
    }

    fn step_rows(&self, step: Step) -> Vec<Vec<Stop>> {
        if step == Step::Profile {
            return self.profile_rows();
        }
        let items = match step {
            Step::Sources => self.ext.repositories.len(),
            Step::Library => self.setup.pick.chosen.len(),
            _ => 0,
        };
        let back = onboarding::previous(step, self.plan()).is_some();
        let mut rows = onboarding::rows(step, items, back, self.step_skips(step));
        if step == Step::Library && self.setup.pick.everything {
            rows.retain(|row| !matches!(row.first(), Some(Stop::Row(_) | Stop::Add)));
        }
        rows
    }

    /// What is chosen in the rows that offer a choice, where the focus lands on entering them.
    fn step_chosen(&self, step: Step) -> Vec<Stop> {
        match step {
            Step::Time => TitleLanguage::ALL
                .iter()
                .position(|t| *t == self.prefs.titles)
                .map(Stop::Titles)
                .into_iter()
                .collect(),
            Step::Library if self.setup.pick.everything => vec![Stop::Everything],
            _ => Vec::new(),
        }
    }

    fn setup_focus(&self, step: Step) -> (i32, i32) {
        let focus = if step == Step::Profile {
            self.profile.focus
        } else {
            self.setup.focus
        };
        let stops = self.step_rows(step).concat();
        let Some(at) = stops.iter().position(|s| Some(*s) == focus) else {
            return (-1, -1);
        };
        match stops[at] {
            Stop::Back => (-1, 0),
            Stop::Skip => (-1, 1),
            Stop::Next => (-1, 2),
            _ => (at as i32, -1),
        }
    }

    fn on_own_list(&self) -> Option<Step> {
        let step = self.onboarding.filter(|s| onboarding::has_own_list(*s))?;
        let shown = match step {
            Step::Layout => Screen::Keyboard,
            Step::Wifi => Screen::Wifi,
            Step::Theme => Screen::Theme,
            _ => Screen::SignInStep,
        };
        (self.screen == shown).then_some(step)
    }

    fn own_list_at_end(&self, step: Step) -> bool {
        let nav = match step {
            Step::Layout => &self.choices.kb_search.nav,
            Step::Wifi => &self.net.list.nav,
            Step::Theme => {
                let nav = &self.choices.theme_nav;
                return grid_step(nav.index(), nav.len(), THEME_COLS, Key::Down).is_none();
            }
            _ => &self.accounts.nav,
        };
        nav.index() + 1 >= nav.len()
    }

    /// The bottom buttons of the steps that are one list. Up and down stay with the list, and
    /// reach the buttons past its end; left and right go straight to them, so a long list does not
    /// have to be scrolled through. Returns whether the key was used up here.
    pub(super) fn input_step_buttons(&mut self, input: Input) -> bool {
        let Some(step) = self.on_own_list() else {
            return false;
        };
        let row = self.step_rows(step);
        let at = self
            .setup
            .focus
            .filter(|s| s.is_nav() && row.concat().contains(s));
        let end = self.own_list_at_end(step);
        let to = match (at, input.key) {
            (Some(stop), Key::Enter | Key::Space) => {
                self.setup_activate(stop);
                return true;
            }
            (Some(_), Key::Left | Key::Right) => onboarding::move_focus(&row, at, input.key, &[]),
            (Some(_), Key::Up) if step == Step::Accounts && self.accounts.nav.is_empty() => at,
            (Some(_), Key::Up) if end => None,
            (Some(_), Key::Down) if end => at,
            (Some(_), Key::Escape) => return false,
            (Some(_), _) => {
                self.setup.focus = None;
                return false;
            }
            (None, Key::Down) if end && self.list_lit(step) => Some(Stop::Next),
            (None, Key::Left) if step != Step::Theme => row.concat().first().copied(),
            (None, Key::Right) if step != Step::Theme => Some(Stop::Next),
            (None, Key::Up | Key::Down | Key::Enter) if !self.list_lit(step) => {
                self.net.picked = true;
                None
            }
            (None, _) => return false,
        };
        self.setup.focus = to;
        self.show_screen();
        true
    }

    /// Whether the list shows what is selected. The Wi-Fi list starts with nothing picked.
    fn list_lit(&self, step: Step) -> bool {
        step != Step::Wifi || self.net.picked || self.net.list.networks.is_empty()
    }

    /// The themes are a grid, and moving to one shows it.
    pub(super) fn input_theme_step(&mut self, input: Input) -> Option<Action> {
        let nav = &mut self.choices.theme_nav;
        if let Some(to) = grid_step(nav.index(), nav.len(), THEME_COLS, input.key) {
            nav.select(to);
            self.pick_theme(to);
            return None;
        }
        match input.key {
            Key::Enter | Key::Space => self.setup.focus = Some(Stop::Next),
            Key::Escape | Key::Backspace => self.onboarding_back(),
            _ => {}
        }
        None
    }

    /// What the gamepad's north button opens a keyboard for, if anything.
    pub(super) fn step_keyboard_label(&self) -> Option<&'static str> {
        if self.password_card() {
            return self.net.pw_typing.then_some("Keyboard");
        }
        self.onboarding?;
        match self.screen {
            Screen::Keyboard | Screen::Timezone => Some("Search"),
            Screen::Onboarding
                if self.onboarding == Some(Step::Sources) || self.profile_typing() =>
            {
                Some("Keyboard")
            }
            _ => None,
        }
    }

    pub(super) fn open_step_keyboard(&mut self) {
        if self.profile_screen() {
            self.profile_field_tapped();
        } else if self.onboarding == Some(Step::Sources) && self.screen == Screen::Onboarding {
            self.setup.focus = Some(Stop::Field);
            self.setup_activate(Stop::Field);
        }
    }

    /// The Next button: on Wi-Fi it joins the picked network.
    fn step_next(&mut self) {
        if let Some(i) = self.picked_network() {
            let action = self.activate(i);
            self.after_action(action);
        } else {
            self.setup_next();
        }
    }

    fn sync_setup(&self, g: &Onboarding<'_>, step: Step) {
        match step {
            Step::Time => {
                let (h, m) = local_hm();
                let time = miop_ui_state::fmt::clock(u32::from(h), u32::from(m));
                g.set_zone(format!("{}, {time}", timezone::current()).into());
                g.set_clock_24h(self.prefs.clock_24h);
                let titles = TitleLanguage::ALL
                    .iter()
                    .position(|t| *t == self.prefs.titles)
                    .unwrap_or(0);
                g.set_titles(titles as i32);
            }
            Step::Sources => {
                let sheet = &self.ext.sheet;
                let (before, after) = super::field::split_at_caret(&sheet.text, sheet.caret);
                g.set_value(before.into());
                g.set_after(after.into());
                g.set_field_error(sheet.error);
                g.set_field_busy(sheet.busy);
                g.set_field_ready(self.sheet_ready());
                g.set_osk(self.sources_osk());
                let rows = self
                    .ext
                    .repositories
                    .iter()
                    .enumerate()
                    .map(|(i, r)| to_row(&ext_page::repository_row(i, r)))
                    .collect();
                g.set_rows(ModelRc::new(VecModel::from(close(rows))));
            }
            Step::Library => self.sync_library_step(g),
            Step::Profile => self.sync_profile_step(g),
            Step::Player => {
                let p = &self.prefs;
                let rows = [
                    ("audio-lines", "Audio language", &p.audio_language),
                    ("captions", "Subtitle language", &p.subtitle_language),
                ]
                .into_iter()
                .enumerate()
                .map(|(id, (icon, title, code))| PageRow {
                    id,
                    icon,
                    title: title.into(),
                    value: crate::tracks::language_name(code.as_deref()).into(),
                    chevron: true,
                    divider: true,
                    ..PageRow::default()
                })
                .chain(
                    [
                        ("chevrons-right", "Skip openings and endings", p.auto_skip),
                        (
                            "skip-forward",
                            "Play next episode automatically",
                            p.autoplay_next,
                        ),
                    ]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (icon, title, on))| PageRow {
                        id: i + 2,
                        icon,
                        title: title.into(),
                        switch: Some(on),
                        divider: true,
                        ..PageRow::default()
                    }),
                )
                .map(|row| to_row(&row))
                .collect();
                g.set_rows(ModelRc::new(VecModel::from(close(rows))));
            }
            _ => {}
        }
    }

    fn sync_library_step(&self, g: &Onboarding<'_>) {
        let pick = &self.setup.pick;
        g.set_everything(pick.everything);
        let drives = self.setup.drives.as_deref();
        let (count, add_note) = match drives {
            None => ("Looking for drives...".to_owned(), "Looking for drives..."),
            Some(drives) if pick.everything => {
                let n = drives.iter().filter(|d| !d.locked).count();
                (
                    format!(
                        "{} on {}",
                        fmt::count(pick.videos(drives), "video"),
                        fmt::count(n, "drive")
                    ),
                    "",
                )
            }
            Some(drives) => {
                let count = if pick.chosen.is_empty() {
                    "Nothing from this PC yet".to_owned()
                } else {
                    format!(
                        "{} in {}",
                        fmt::count(pick.videos(drives), "video"),
                        fmt::count(pick.chosen.len(), "folder")
                    )
                };
                let note = if pick.candidates(drives).is_empty() {
                    "Nothing else to add"
                } else {
                    "A drive, or a folder on one"
                };
                (count, note)
            }
        };
        g.set_library_count(count.into());
        g.set_library_add_note(add_note.into());
        g.set_library_can_add(drives.is_some_and(|d| !pick.candidates(d).is_empty()));
        let rows: Vec<LibraryRowData> = pick
            .chosen
            .iter()
            .map(|path| {
                let found = drives.and_then(|d| Pick::describe(path, d));
                let name = || {
                    path.file_name().map_or_else(
                        || path.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                };
                let (folder, title, sub) = match found {
                    Some((drive, None)) => (
                        false,
                        drive.name.clone(),
                        fmt::dots(["Whole drive".to_owned(), fmt::count(drive.videos, "video")]),
                    ),
                    Some((drive, Some(f))) => (
                        true,
                        f.name.clone(),
                        fmt::dots([drive.name.clone(), fmt::count(f.videos, "video")]),
                    ),
                    None if drives.is_none() => (true, name(), path.display().to_string()),
                    None => (true, name(), "Not found on this PC".to_owned()),
                };
                LibraryRowData {
                    folder,
                    title: title.into(),
                    sub: sub.into(),
                    checked: true,
                    locked: false,
                }
            })
            .collect();
        g.set_library_rows(ModelRc::new(VecModel::from(rows)));
    }

    pub(super) fn sources_osk(&self) -> bool {
        self.setup.osk
            && self.onboarding == Some(Step::Sources)
            && self.screen == Screen::Onboarding
    }

    fn setup_picked(&mut self, index: usize) {
        let Some(step) = self.onboarding else { return };
        if step == Step::Profile {
            if let Some(stop) = self
                .profile_rows()
                .concat()
                .into_iter()
                .filter(|s| !s.is_nav())
                .nth(index)
            {
                self.profile.focus = Some(stop);
                self.profile_activate(stop);
            }
            return;
        }
        let Some(stop) = self
            .step_rows(step)
            .concat()
            .into_iter()
            .filter(|s| !s.is_nav())
            .nth(index)
        else {
            return;
        };
        self.setup.focus = Some(stop);
        self.setup_activate(stop);
    }

    pub(super) fn setup_next(&mut self) {
        if self.onboarding == Some(Step::Profile) {
            self.profile_activate(Stop::Next);
            return;
        }
        if self.onboarding == Some(Step::Library) {
            self.commit_library();
        }
        self.onboarding_next();
    }

    fn setup_activate(&mut self, stop: Stop) {
        match stop {
            Stop::Start => self.onboarding_next(),
            Stop::Layout => {
                self.remember_step(Some(Step::Layout));
                self.begin_onboarding(Step::Layout);
            }
            Stop::Zone => self.open_timezones(),
            Stop::Clock => {
                self.prefs.clock_24h = !self.prefs.clock_24h;
                self.apply_look();
                self.save_prefs();
                self.show_screen();
            }
            Stop::Titles(i) => {
                if let Some(titles) = TitleLanguage::ALL.get(i) {
                    self.prefs.titles = *titles;
                    self.apply_look();
                    self.save_prefs();
                    self.rebuild_library();
                    self.rebuild_home();
                }
                self.show_screen();
            }
            Stop::Field => {
                self.setup.osk = self.hands.pick_field();
                self.choices.osk_kept = true;
                self.show_screen();
            }
            Stop::Add if self.onboarding == Some(Step::Library) => self.open_setup_folders(),
            Stop::Add => self.submit_repository_field(),
            Stop::Repo(i) => self.remove_repository_at(i),
            Stop::Everything | Stop::Chosen => {
                self.setup.pick.everything = stop == Stop::Everything;
                self.setup.picked = true;
                self.show_screen();
            }
            Stop::Row(i) => {
                let Some(path) = self.setup.pick.chosen.iter().nth(i).cloned() else {
                    return;
                };
                self.setup.pick.remove(&path);
                self.setup.picked = true;
                let left = self.setup.pick.chosen.len();
                self.setup.focus = Some(if left == 0 {
                    Stop::Add
                } else {
                    Stop::Row(i.min(left - 1))
                });
                self.show_screen();
            }
            Stop::Option(0) => self.open_setting_choices(Item::AudioLanguage),
            Stop::Option(1) => self.open_setting_choices(Item::SubtitleLanguage),
            Stop::Option(i) => {
                let p = &mut self.prefs;
                if i == 2 {
                    p.auto_skip = !p.auto_skip;
                } else {
                    p.autoplay_next = !p.autoplay_next;
                }
                self.apply_prefs_to_player();
                self.save_prefs();
                self.show_screen();
            }
            Stop::Back => self.onboarding_back(),
            Stop::Skip => self.onboarding_next(),
            Stop::Next => self.step_next(),
        }
    }

    pub(super) fn begin_setup_step(&mut self, step: Step) {
        match step {
            Step::Sources => {
                self.setup.osk = false;
                self.reset_repository_field();
            }
            Step::Library => {
                if !self.setup.picked {
                    let folders = self.store.folders().unwrap_or_default();
                    let drives = self.setup.drives.as_deref().unwrap_or_default();
                    self.setup.pick = Pick::new(folders, drives);
                }
                self.scan_setup_drives();
            }
            _ => {}
        }
        self.screen = Screen::Onboarding;
        self.show_screen();
    }

    fn scan_setup_drives(&mut self) {
        if self.setup.drives.is_some() || self.setup.scanning {
            return;
        }
        self.setup.scanning = true;
        std::thread::spawn(|| {
            if let Err(e) = drives::mount_host_drives_readonly() {
                eprintln!("miop: mounting drives failed: {e:#}");
            }
            let found: Vec<Drive> = drives::places()
                .into_iter()
                .map(|place| library_pick::scan(place, super::SCAN_DEPTH))
                .collect();
            post(move |app| app.setup_drives_found(found));
        });
    }

    fn setup_drives_found(&mut self, drives: Vec<Drive>) {
        self.setup.scanning = false;
        self.apply_renamed_mounts();
        if !self.setup.picked {
            self.setup.pick = Pick::new(self.store.folders().unwrap_or_default(), &drives);
        }
        self.setup.drives = Some(drives);
        if self.onboarding == Some(Step::Library) && self.screen == Screen::Onboarding {
            self.show_screen();
        }
    }

    fn open_setup_folders(&mut self) {
        let Some(drives) = self.setup.drives.as_deref() else {
            return;
        };
        let candidates = self.setup.pick.candidates(drives);
        if candidates.is_empty() {
            return;
        }
        let labels = candidates.iter().map(|c| c.label.clone()).collect();
        self.setup.offered = candidates.into_iter().map(|c| c.path).collect();
        self.open_picker(super::picker::Pick::SetupFolder, "Add folder", labels, 0);
    }

    pub(super) fn setup_folder_picked(&mut self, index: usize) {
        let Some(path) = self.setup.offered.get(index).cloned() else {
            return;
        };
        if let Some(drives) = self.setup.drives.as_deref() {
            self.setup.pick.add(path, drives);
            self.setup.pick.everything = false;
            self.setup.picked = true;
        }
        self.show_screen();
    }

    fn commit_library(&mut self) {
        let Some(drives) = self.setup.drives.as_deref() else {
            return;
        };
        let wanted = self.setup.pick.folders(drives);
        let current = self.store.folders().unwrap_or_default();
        if wanted == current {
            return;
        }
        for old in current.iter().filter(|f| !wanted.contains(f)) {
            let result = self.store.remove_folder(old);
            self.persisted("folder", result);
        }
        for new in wanted.iter().filter(|f| !current.contains(f)) {
            let result = self.store.add_folder(new.clone());
            self.persisted("folder", result);
        }
        self.folders = FoldersState::new(self.store.folders().unwrap_or_default());
        self.start_scan();
    }

    pub(super) fn input_onboarding(&mut self, input: Input) -> Option<Action> {
        let step = self.onboarding?;
        if step == Step::Profile {
            return self.input_profile(input);
        }
        if step == Step::Sources && self.input_sources_field(input) {
            return None;
        }
        match input.key {
            Key::Up | Key::Down | Key::Left | Key::Right => {
                self.setup.focus = onboarding::move_focus(
                    &self.step_rows(step),
                    self.setup.focus,
                    input.key,
                    &self.step_chosen(step),
                );
                self.sync_onboarding();
            }
            Key::Enter | Key::Space => {
                if let Some(stop) = self.setup.focus {
                    self.setup_activate(stop);
                }
            }
            Key::Escape | Key::Backspace => self.onboarding_back(),
            _ => {}
        }
        None
    }

    fn input_sources_field(&mut self, input: Input) -> bool {
        let typing = self.setup.focus == Some(Stop::Field);
        match input.key {
            Key::Escape if self.setup.osk => {
                self.setup.osk = false;
                self.show_screen();
            }
            Key::Enter if typing && self.pad_active() && !self.setup.osk => {
                self.setup_activate(Stop::Field)
            }
            Key::Enter if typing => self.submit_repository_field(),
            Key::Backspace if typing => self.type_repository_field(input.key),
            Key::Space if typing => self.type_repository_field(input.key),
            Key::Home | Key::End if typing => self.type_repository_field(input.key),
            Key::Left if typing && self.ext.sheet.caret > 0 => {
                self.type_repository_field(input.key)
            }
            Key::Right if typing && self.ext.sheet.caret < self.ext.sheet.text.chars().count() => {
                self.type_repository_field(input.key)
            }
            Key::Char(_) => {
                self.setup.focus = Some(Stop::Field);
                self.type_repository_field(input.key);
            }
            _ => return false,
        }
        true
    }

    pub(super) fn sources_osk_typed(&mut self, input: Input) {
        match input.key {
            Key::Enter => self.submit_repository_field(),
            Key::Escape => {}
            key => {
                self.setup.focus = Some(Stop::Field);
                self.type_repository_field(key);
            }
        }
    }

    pub(super) fn close_sources_osk(&mut self) {
        self.setup.osk = false;
        self.show_screen();
    }

    pub(super) fn input_layout_test(&mut self, input: Input) -> bool {
        if self.onboarding != Some(Step::Layout) || self.screen != Screen::Keyboard {
            return false;
        }
        match input.key {
            Key::Char(c) if !c.is_control() => self.choices.kb_test.push(c),
            Key::Space => self.choices.kb_test.push(' '),
            Key::Backspace => {
                self.choices.kb_test.pop();
            }
            _ => return false,
        }
        self.sync_onboarding();
        true
    }
}

pub(super) fn wire(ui: &crate::AppWindow) {
    let g = ui.global::<Onboarding>();
    g.on_option_picked(|i| {
        with_app(move |a| a.pick_hidden_security(i == 1));
    });
    g.on_row_picked(|i| {
        with_app(move |a| a.onboarding_row(i as usize));
    });
    g.on_blank(|| {
        with_app(move |a| {
            if a.net.picked {
                a.net.picked = false;
                a.show_screen();
            }
        });
    });
    g.on_theme_picked(|i| {
        with_app(move |a| {
            a.choices.theme_nav.select(i as usize);
            a.pick_theme(i as usize);
            a.show_screen();
        });
    });
    g.on_account_tapped(|i| {
        with_app(move |a| a.account_tapped(i as usize));
    });
    g.on_start(|| {
        with_app(move |a| a.setup_activate(Stop::Start));
    });
    g.on_change_layout(|| {
        with_app(move |a| a.setup_activate(Stop::Layout));
    });
    g.on_step_picked(|i| {
        with_app(move |a| a.onboarding_goto(i as usize));
    });
    g.on_back(|| {
        with_app(App::onboarding_back);
    });
    g.on_skip(|| {
        with_app(|a| {
            if a.onboarding == Some(Step::Profile) {
                a.profile_activate(Stop::Skip);
            } else {
                a.onboarding_next();
            }
        });
    });
    g.on_stop_picked(|i| {
        with_app(move |a| a.setup_picked(i as usize));
    });
    g.on_next(|| {
        with_app(move |a| {
            if a.password_card() {
                a.choices.osk_kept = true;
                a.submit_password();
            } else {
                a.step_next();
            }
        });
    });
    g.on_reveal(|| {
        with_app(move |a| {
            a.net.show_password = !a.net.show_password;
            a.choices.osk_kept = true;
            a.show_screen();
        });
    });
    g.on_field(|| {
        with_app(move |a| {
            if a.onboarding == Some(Step::Layout) && a.screen == Screen::Keyboard {
                a.choices.kb_searching = false;
                a.choices.kb_osk = a.hands.pick_field();
                a.choices.osk_kept = true;
                a.show_screen();
            } else if a.profile_screen() {
                a.profile_field_tapped();
            } else if a.password_card() && a.net.list.busy.is_none() {
                a.net.pw_typing = true;
                a.net.pw_focus = None;
                a.net.pw_osk = a.hands.pick_field();
                a.choices.osk_kept = true;
                a.show_screen();
            }
        });
    });
    g.on_kb_search_tapped(|| {
        with_app(App::open_keyboard_search);
    });
}
