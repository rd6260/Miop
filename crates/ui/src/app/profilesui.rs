//! Picking, unlocking and making profiles, as the onboarding's profile step, and changing the
//! signed-in one from Settings.

use std::sync::Arc;

use miop_store::profiles::{
    Lock, PIN_LEN, ProfileInfo, ProfileKey, Profiles, UnlockError, clean_name, secret_problem,
};
use miop_store::{FileStore, SplitStore};
use slint::{ModelRc, VecModel};

use super::settingsui::{choice, close};
use super::{App, post};
use crate::Onboarding;
use crate::input::{Input, Key};
use crate::onboarding::{self, PROFILE_ONBOARDED, Step, Stop};
use crate::overlays::{Kind, Toast};
use crate::screen::Screen;
use crate::settings::Prefs;

const DEFAULT_NAME: &str = "Default";
const PASSWORD_MAX: usize = 64;
const NAME_MAX: usize = 32;
const LOCKS: [Lock; 3] = [Lock::None, Lock::Pin, Lock::Password];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Stage {
    #[default]
    List,
    Unlock(usize),
    Name,
    Lock,
    Secret,
    Confirm,
}

impl Stage {
    fn index(self) -> i32 {
        match self {
            Stage::List => 0,
            Stage::Unlock(_) => 1,
            Stage::Name => 2,
            Stage::Lock => 3,
            Stage::Secret => 4,
            Stage::Confirm => 5,
        }
    }

    fn typed(self) -> bool {
        matches!(
            self,
            Stage::Unlock(_) | Stage::Name | Stage::Secret | Stage::Confirm
        )
    }
}

/// Why the profile screen is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Purpose {
    #[default]
    SignIn,
    Rename,
    ChangeLock,
}

pub(super) struct ProfileUi {
    registry: Option<Arc<Profiles>>,
    split: Arc<SplitStore>,
    list: Vec<ProfileInfo>,
    pub(super) current: Option<(ProfileInfo, ProfileKey)>,
    pub(super) stage: Stage,
    pub(super) purpose: Purpose,
    pub(super) focus: Option<Stop>,
    pub(super) text: String,
    name: String,
    lock: Option<Lock>,
    first: String,
    error: String,
    busy: bool,
    pub(super) osk: bool,
}

impl ProfileUi {
    pub(super) fn new(registry: Option<Profiles>, split: Arc<SplitStore>) -> Self {
        Self {
            registry: registry.map(Arc::new),
            split,
            list: Vec::new(),
            current: None,
            stage: Stage::List,
            purpose: Purpose::SignIn,
            focus: None,
            text: String::new(),
            name: String::new(),
            lock: None,
            first: String::new(),
            error: String::new(),
            busy: false,
            osk: false,
        }
    }

    pub(super) fn kept(&self) -> bool {
        self.registry.is_some()
    }

    fn secret_lock(&self) -> Option<Lock> {
        match self.stage {
            Stage::Unlock(i) => self.list.get(i).map(|p| p.lock),
            Stage::Secret | Stage::Confirm => self.lock,
            _ => None,
        }
    }

    fn reset_entry(&mut self) {
        self.text.clear();
        self.error.clear();
        self.osk = false;
    }
}

fn lock_label(lock: Lock) -> &'static str {
    match lock {
        Lock::None => "No lock",
        Lock::Pin => "PIN",
        Lock::Password => "Password",
    }
}

fn lock_word(lock: Option<Lock>) -> &'static str {
    match lock {
        Some(Lock::Pin) => "PIN",
        _ => "password",
    }
}

type Opened = (ProfileInfo, ProfileKey, FileStore);

impl App {
    pub(super) fn profile_screen(&self) -> bool {
        self.screen == Screen::Onboarding && self.onboarding == Some(Step::Profile)
    }

