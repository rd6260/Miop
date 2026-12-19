mod args;
#[cfg(target_os = "linux")]
mod helper;
mod selftest;
mod update;

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use anyhow::Context;
use miop_player::PlayerConfig;
use miop_store::machine_id::{legacy_machine_id, machine_id, read_hardware_ids};
use miop_store::profiles::Profiles;
use miop_store::{
    CommonCache, FileStore, MemoryStore, SplitStore, Store, derive, load_or_create_salt, rekey,
    stick_keys,
};
use miop_system::stick::Stick;
use miop_ui::{DataState, Deps};

type Opened = (
    Arc<SplitStore>,
    DataState,
    Option<Stick>,
    bool,
    Option<Profiles>,
);

const LEGACY_DATA: &str = "animeos";
const SHARED_DATA: &str = "shared";
const LAYOUT_FILE: &str = "layout";
/// Data kept before profiles is not carried over: Miop starts fresh once.
const LAYOUT: &str = "profiles";

fn in_memory(state: DataState) -> Opened {
    let split = SplitStore::new(Arc::new(MemoryStore::new()), Arc::new(MemoryStore::new()));
    (Arc::new(split), state, None, false, None)
}

fn drop_legacy_data(mount: &Path) {
    let legacy = mount.join(LEGACY_DATA);
    if !legacy.is_dir() {
        return;
    }
    std::thread::spawn(move || match std::fs::remove_dir_all(&legacy) {
        Ok(()) => eprintln!("miop: removed the old {LEGACY_DATA} data folder"),
        Err(e) => eprintln!("miop: cannot remove {}: {e}", legacy.display()),
    });
}

/// Removes data from before profiles, once, keeping the install salt and the metadata cache.
fn start_fresh(root: &Path, old: &[&str]) -> anyhow::Result<()> {
    let marker = root.join(LAYOUT_FILE);
    if std::fs::read_to_string(&marker).is_ok_and(|v| v.trim() == LAYOUT) {
        return Ok(());
    }
    for name in old {
        let path = root.join(name);
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match removed {
            Ok(()) => eprintln!("miop: removed {} from before profiles", path.display()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("removing {}", path.display())),
        }
    }
    miop_store::crypt::write_atomic(&marker, LAYOUT.as_bytes())
}

fn open_stick_store(mount: &Path) -> Opened {
    if Path::new("/run/miop/data-failed").exists() {
        return in_memory(DataState::Failed);
    }
    let Some(mut stick) = Stick::find(mount) else {
        if Stick::boot().is_none() {
            eprintln!("miop: the stick is gone, so nothing is saved");
            return in_memory(DataState::Removed);
        }
        if miop_system::stick::is_ventoy() && miop_system::stick::running_from_stick() {
            eprintln!("miop: running from the Ventoy stick, so nothing is saved");
            return in_memory(DataState::Ventoy);
        }
        eprintln!("miop: no data partition on the stick, so nothing is saved");
        return in_memory(DataState::NoRoom);
    };
    let root = mount.join("miop");
    let ids = read_hardware_ids();
    let machine = machine_id(&ids);
    let opened = (|| -> anyhow::Result<(FileStore, FileStore)> {
        let salt = load_or_create_salt(&root.join("install-salt"))?;
        start_fresh(&root, &["machines", "credentials", "stick", "profiles"])?;
        stick.id = Some(salt.to_vec());
        if machine.is_none() {
            eprintln!(
                "miop: this machine has no usable hardware ID, so its data is not bound to it"
            );
        }
        let keys = derive(machine.as_ref(), &salt);
        let machines = root.join("machines");
        let dir = machines.join(&keys.dir_name);
        let legacy = legacy_machine_id(&ids).and_then(|legacy| {
            let old = derive(Some(&legacy), &salt);
            let old_dir = machines.join(&old.dir_name);
            (old_dir != dir && old_dir.is_dir()).then_some((old_dir, old))
        });
        let machine_store = match legacy {
            Some((old_dir, old)) if !dir.exists() => match rekey(&old_dir, &old, &dir, &keys) {
                Ok(()) => {
                    eprintln!("miop: moved this machine's data to its new folder");
                    FileStore::open(&dir, &keys)?
                }
                Err(e) => {
                    eprintln!(
                        "miop: cannot move this machine's data, so it stays as it was: {e:#}"
                    );
                    FileStore::open(&old_dir, &old)?
                }
            },
            _ => FileStore::open(&dir, &keys)?,
        };
        let stick_store = FileStore::open(&root.join("stick"), &stick_keys(&salt))?;
        stick_store.share_with(CommonCache::new(&root.join(SHARED_DATA), &salt));
        Ok((stick_store, machine_store))
    })();
    match opened {
        Ok((stick_store, machine_store)) => {
            drop_legacy_data(mount);
            machine_store.set_on_detach(miop_ui::refresh);
            let split = SplitStore::new(Arc::new(stick_store), Arc::new(machine_store));
            let profiles = Profiles::new(&root.join("profiles"));
            profiles.tidy();
            (
                Arc::new(split),
                DataState::Stick,
                Some(stick),
                machine.is_none(),
                Some(profiles),
            )
        }
        Err(e) if !stick.is_present() => {
            eprintln!("miop: the stick is gone, so nothing is saved: {e:#}");
            stick.cleanup();
            in_memory(DataState::Removed)
        }
        Err(e) => {
            eprintln!("miop: cannot open the saved data on the stick: {e:#}");
            in_memory(DataState::Failed)
        }
    }
}

