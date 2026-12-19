//! One `Store` made of three: what belongs to the stick (shared by every PC and profile), to this
//! PC, and to the signed-in profile. Each setting and blob goes to one of them by its name, so the
//! rest of Miop keeps using a single store.

use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use anyhow::Result;
use miop_core::media::MediaKey;

use crate::{MemoryStore, Store, WatchRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Every PC and profile on the stick: extensions, updates, the metadata cache.
    Stick,
    /// This PC: hardware, network, drives and library folders.
    Machine,
    /// The signed-in person: look, player, accounts, watch and torrent history.
    Profile,
    /// Kept only while Miop runs.
    Session,
}

const PROFILE_SETTINGS: &[&str] = &[
    "subtitles",
    "audio_evener",
    "reduce_motion",
    "private_mode",
    "episode_alerts",
    "auto_skip",
    "autoplay_next",
    "sub_keep_styling",
    "aniskip",
    "skip_filler",
    "dim_filler",
    "mal_adult",
    "files_hidden",
    "files_sort",
    "guess_chapters",
    "clock_24h",
    "theme",
    "mark_watched",
    "default_speed",
    "title_language",
    "romaji_titles",
    "volume_step",
    "audio_language",
    "subtitle_language",
    "open_episode",
    "hidden_shows",
    "upnext_countdown",
    "sub_size",
    "sub_pos",
    "sub_color",
    "sub_back",
    "accounts",
    "account_queue",
    "announced_episodes",
    "picker_scope",
    "torrent.history",
    "profile_onboarded",
];
const PROFILE_PREFIXES: &[&str] = &["find."];

const STICK_SETTINGS: &[&str] = &[
    "share_cache",
    "update_check",
    "update_download",
    "update_channel",
    "update_stage",
    "update_previous",
    "update_feed",
    "stick_onboarded",
];
const STICK_PREFIXES: &[&str] = &["ext."];

const SESSION_SETTINGS: &[&str] = &["night_light"];

const PROFILE_BLOBS: &[&str] = &["account-list-", "torrent-"];
const STICK_BLOBS: &[&str] = &["al-", "ext-"];

/// Where a setting lives. Anything not listed stays with the PC, as all settings did before profiles.
pub fn setting_scope(name: &str) -> Scope {
    if SESSION_SETTINGS.contains(&name) {
        Scope::Session
    } else if PROFILE_SETTINGS.contains(&name)
        || PROFILE_PREFIXES.iter().any(|p| name.starts_with(p))
    {
        Scope::Profile
    } else if STICK_SETTINGS.contains(&name) || STICK_PREFIXES.iter().any(|p| name.starts_with(p)) {
        Scope::Stick
    } else {
        Scope::Machine
    }
}

/// Where a blob lives, by the prefix of its name.
pub fn blob_scope(name: &str) -> Scope {
    if PROFILE_BLOBS.iter().any(|p| name.starts_with(p)) {
        Scope::Profile
    } else if STICK_BLOBS.iter().any(|p| name.starts_with(p)) {
        Scope::Stick
    } else {
        Scope::Machine
    }
}

pub struct SplitStore {
    stick: Arc<dyn Store>,
    machine: Arc<dyn Store>,
    profile: RwLock<Arc<dyn Store>>,
    session: MemoryStore,
}

impl SplitStore {
    /// Starts with no profile: what a profile would keep is held in memory until one signs in.
    pub fn new(stick: Arc<dyn Store>, machine: Arc<dyn Store>) -> Self {
        Self {
            stick,
            machine,
            profile: RwLock::new(Arc::new(MemoryStore::new())),
            session: MemoryStore::new(),
        }
    }

    pub fn stick(&self) -> &Arc<dyn Store> {
        &self.stick
    }

    pub fn machine(&self) -> &Arc<dyn Store> {
        &self.machine
    }

    pub fn profile(&self) -> Arc<dyn Store> {
        self.profile
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Puts a signed-in profile's store in place, flushing the one it replaces.
    pub fn set_profile(&self, store: Arc<dyn Store>) {
        let old = std::mem::replace(
            &mut *self.profile.write().unwrap_or_else(PoisonError::into_inner),
            store,
        );
        if let Err(e) = old.flush() {
            eprintln!("miop: cannot save the previous profile: {e:#}");
        }
    }

    fn layer(&self, scope: Scope) -> Layer<'_> {
        match scope {
            Scope::Stick => Layer::Fixed(&*self.stick),
            Scope::Machine => Layer::Fixed(&*self.machine),
            Scope::Session => Layer::Fixed(&self.session),
            Scope::Profile => Layer::Profile(self.profile()),
        }
    }