    pub(super) fn profile_field(&self) -> Option<crate::input::TextField<'_>> {
        let p = &self.profile;
        (self.profile_screen() && p.stage.typed() && p.focus == Some(Stop::Field)).then(|| {
            crate::input::TextField {
                secret: p.secret_lock().is_some(),
                ..crate::input::TextField::plain(&p.text)
            }
        })
    }

    pub(super) fn profile_osk(&self) -> bool {
        self.profile.osk && self.profile_screen() && self.profile.stage.typed()
    }

    pub(super) fn profile_name(&self) -> Option<(&str, &'static str)> {
        self.profile
            .current
            .as_ref()
            .map(|(info, _)| (info.name.as_str(), lock_label(info.lock)))
    }

    /// Opens the profile step at its list.
    pub(super) fn begin_profile_step(&mut self) {
        let p = &mut self.profile;
        p.purpose = Purpose::SignIn;
        p.stage = Stage::List;
        p.list = p.registry.as_ref().map(|r| r.list()).unwrap_or_default();
        p.reset_entry();
        p.busy = false;
        p.focus = Some(if p.list.is_empty() {
            Stop::Add
        } else {
            Stop::Row(0)
        });
        self.screen = Screen::Onboarding;
        self.show_screen();
    }

    fn profile_back_allowed(&self) -> bool {
        self.profile.stage != Stage::List
            || onboarding::previous(Step::Profile, self.plan()).is_some()
    }

    /// A name, PIN or password is being typed.
    pub(super) fn profile_typing(&self) -> bool {
        self.profile_screen() && self.profile.stage.typed()
    }

    pub(super) fn profile_rows(&self) -> Vec<Vec<Stop>> {
        let p = &self.profile;
        let mut rows: Vec<Vec<Stop>> = match p.stage {
            Stage::List => (0..p.list.len())
                .map(|i| vec![Stop::Row(i)])
                .chain([vec![Stop::Add]])
                .collect(),
            Stage::Lock => (0..LOCKS.len()).map(|i| vec![Stop::Row(i)]).collect(),
            _ => vec![vec![Stop::Field]],
        };
        let buttons = onboarding::nav_row(
            self.profile_back_allowed(),
            p.stage == Stage::List && p.list.is_empty() && p.purpose == Purpose::SignIn,
            p.stage.typed(),
        );
        if !buttons.is_empty() {
            rows.push(buttons);
        }
        rows
    }

    pub(super) fn sync_profile_step(&self, g: &Onboarding<'_>) {
        let p = &self.profile;
        let (title, sub) = match (p.stage, p.purpose) {
            (Stage::List, _) => (
                "Who's watching?".to_owned(),
                "Each profile keeps its own history, settings and sign-ins.".to_owned(),
            ),
            (Stage::Unlock(i), _) => (
                p.list.get(i).map_or_else(String::new, |p| p.name.clone()),
                format!("Enter the {} for this profile.", lock_word(p.secret_lock())),
            ),
            (Stage::Name, Purpose::Rename) => ("Rename profile".into(), String::new()),
            (Stage::Name, _) => (
                "New profile".into(),
                "What should this profile be called?".into(),
            ),
            (Stage::Lock, _) => (
                "Set up a lock".into(),
                "Forget the PIN or password and this profile is lost for good: Miop cannot reset it.".into(),
            ),
            (Stage::Secret, _) => (
                format!("Choose a {}", lock_word(p.lock)),
                if p.lock == Some(Lock::Pin) {
                    "4 digits.".into()
                } else {
                    "At least 4 characters.".into()
                },
            ),
            (Stage::Confirm, _) => (
                format!("Enter the {} again", lock_word(p.lock)),
                String::new(),
            ),
        };
        let rows = match p.stage {
            Stage::List => p
                .list
                .iter()
                .enumerate()
                .map(|(i, info)| {
                    let sub = if info.lock == Lock::None {
                        ""
                    } else {
                        lock_label(info.lock)
                    };
                    choice(
                        i,
                        "user-round",
                        &info.name,
                        sub,
                        false,
                        info.lock != Lock::None,
                    )
                })
                .chain([choice(
                    p.list.len(),
                    "plus",
                    "New profile",
                    "",
                    false,
                    false,
                )])
                .collect(),
            Stage::Lock => {
                let current = match p.purpose {
                    Purpose::ChangeLock => p.current.as_ref().map(|(info, _)| info.lock),
                    _ => p.lock,
                };
                LOCKS
                    .iter()
                    .enumerate()
                    .map(|(i, lock)| {
                        let (icon, sub) = match lock {
                            Lock::None => ("users", "Anyone can open it"),
                            Lock::Pin => ("key-round", "4 digits, quick to type"),
                            Lock::Password => ("lock", "Safest"),
                        };
                        choice(
                            i,
                            icon,
                            lock_label(*lock),
                            sub,
                            current == Some(*lock),
                            false,
                        )
                    })
                    .collect()
            }
            _ => Vec::new(),
        };
        let secret = p.secret_lock().is_some();
        let shown = if secret {
            "\u{2022}".repeat(p.text.chars().count())
        } else {
            p.text.clone()
        };
        let next = match (p.stage, p.purpose) {
            (Stage::Unlock(_), _) => "Unlock",
            (Stage::Name, Purpose::Rename) => "Save",
            (Stage::Confirm, Purpose::SignIn) => "Create",
            (Stage::Confirm, _) => "Save",
            _ => "Next",
        };
        g.set_profile_stage(p.stage.index());
        g.set_profile_title(title.into());
        g.set_profile_sub(sub.into());
        g.set_profile_rows(ModelRc::new(VecModel::from(close(rows))));
        g.set_profile_value(shown.into());
        g.set_profile_pin(p.secret_lock() == Some(Lock::Pin));
        g.set_profile_hint(
            match p.stage {
                Stage::Name => "Name",
                _ if p.secret_lock() == Some(Lock::Pin) => "PIN",
                _ => "Password",
            }
            .into(),
        );
        g.set_profile_error(p.error.as_str().into());
        g.set_profile_busy(p.busy);
        g.set_profile_next(
            if p.busy {
                match p.stage {
                    Stage::Unlock(_) => "Unlocking...",
                    _ => "Saving...",
                }
            } else {
                next
            }
            .into(),
        );
        g.set_profile_skip(
            p.stage == Stage::List && p.list.is_empty() && p.purpose == Purpose::SignIn,
        );
        g.set_profile_back(self.profile_back_allowed());
        g.set_osk(self.profile_osk());
    }

    pub(super) fn input_profile(&mut self, input: Input) -> Option<crate::screen::Action> {
        if self.profile.busy {
            return None;
        }
        let typing = self.profile.stage.typed() && self.profile.focus == Some(Stop::Field);
        match input.key {
            Key::Char(_) | Key::Space if self.profile.stage.typed() => {
                self.profile.focus = Some(Stop::Field);
                self.profile_type(input.key);
            }
            Key::Backspace if typing => self.profile_type(input.key),
            Key::Enter if typing && self.pad_active() && !self.profile.osk => {
                self.profile.osk = true;
                self.choices.osk_kept = true;
                self.show_screen();
            }
            Key::Enter if typing => self.profile_submit(),
            Key::Escape if self.profile.osk => {
                self.profile.osk = false;
                self.show_screen();
            }
            Key::Escape | Key::Backspace => self.profile_back(),
            Key::Up | Key::Left | Key::Down | Key::Right => {
                self.profile.focus = onboarding::move_focus(
                    &self.profile_rows(),
                    self.profile.focus,
                    input.key,
                    &[],
                );
                self.show_screen();
            }
            Key::Enter | Key::Space => {
                if let Some(stop) = self.profile.focus {
                    self.profile_activate(stop);
                }
            }
            _ => {}
        }
        None
    }

    pub(super) fn profile_osk_typed(&mut self, input: Input) {
        match input.key {
            Key::Enter => self.profile_submit(),
            Key::Escape => {}
            key => {
                self.profile.focus = Some(Stop::Field);
                self.profile_type(key);
            }
        }
    }

    pub(super) fn close_profile_osk(&mut self) {
        self.profile.osk = false;
        self.show_screen();
    }

    pub(super) fn profile_field_tapped(&mut self) {
        if self.profile.stage.typed() && !self.profile.busy {
            self.profile.focus = Some(Stop::Field);
            self.profile.osk = self.hands.pick_field();
            self.choices.osk_kept = true;
            self.show_screen();
        }
    }

    fn profile_type(&mut self, key: Key) {
        let lock = self.profile.secret_lock();
        let p = &mut self.profile;
        let len = p.text.chars().count();
        let fits = match key {
            Key::Char(c) if lock == Some(Lock::Pin) => c.is_ascii_digit() && len < PIN_LEN,
            Key::Char(c) => {
                !c.is_control()
                    && len
                        < if lock.is_some() {
                            PASSWORD_MAX
                        } else {
                            NAME_MAX
                        }
            }
            Key::Space => {
                lock != Some(Lock::Pin)
                    && len
                        < if lock.is_some() {
                            PASSWORD_MAX
                        } else {
                            NAME_MAX
                        }
            }
            _ => true,
        };
        if fits && super::field::typed(&mut p.text, key) {
            p.error.clear();
        }
        let ready = lock == Some(Lock::Pin) && p.text.chars().count() == PIN_LEN;
        if ready && matches!(p.stage, Stage::Unlock(_) | Stage::Secret | Stage::Confirm) {
            self.profile_submit();
            return;
        }
        self.show_screen();
    }

    pub(super) fn profile_activate(&mut self, stop: Stop) {
        if self.profile.busy {
            return;
        }
        let stage = self.profile.stage;
        match stop {
            Stop::Back => self.profile_back(),
            Stop::Skip => self.profile_skip(),
            Stop::Next => self.profile_submit(),
            Stop::Field => self.profile_field_tapped(),
            Stop::Add if stage == Stage::List => {
                self.profile.stage = Stage::Name;
                self.profile.name.clear();
                self.profile.lock = None;
                self.profile.reset_entry();
                self.profile.focus = Some(Stop::Field);
                self.show_screen();
            }
            Stop::Row(i) if stage == Stage::List => self.profile_pick(i),
            Stop::Row(i) if stage == Stage::Lock => {
                let Some(lock) = LOCKS.get(i).copied() else {
                    return;
                };
                self.profile.lock = Some(lock);
                if lock == Lock::None {
                    self.profile_finish_secret(String::new());
                } else {
                    self.profile.stage = Stage::Secret;
                    self.profile.first.clear();
                    self.profile.reset_entry();
                    self.profile.focus = Some(Stop::Field);
                    self.show_screen();
                }
            }
            _ => {}
        }
    }

    fn profile_pick(&mut self, i: usize) {
        let Some(info) = self.profile.list.get(i).cloned() else {
            return;
        };
        if info.lock == Lock::None {
            self.profile_unlock(i, String::new());
            return;
        }
        self.profile.stage = Stage::Unlock(i);
        self.profile.reset_entry();
        self.profile.focus = Some(Stop::Field);
        self.show_screen();
    }

    fn profile_back(&mut self) {
        let p = &mut self.profile;
        let to = match (p.stage, p.purpose) {
            (Stage::List, _) => None,
            (Stage::Name, Purpose::Rename) | (Stage::Lock, Purpose::ChangeLock) => {
                self.leave_profile_screen();
                return;
            }
            (Stage::Unlock(_) | Stage::Name, _) => Some(Stage::List),
            (Stage::Lock, _) => Some(Stage::Name),
            (Stage::Secret, _) => Some(Stage::Lock),
            (Stage::Confirm, _) => Some(Stage::Secret),
        };
        match to {
            None => {
                if let Some(previous) = onboarding::previous(Step::Profile, self.plan()) {
                    self.begin_onboarding(previous);
                }
            }
            Some(stage) => {
                let from = p.stage;
                p.stage = stage;
                p.reset_entry();
                p.focus = Some(match (stage, from) {
                    (Stage::List, Stage::Unlock(i)) => Stop::Row(i),
                    (Stage::List, _) => Stop::Add,
                    (Stage::Lock, _) => {
                        Stop::Row(LOCKS.iter().position(|l| Some(*l) == p.lock).unwrap_or(0))
                    }
                    (Stage::Name, _) => {
                        p.text = p.name.clone();
                        Stop::Field
                    }
                    _ => Stop::Field,
                });
                self.show_screen();
            }
        }
    }

    fn profile_submit(&mut self) {
        if self.profile.busy {
            return;
        }
        let p = &mut self.profile;
        match p.stage {
            Stage::List | Stage::Lock => {}
            Stage::Unlock(i) => {
                if p.text.is_empty() {
                    p.error = format!("Enter the {}.", lock_word(p.secret_lock()));
                    self.show_screen();
                    return;
                }
                let secret = std::mem::take(&mut p.text);
                self.profile_unlock(i, secret);
            }
            Stage::Name => {
                let Some(name) = clean_name(&p.text) else {
                    p.error = format!("A name has 1 to {NAME_MAX} characters.");
                    self.show_screen();
                    return;
                };
                let me = p.current.as_ref().map(|(info, _)| info.id.as_str());
                let mine = |other: &ProfileInfo| {
                    p.purpose == Purpose::Rename && Some(other.id.as_str()) == me
                };
                if p.list
                    .iter()
                    .any(|o| !mine(o) && o.name.to_lowercase() == name.to_lowercase())
                {
                    p.error = format!("There is already a profile called {name}.");
                    self.show_screen();
                    return;
                }
                if p.purpose == Purpose::Rename {
                    self.profile_rename(name);
                    return;
                }
                p.name = name;
                p.stage = Stage::Lock;
                p.reset_entry();
                p.focus = Some(Stop::Row(
                    LOCKS.iter().position(|l| Some(*l) == p.lock).unwrap_or(0),
                ));
                self.show_screen();
            }
            Stage::Secret => {
                let lock = p.lock.unwrap_or(Lock::Password);
                if let Some(problem) = secret_problem(lock, &p.text) {
                    p.error = problem.into();
                    p.text.clear();
                    self.show_screen();
                    return;
                }
                p.first = std::mem::take(&mut p.text);
                p.stage = Stage::Confirm;
                p.reset_entry();
                p.focus = Some(Stop::Field);
                self.show_screen();
            }
            Stage::Confirm => {
                if p.text != p.first {
                    p.stage = Stage::Secret;
                    p.reset_entry();
                    p.first.clear();
                    p.error = format!(
                        "Those didn't match. Choose the {} again.",
                        lock_word(p.lock)
                    );
                    p.focus = Some(Stop::Field);
                    self.show_screen();
                    return;
                }
                let secret = std::mem::take(&mut p.text);
                p.first.clear();
                self.profile_finish_secret(secret);
            }
        }
    }

    /// The lock and secret are chosen: make the profile, or change the signed-in one's lock.
    fn profile_finish_secret(&mut self, secret: String) {
        let lock = self.profile.lock.unwrap_or(Lock::None);
        match self.profile.purpose {
            Purpose::ChangeLock => self.profile_change_lock(lock, secret),
            _ => {
                let name = self.profile.name.clone();
                self.profile_create(name, lock, secret, false);
            }
        }
    }

    /// Runs slow profile work (the PIN or password check) away from the window.
    fn profile_work(&mut self, work: impl FnOnce(&Profiles) -> Done + Send + 'static) {
        let Some(registry) = self.profile.registry.clone() else {
            return;
        };
        self.profile.busy = true;
        self.profile.error.clear();
        self.profile.osk = false;
        self.show_screen();
        std::thread::spawn(move || {
            let done = work(&registry);
            post(move |app| app.profile_done(done));
        });
    }

    fn profile_unlock(&mut self, i: usize, secret: String) {
        let Some(info) = self.profile.list.get(i).cloned() else {
            return;
        };
        self.profile_work(move |registry| match registry.unlock(&info.id, &secret) {
            Ok(key) => match registry.open(&key) {
                Ok(store) => Done::SignedIn {
                    opened: (info, key, store),
                    made: Made::Before,
                },
                Err(e) => Done::Failed(format!("Could not open this profile: {e:#}")),
            },
            Err(UnlockError::WrongSecret) => Done::Wrong,
            Err(e) => Done::Failed(format!("Could not open this profile: {e}")),
        });
    }

    fn profile_create(&mut self, name: String, lock: Lock, secret: String, skipped: bool) {
        self.profile_work(move |registry| {
            let made = registry
                .create(&name, lock, &secret)
                .and_then(|(info, key)| registry.open(&key).map(|store| (info, key, store)));
            match made {
                Ok(opened) => Done::SignedIn {
                    opened,
                    made: if skipped { Made::Skipped } else { Made::Now },
                },
                Err(e) => Done::Failed(format!("{e:#}")),
            }
        });
    }

    fn profile_skip(&mut self) {
        if self.profile.stage == Stage::List && self.profile.list.is_empty() {
            self.profile_create(DEFAULT_NAME.into(), Lock::None, String::new(), true);
        }
    }

    fn profile_change_lock(&mut self, lock: Lock, secret: String) {
        let Some((_, key)) = self.profile.current.clone() else {
            return;
        };
        self.profile_work(
            move |registry| match registry.change_lock(&key, lock, &secret) {
                Ok(()) => Done::LockChanged(lock),
                Err(e) => Done::Failed(format!("Could not change the lock: {e:#}")),
            },
        );
    }

    fn profile_rename(&mut self, name: String) {
        let (Some(registry), Some((info, _))) =
            (self.profile.registry.clone(), self.profile.current.as_mut())
        else {
            return;
        };
        match registry.rename(&info.id, &name) {
            Ok(name) => {
                info.name = name;
                self.leave_profile_screen();
                self.push_toast(Toast::new(Kind::Info, "user-round", "Profile renamed"));
            }
            Err(e) => {
                self.profile.error = format!("{e:#}");
                self.show_screen();
            }
        }
    }

    fn profile_done(&mut self, done: Done) {
        self.profile.busy = false;
        match done {
            Done::SignedIn { opened, made } => self.signed_in(opened, made),
            Done::Wrong => {
                let lock = self.profile.secret_lock();
                self.profile.error = format!("That {} is wrong.", lock_word(lock));
                self.profile.text.clear();
                self.profile.focus = Some(Stop::Field);
                self.show_screen();
            }
            Done::LockChanged(lock) => {
                if let Some((info, _)) = self.profile.current.as_mut() {
                    info.lock = lock;
                }
                self.leave_profile_screen();
                self.push_toast(Toast::new(Kind::Info, "lock", "Lock changed"));
            }
            Done::Failed(error) => {
                self.profile.error = error;
                self.show_screen();
            }
        }
    }

    fn signed_in(&mut self, (info, key, store): Opened, made: Made) {
        self.profile.split.set_profile(Arc::new(store));
        if made == Made::Skipped {
            let _ = self.store.set_setting(PROFILE_ONBOARDED, "1");
        }
        self.profile.current = Some((info, key));
        self.profile.reset_entry();
        self.profile.stage = Stage::List;
        self.reload_profile();
        if self.onboarding.is_none() {
            self.show_screen();
            return;
        }
        // A new profile goes on to its accounts, wherever setting up this PC had stopped.
        let saved = (made != Made::Now)
            .then(|| self.store.setting(onboarding::STEP).ok().flatten())
            .flatten();
        match onboarding::after_profile(self.plan(), saved.as_deref()) {
            Some(step) => {
                self.remember_step(Some(step));
                self.begin_onboarding(step);
            }
            None => self.finish_onboarding(),
        }
    }

    /// Picks up the signed-in profile's settings, sign-ins and history.
    fn reload_profile(&mut self) {
        self.prefs = Prefs::load(&*self.store);
        miop_core::resume::set_watched_percent(self.prefs.mark_watched);
        self.apply_prefs_to_player();
        self.apply_look();
        self.torrents.history_loaded = false;
        self.torrents.history = Default::default();
        self.load_accounts();
        self.rebuild_library();
        self.rebuild_home();
        self.rebuild_settings();
        self.sync_status();
    }

    /// Signs in to the profile without a lock made for runs that skip setting up, making it if
    /// needed.
    pub(super) fn sign_in_default(&mut self) {
        let Some(registry) = self.profile.registry.clone() else {
            return;
        };
        let found = registry
            .list()
            .into_iter()
            .find(|p| p.lock == Lock::None && p.name == DEFAULT_NAME);
        let opened = match found {
            Some(info) => registry
                .unlock(&info.id, "")
                .map_err(|e| anyhow::anyhow!("{e}"))
                .map(|key| (info, key)),
            None => registry.create(DEFAULT_NAME, Lock::None, ""),
        }
        .and_then(|(info, key)| registry.open(&key).map(|store| (info, key, store)));
        match opened {
            Ok(opened) => {
                self.signed_in(opened, Made::Skipped);
            }
            Err(e) => eprintln!("miop: cannot open the default profile: {e:#}"),
        }
    }

    fn leave_profile_screen(&mut self) {
        self.profile.reset_entry();
        self.profile.stage = Stage::List;
        self.profile.purpose = Purpose::SignIn;
        self.onboarding = None;
        self.screen = Screen::Settings;
        self.rebuild_settings();
        self.show_screen();
    }

    fn open_profile_screen(&mut self, purpose: Purpose, stage: Stage) {
        if self.profile.current.is_none() {
            return;
        }
        let p = &mut self.profile;
        p.list = p.registry.as_ref().map(|r| r.list()).unwrap_or_default();
        p.purpose = purpose;
        p.stage = stage;
        p.reset_entry();
        p.busy = false;
        self.onboarding = Some(Step::Profile);
        self.screen = Screen::Onboarding;
        self.show_screen();
    }

    pub(super) fn rename_profile(&mut self) {
        let name = self
            .profile_name()
            .map(|(n, _)| n.to_owned())
            .unwrap_or_default();
        self.open_profile_screen(Purpose::Rename, Stage::Name);
        self.profile.text = name;
        self.profile.focus = Some(Stop::Field);
        self.show_screen();
    }

    pub(super) fn change_profile_lock(&mut self) {
        let lock = self.profile.current.as_ref().map(|(info, _)| info.lock);
        self.open_profile_screen(Purpose::ChangeLock, Stage::Lock);
        self.profile.lock = lock;
        self.profile.focus = Some(Stop::Row(
            LOCKS.iter().position(|l| Some(*l) == lock).unwrap_or(0),
        ));
        self.show_screen();
    }

    pub(super) fn switch_profile(&mut self) {
        if self.live.playing.is_some() {
            self.stop();
        }
        self.restart_miop();
    }

    pub(super) fn delete_profile(&mut self) {
        let (Some(registry), Some((info, _))) =
            (self.profile.registry.clone(), self.profile.current.take())
        else {
            return;
        };
        self.profile
            .split
            .set_profile(Arc::new(miop_store::MemoryStore::new()));
        match registry.delete(&info.id) {
            Ok(()) => {
                eprintln!("miop: deleted a profile");
                self.restart_miop();
            }
            Err(e) => {
                self.notice = format!("Could not delete the profile: {e:#}");
                self.show_screen();
            }
        }
    }

    /// Starts Miop again at the profile picker.
    fn restart_miop(&mut self) {
        let _ = self.store.flush();
        miop_sources::drives::close_all();
        #[cfg(unix)]
        if !self.data.on_stick()
            && let Ok(exe) = std::env::current_exe()
        {
            use std::os::unix::process::CommandExt;
            let e = std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .env_remove("MIOP_SKIP_ONBOARDING")
                .exec();
            eprintln!("miop: cannot start again: {e}");
        }
        std::process::exit(129);
    }
}

/// How the profile being signed in to came to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Made {
    Before,
    Now,
    /// By skipping, so its own steps are skipped too.
    Skipped,
}

enum Done {
    SignedIn { opened: Opened, made: Made },
    Wrong,
    LockChanged(Lock),
    Failed(String),
}
