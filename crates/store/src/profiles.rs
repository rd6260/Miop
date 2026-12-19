//! Profiles on the stick: each has a name, an optional PIN or password, and its own encrypted
//! store. The store's key is random; the PIN or password only wraps it, so changing the lock never
//! touches the data, and a wrong secret fails before the store is opened. Without the secret the
//! data cannot be read, so a forgotten secret loses the profile.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use hkdf::Hkdf;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::crypt::{self, DeviceKeys};
use crate::file::FileStore;

const INFO: &str = "profile.json";
const NAME_MAX: usize = 32;
pub const PIN_LEN: usize = 4;
pub const PASSWORD_MIN: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lock {
    None,
    Pin,
    Password,
}

/// How hard a secret is to turn into a key: Argon2id memory in KiB, passes and lanes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cost {
    pub memory: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl Cost {
    pub const NORMAL: Cost = Cost {
        memory: 64 * 1024,
        passes: 3,
        lanes: 1,
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileInfo {
    pub id: String,
    pub name: String,
    pub lock: Lock,
    pub created: u64,
}

/// A profile's store key once its secret was right, kept to change the lock without asking again.
#[derive(Clone)]
pub struct ProfileKey {
    id: String,
    key: [u8; 32],
}

impl std::fmt::Debug for ProfileKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProfileKey")
            .field("id", &self.id)
            .field("key", &"<hidden>")
            .finish()
    }
}

impl ProfileKey {
    pub fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Debug)]
pub enum UnlockError {
    WrongSecret,
    Failed(anyhow::Error),
}

impl std::fmt::Display for UnlockError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            UnlockError::WrongSecret => f.write_str("the PIN or password is wrong"),
            UnlockError::Failed(e) => write!(f, "{e:#}"),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Saved {
    name: String,
    lock: Lock,
    created: u64,
    salt: String,
    cost: Cost,
    wrapped: String,
}

pub struct Profiles {
    dir: PathBuf,
    cost: Cost,
}

/// A name a profile may have: trimmed, 1 to 32 characters, no control characters.
pub fn clean_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= NAME_MAX && !name.chars().any(char::is_control))
        .then(|| name.to_owned())
}

/// Why a secret cannot be used for a lock, if it cannot.
pub fn secret_problem(lock: Lock, secret: &str) -> Option<&'static str> {
    match lock {
        Lock::None => None,
        Lock::Pin if secret.len() == PIN_LEN && secret.bytes().all(|b| b.is_ascii_digit()) => None,
        Lock::Pin => Some("A PIN has 4 digits."),
        Lock::Password if secret.chars().count() >= PASSWORD_MIN => None,
        Lock::Password => Some("A password has at least 4 characters."),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        bail!("odd hex length");
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).context("bad hex"))
        .collect()
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    getrandom::fill(&mut out).map_err(|e| anyhow::anyhow!("no random numbers: {e}"))?;
    Ok(out)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn wrapping_key(lock: Lock, secret: &str, salt: &[u8], cost: Cost) -> Result<[u8; 32]> {
    let mut key = [0u8; 32];
    if lock == Lock::None {
        Hkdf::<Sha256>::new(Some(salt), b"no lock")
            .expand(b"miop profile key", &mut key)
            .expect("32 bytes fit");
        return Ok(key);
    }
    let params = argon2::Params::new(cost.memory, cost.passes, cost.lanes, Some(32))
        .map_err(|e| anyhow::anyhow!("bad key cost: {e}"))?;
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(secret.as_bytes(), salt, &mut key)
        .map_err(|e| anyhow::anyhow!("cannot derive the profile key: {e}"))?;
    Ok(key)
}

impl Profiles {
    pub fn new(dir: &Path) -> Self {
        Self::with_cost(dir, Cost::NORMAL)
    }

    pub fn with_cost(dir: &Path, cost: Cost) -> Self {
        Self {
            dir: dir.to_path_buf(),
            cost,
        }
    }

    fn info_path(&self, id: &str) -> PathBuf {
        self.dir.join(id).join(INFO)
    }

    fn read(&self, id: &str) -> Result<Saved> {
        let path = self.info_path(id);
        let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_slice(&bytes).with_context(|| format!("reading {}", path.display()))
    }

    fn write(&self, id: &str, saved: &Saved) -> Result<()> {
        crypt::write_atomic(&self.info_path(id), &serde_json::to_vec_pretty(saved)?)
    }