fn open_folder_store(dir: &Path) -> Opened {
    let opened = (|| -> anyhow::Result<(FileStore, FileStore)> {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        start_fresh(
            dir,
            &["store.json", "cache", "stick", "machine", "profiles"],
        )?;
        Ok((
            FileStore::open_plain(&dir.join("stick"))?,
            FileStore::open_plain(&dir.join("machine"))?,
        ))
    })();
    match opened {
        Ok((stick, machine)) => {
            machine.set_on_detach(miop_ui::refresh);
            let profiles = Profiles::new(&dir.join("profiles"));
            profiles.tidy();
            (
                Arc::new(SplitStore::new(Arc::new(stick), Arc::new(machine))),
                DataState::Desktop,
                None,
                false,
                Some(profiles),
            )
        }
        Err(e) => {
            eprintln!("miop: cannot open the store in {}: {e:#}", dir.display());
            in_memory(DataState::Desktop)
        }
    }
}

fn open_store(args: &args::Args) -> Opened {
    if args.data.is_none()
        && let Some(mount) = std::env::var_os("MIOP_STICK").map(PathBuf::from)
    {
        return open_stick_store(&mount);
    }
    open_folder_store(&args::data_dir(args.data.clone()))
}

#[cfg(unix)]
static STOP_PIPE: [std::sync::atomic::AtomicI32; 2] =
    [const { std::sync::atomic::AtomicI32::new(-1) }; 2];

#[cfg(unix)]
extern "C" fn stop_arrived(_: libc::c_int) {
    let fd = STOP_PIPE[1].load(Ordering::Relaxed);
    unsafe { libc::write(fd, b"t".as_ptr().cast(), 1) };
}

#[cfg(unix)]
fn catch_stop_signals() {
    let mut fds = [-1; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return;
    }
    // Only the write end is non-blocking (used inside the signal handler);
    // the read end must stay blocking so flush_on_stop() waits for a signal.
    unsafe {
        let flags = libc::fcntl(fds[1], libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fds[1], libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
    STOP_PIPE[0].store(fds[0], Ordering::Relaxed);
    STOP_PIPE[1].store(fds[1], Ordering::Relaxed);
    let handler: extern "C" fn(libc::c_int) = stop_arrived;
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        unsafe { libc::signal(signal, handler as libc::sighandler_t) };
    }
}

#[cfg(unix)]
fn flush_on_stop(store: Arc<dyn Store>) {
    let fd = STOP_PIPE[0].load(Ordering::Relaxed);
    if fd < 0 {
        return;
    }
    std::thread::spawn(move || {
        let mut byte = 0u8;
        while unsafe { libc::read(fd, (&raw mut byte).cast(), 1) } < 0
            && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted
        {}
        let _ = store.flush();
        miop_sources::drives::close_all();
        std::process::exit(128 + libc::SIGTERM);
    });
}

#[cfg(unix)]
fn keep_inherited_fds_from_children() {
    let Ok(entries) = std::fs::read_dir("/proc/self/fd") else {
        return;
    };
    let fds: Vec<i32> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .filter(|fd| *fd > 2)
        .collect();
    for fd in fds {
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFD);
            if flags >= 0 {
                libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn name_process(name: &std::ffi::CStr) {
    unsafe {
        libc::prctl(libc::PR_SET_NAME, name.as_ptr());
    }
}

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(target_os = "linux")]
    if raw.first().map(String::as_str) == Some("--helper") {
        name_process(c"miop-helper");
        return helper::run();
    }
    #[cfg(unix)]
    keep_inherited_fds_from_children();
    if raw.first().map(String::as_str) == Some(miop_sources::remote::mount::MODE) {
        #[cfg(target_os = "linux")]
        name_process(c"miop-share");
        return miop_sources::remote::mount::serve();
    }
    if raw.first().map(String::as_str) == Some("update") {
        return update::run(&raw[1..]);
    }
    #[cfg(unix)]
    catch_stop_signals();
    let args = args::parse(raw);
    let (split, data, stick, unbound, profiles) = open_store(&args);
    let store: Arc<dyn Store> = split.clone();
    #[cfg(unix)]
    flush_on_stop(store.clone());
    let exit_store = store.clone();
    for folder in &args.add_folders {
        if let Err(e) = store.add_folder(folder.clone()) {
            eprintln!("miop: cannot add {}: {e:#}", folder.display());
        }
    }
    let player_config = PlayerConfig {
        hwdec: args
            .hwdec
            .clone()
            .unwrap_or_else(|| PlayerConfig::default().hwdec),
        mute: args.mute,
        loop_file: args.looping || args.selftest,
        video_sync: args
            .video_sync
            .clone()
            .unwrap_or_else(|| PlayerConfig::default().video_sync),
    };
    let deps = Deps {
        store,
        player_config,
        open: if args.selftest {
            None
        } else {
            args.input.clone()
        },
        show_stats: args.stats,
        esc_quits: args.esc_quits,
        ignore_input: args.selftest,
        video_sync_fixed: args.video_sync.is_some(),
        stick,
        data,
        unbound,
        split,
        profiles,
    };
    let selftest_input = args.selftest.then(|| args.input.clone()).flatten();
    let ran = miop_ui::run(deps, |remote| {
        if args.selftest {
            let args = args.clone();
            std::thread::spawn(move || selftest::run(args, remote, selftest_input));
        }
    });
    let _ = exit_store.flush();
    miop_sources::drives::close_all();
    if let Err(e) = ran {
        eprintln!("miop: exiting: {e:#}");
        return ExitCode::FAILURE;
    }
    ExitCode::from(selftest::EXIT_CODE.load(Ordering::SeqCst) as u8)
}