    fn setting_layer(&self, name: &str) -> Layer<'_> {
        self.layer(setting_scope(name))
    }

    fn blob_layer(&self, name: &str) -> Layer<'_> {
        self.layer(blob_scope(name))
    }

    fn persistent(&self) -> [Arc<dyn Store>; 3] {
        [self.stick.clone(), self.machine.clone(), self.profile()]
    }
}

enum Layer<'a> {
    Fixed(&'a (dyn Store + 'static)),
    Profile(Arc<dyn Store>),
}

impl std::ops::Deref for Layer<'_> {
    type Target = dyn Store;

    fn deref(&self) -> &Self::Target {
        match self {
            Layer::Fixed(store) => *store,
            Layer::Profile(store) => &**store,
        }
    }
}

impl Store for SplitStore {
    fn is_persistent(&self) -> bool {
        self.machine.is_persistent()
    }

    fn data_dir(&self) -> Option<PathBuf> {
        self.machine.data_dir()
    }

    fn watch(&self, key: &MediaKey) -> Result<Option<WatchRecord>> {
        self.profile().watch(key)
    }

    fn save_watch(&self, record: &WatchRecord) -> Result<()> {
        self.profile().save_watch(record)
    }

    fn history(&self, limit: usize) -> Result<Vec<WatchRecord>> {
        self.profile().history(limit)
    }

    fn forget_watch(&self, key: &MediaKey) -> Result<()> {
        self.profile().forget_watch(key)
    }

    fn folders(&self) -> Result<Vec<PathBuf>> {
        self.machine.folders()
    }

    fn add_folder(&self, path: PathBuf) -> Result<()> {
        self.machine.add_folder(path)
    }

    fn remove_folder(&self, path: &Path) -> Result<()> {
        self.machine.remove_folder(path)
    }

    fn setting(&self, name: &str) -> Result<Option<String>> {
        self.setting_layer(name).setting(name)
    }

    fn set_setting(&self, name: &str, value: &str) -> Result<()> {
        self.setting_layer(name).set_setting(name, value)
    }

    fn remove_setting(&self, name: &str) -> Result<()> {
        self.setting_layer(name).remove_setting(name)
    }

    fn settings_with_prefix(&self, prefix: &str) -> Result<Vec<(String, String)>> {
        let mut found = Vec::new();
        for scope in [Scope::Stick, Scope::Machine, Scope::Profile, Scope::Session] {
            found.extend(
                self.layer(scope)
                    .settings_with_prefix(prefix)?
                    .into_iter()
                    .filter(|(name, _)| setting_scope(name) == scope),
            );
        }
        found.sort();
        Ok(found)
    }

    fn is_full(&self) -> bool {
        self.persistent().iter().any(|s| s.is_full())
    }

    fn flush(&self) -> Result<()> {
        let mut first = Ok(());
        for store in self.persistent() {
            if let Err(e) = store.flush()
                && first.is_ok()
            {
                first = Err(e);
            }
        }
        first
    }

    fn flush_and_detach(&self) -> Result<()> {
        self.flush()?;
        self.detach();
        Ok(())
    }

    fn last_error(&self) -> Option<String> {
        self.persistent().iter().find_map(|s| s.last_error())
    }

    fn detach(&self) {
        for store in self.persistent() {
            store.detach();
        }
    }

    fn reattach(&self) {
        for store in self.persistent() {
            store.reattach();
        }
    }

    fn blob(&self, name: &str) -> Result<Option<Vec<u8>>> {
        self.blob_layer(name).blob(name)
    }

    fn set_blob(&self, name: &str, bytes: &[u8]) -> Result<()> {
        self.blob_layer(name).set_blob(name, bytes)
    }

    fn trim_blobs(&self, prefix: &str, max_bytes: u64) -> Result<u64> {
        self.blob_layer(prefix).trim_blobs(prefix, max_bytes)
    }

    fn shared(&self, kind: &str, query: &str) -> Option<Vec<u8>> {
        self.stick.shared(kind, query)
    }

    fn share(&self, kind: &str, query: &str, bytes: &[u8]) {
        self.stick.share(kind, query, bytes);
    }

    fn set_sharing(&self, on: bool) {
        self.stick.set_sharing(on);
    }

    fn trim_shared(&self, max_bytes: u64) -> u64 {
        self.stick.trim_shared(max_bytes)
    }