    /// Every profile, oldest first. A folder that is not a readable profile is left out.
    pub fn list(&self) -> Vec<ProfileInfo> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut found: Vec<ProfileInfo> = entries
            .flatten()
            .filter_map(|e| {
                let id = e.file_name().to_str()?.to_owned();
                let saved = self.read(&id).ok()?;
                Some(ProfileInfo {
                    id,
                    name: saved.name,
                    lock: saved.lock,
                    created: saved.created,
                })
            })
            .collect();
        found.sort_by(|a, b| a.created.cmp(&b.created).then_with(|| a.id.cmp(&b.id)));
        found
    }

    fn name_taken(&self, name: &str, except: Option<&str>) -> bool {
        self.list()
            .iter()
            .any(|p| Some(p.id.as_str()) != except && p.name.to_lowercase() == name.to_lowercase())
    }

    fn check_name(&self, name: &str, except: Option<&str>) -> Result<String> {
        let Some(name) = clean_name(name) else {
            bail!("A name has 1 to {NAME_MAX} characters.");
        };
        if self.name_taken(&name, except) {
            bail!("There is already a profile called {name}.");
        }
        Ok(name)
    }

    fn wrap(&self, key: &[u8; 32], lock: Lock, secret: &str) -> Result<(String, String)> {
        if let Some(problem) = secret_problem(lock, secret) {
            bail!("{problem}");
        }
        let salt: [u8; 16] = random()?;
        let wrapping = wrapping_key(lock, secret, &salt, self.cost)?;
        Ok((hex(&salt), hex(&crypt::seal(&wrapping, key)?)))
    }

    /// Makes a profile and returns it with its key, ready to open.
    pub fn create(
        &self,
        name: &str,
        lock: Lock,
        secret: &str,
    ) -> Result<(ProfileInfo, ProfileKey)> {
        let name = self.check_name(name, None)?;
        let key: [u8; 32] = random()?;
        let (salt, wrapped) = self.wrap(&key, lock, secret)?;
        let id = hex(&random::<8>()?);
        let created = now();
        self.write(
            &id,
            &Saved {
                name: name.clone(),
                lock,
                created,
                salt,
                cost: self.cost,
                wrapped,
            },
        )?;
        Ok((
            ProfileInfo {
                id: id.clone(),
                name,
                lock,
                created,
            },
            ProfileKey { id, key },
        ))
    }

    /// Checks a profile's secret and returns its key. Slow on purpose when there is a lock.
    pub fn unlock(&self, id: &str, secret: &str) -> std::result::Result<ProfileKey, UnlockError> {
        let saved = self.read(id).map_err(UnlockError::Failed)?;
        let salt = unhex(&saved.salt).map_err(UnlockError::Failed)?;
        let wrapped = unhex(&saved.wrapped).map_err(UnlockError::Failed)?;
        let wrapping =
            wrapping_key(saved.lock, secret, &salt, saved.cost).map_err(UnlockError::Failed)?;
        let plain = crypt::open(&wrapping, &wrapped).map_err(|_| UnlockError::WrongSecret)?;
        let key: [u8; 32] = plain
            .try_into()
            .map_err(|_| UnlockError::Failed(anyhow::anyhow!("the profile key is damaged")))?;
        Ok(ProfileKey {
            id: id.to_owned(),
            key,
        })
    }

    /// Opens an unlocked profile's store.
    pub fn open(&self, key: &ProfileKey) -> Result<FileStore> {
        let keys = DeviceKeys {
            dir_name: key.id.clone(),
            key: key.key,
        };
        FileStore::open(&self.dir.join(&key.id), &keys)
    }

    pub fn change_lock(&self, key: &ProfileKey, lock: Lock, secret: &str) -> Result<()> {
        let mut saved = self.read(&key.id)?;
        let (salt, wrapped) = self.wrap(&key.key, lock, secret)?;
        saved.lock = lock;
        saved.salt = salt;
        saved.wrapped = wrapped;
        saved.cost = self.cost;
        self.write(&key.id, &saved)
    }

    pub fn rename(&self, id: &str, name: &str) -> Result<String> {
        let name = self.check_name(name, Some(id))?;
        let mut saved = self.read(id)?;
        saved.name = name.clone();
        self.write(id, &saved)?;
        Ok(name)
    }

    /// Removes a profile and everything in it. Its folder is renamed first, so a half-finished
    /// removal never leaves a profile that looks whole.
    pub fn delete(&self, id: &str) -> Result<()> {
        let dir = self.dir.join(id);
        let gone = self.dir.join(format!(".{id}.removing"));
        fs::rename(&dir, &gone).with_context(|| format!("removing {}", dir.display()))?;
        fs::remove_dir_all(&gone).with_context(|| format!("removing {}", gone.display()))
    }

    /// Finishes removals that were cut short.
    pub fn tidy(&self) {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(".removing") {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Store;

    const CHEAP: Cost = Cost {
        memory: 64,
        passes: 1,
        lanes: 1,
    };

    fn profiles() -> (tempfile::TempDir, Profiles) {
        let dir = tempfile::tempdir().unwrap();
        let profiles = Profiles::with_cost(&dir.path().join("profiles"), CHEAP);
        (dir, profiles)
    }

    #[test]
    fn a_profile_opens_with_its_secret_and_not_without() {
        let (_dir, profiles) = profiles();
        let (info, key) = profiles.create("  Rohan ", Lock::Pin, "1234").unwrap();
        assert_eq!(info.name, "Rohan");
        let store = profiles.open(&key).unwrap();
        store.set_setting("theme", "paper").unwrap();
        store.flush().unwrap();
        drop(store);
        assert!(matches!(
            profiles.unlock(&info.id, "1235"),
            Err(UnlockError::WrongSecret)
        ));
        let again = profiles.unlock(&info.id, "1234").unwrap();
        let store = profiles.open(&again).unwrap();
        assert_eq!(store.setting("theme").unwrap().as_deref(), Some("paper"));
        assert!(!store.recovered);
    }

    #[test]
    fn a_profile_without_a_lock_opens_with_nothing() {
        let (_dir, profiles) = profiles();
        let (info, _) = profiles.create("Default", Lock::None, "").unwrap();
        assert!(profiles.unlock(&info.id, "").is_ok());
        assert_eq!(profiles.list(), [info]);
    }

    #[test]
    fn changing_the_lock_keeps_the_data() {
        let (_dir, profiles) = profiles();
        let (info, key) = profiles.create("Miop", Lock::Password, "hunter22").unwrap();
        let store = profiles.open(&key).unwrap();
        store.set_setting("audio_language", "ja").unwrap();
        store.flush().unwrap();
        drop(store);
        profiles.change_lock(&key, Lock::Pin, "0420").unwrap();
        assert!(matches!(
            profiles.unlock(&info.id, "hunter22"),
            Err(UnlockError::WrongSecret)
        ));
        let key = profiles.unlock(&info.id, "0420").unwrap();
        let store = profiles.open(&key).unwrap();
        assert_eq!(
            store.setting("audio_language").unwrap().as_deref(),
            Some("ja")
        );
        assert_eq!(profiles.list()[0].lock, Lock::Pin);
    }

    #[test]
    fn names_are_checked_and_kept_apart() {
        let (_dir, profiles) = profiles();
        let (a, _) = profiles.create("Aki", Lock::None, "").unwrap();
        assert!(profiles.create("aki", Lock::None, "").is_err());
        assert!(profiles.create("   ", Lock::None, "").is_err());
        assert!(profiles.create(&"x".repeat(33), Lock::None, "").is_err());
        let (b, _) = profiles.create("Ben", Lock::None, "").unwrap();
        assert!(profiles.rename(&b.id, "AKI").is_err());
        assert_eq!(profiles.rename(&a.id, "aki").unwrap(), "aki");
        let names: Vec<_> = profiles.list().into_iter().map(|p| p.name).collect();
        assert_eq!(names.len(), 2);
        assert!(names.contains(&"aki".to_owned()) && names.contains(&"Ben".to_owned()));
    }

    #[test]
    fn secrets_must_fit_their_lock() {
        let (_dir, profiles) = profiles();
        assert!(profiles.create("A", Lock::Pin, "12a4").is_err());
        assert!(profiles.create("A", Lock::Pin, "12345").is_err());
        assert!(profiles.create("A", Lock::Password, "abc").is_err());
        assert!(profiles.list().is_empty());
        assert_eq!(secret_problem(Lock::Pin, "0000"), None);
    }

    #[test]
    fn a_deleted_profile_is_gone() {
        let (_dir, profiles) = profiles();
        let (a, _) = profiles.create("A", Lock::None, "").unwrap();
        let (b, _) = profiles.create("B", Lock::None, "").unwrap();
        profiles.delete(&a.id).unwrap();
        assert_eq!(profiles.list(), [b]);
        profiles.tidy();
    }
}