    /// Forgets this PC: its own data goes, the stick's and the profiles' stay.
    fn forget_device(&self) -> Result<()> {
        self.machine.forget_device()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split() -> (SplitStore, Arc<MemoryStore>, Arc<MemoryStore>) {
        let stick = Arc::new(MemoryStore::new());
        let machine = Arc::new(MemoryStore::new());
        (
            SplitStore::new(stick.clone(), machine.clone()),
            stick,
            machine,
        )
    }

    #[test]
    fn settings_go_to_the_stick_the_pc_or_the_profile() {
        assert_eq!(setting_scope("theme"), Scope::Profile);
        assert_eq!(setting_scope("find.last.21"), Scope::Profile);
        assert_eq!(setting_scope("accounts"), Scope::Profile);
        assert_eq!(setting_scope("ext.repositories"), Scope::Stick);
        assert_eq!(setting_scope("update_channel"), Scope::Stick);
        assert_eq!(setting_scope("wifi.6869"), Scope::Machine);
        assert_eq!(setting_scope("interface_scale"), Scope::Machine);
        assert_eq!(setting_scope("pad_map.AA:BB"), Scope::Machine);
        assert_eq!(setting_scope("night_light"), Scope::Session);
        assert_eq!(blob_scope("al-a1-00ff"), Scope::Stick);
        assert_eq!(blob_scope("ext-code-00ff"), Scope::Stick);
        assert_eq!(blob_scope("account-list-anilist"), Scope::Profile);
        assert_eq!(blob_scope("torrent-abcd"), Scope::Profile);
        assert_eq!(blob_scope("bitlocker_keys"), Scope::Machine);
    }

    #[test]
    fn each_layer_keeps_only_its_own() {
        let (store, stick, machine) = split();
        store.set_setting("theme", "paper").unwrap();
        store.set_setting("ext.repositories", "[]").unwrap();
        store.set_setting("kb_layout", "de").unwrap();
        store.set_setting("night_light", "on").unwrap();
        store.add_folder(PathBuf::from("/media/a")).unwrap();
        store.set_blob("al-s-1", b"show").unwrap();
        store.set_blob("account-list-anilist", b"list").unwrap();
        assert_eq!(
            stick.setting("ext.repositories").unwrap().as_deref(),
            Some("[]")
        );
        assert_eq!(machine.setting("kb_layout").unwrap().as_deref(), Some("de"));
        assert_eq!(machine.folders().unwrap(), [PathBuf::from("/media/a")]);
        assert_eq!(stick.blob("al-s-1").unwrap().as_deref(), Some(&b"show"[..]));
        for layer in [&*stick, &*machine] {
            assert_eq!(layer.setting("theme").unwrap(), None);
            assert_eq!(layer.setting("night_light").unwrap(), None);
            assert_eq!(layer.blob("account-list-anilist").unwrap(), None);
        }
        assert_eq!(store.setting("theme").unwrap().as_deref(), Some("paper"));
        assert_eq!(store.setting("night_light").unwrap().as_deref(), Some("on"));
    }

    #[test]
    fn a_signed_in_profile_replaces_what_was_kept_before_it() {
        let (store, _, _) = split();
        store.set_setting("theme", "paper").unwrap();
        store.set_setting("kb_layout", "de").unwrap();
        let profile = Arc::new(MemoryStore::new());
        profile.set_setting("theme", "midnight").unwrap();
        store.set_profile(profile.clone());
        assert_eq!(store.setting("theme").unwrap().as_deref(), Some("midnight"));
        assert_eq!(store.setting("kb_layout").unwrap().as_deref(), Some("de"));
        store.set_setting("audio_language", "ja").unwrap();
        assert_eq!(
            profile.setting("audio_language").unwrap().as_deref(),
            Some("ja")
        );
    }

    #[test]
    fn a_prefix_gathers_from_every_layer_without_strays() {
        let (store, _, machine) = split();
        store.set_setting("find.last.1", "a").unwrap();
        store.set_setting("wifi.61", "x").unwrap();
        machine.set_setting("find.last.9", "stray").unwrap();
        assert_eq!(
            store.settings_with_prefix("find.").unwrap(),
            [("find.last.1".to_owned(), "a".to_owned())]
        );
        assert_eq!(store.settings_with_prefix("wifi.").unwrap().len(), 1);
    }

    #[test]
    fn split_store_contract() {
        let (store, _, _) = split();
        crate::tests::run_all(&store);
        crate::tests::blobs_contract(&store);
    }
}
