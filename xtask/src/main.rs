use std::env;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::{Command, ExitCode};

mod assets;
mod dev;
mod feed;
mod flash;
mod flasher;
mod push;
mod release;
mod setup;
mod slint_fork;

const VERSION: &str = "0.0.0";
const BUILD_DIR: &str = "/var/tmp/miop-build/out";
const BBB_MAGNET: &str = "magnet:?xt=urn:btih:dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c&dn=Big+Buck+Bunny&tr=udp%3A%2F%2Ftracker.opentrackr.org%3A1337&tr=udp%3A%2F%2Fexplodie.org%3A6969";

struct Task {
    name: &'static str,
    help: &'static str,
    run: fn(&[String]) -> Result<(), String>,
}

const TASKS: &[Task] = &[
    Task {
        name: "release",
        help: "Prepare a stable, beta or RC release. Run cargo x release --help for version choices and dry runs.",
        run: release::run,
    },
    Task {
        name: "image",
        help: "Build the OS image -> dist/miop-<version>.img (flash this with Rufus). Reuses cage and the Debian tree when their inputs are unchanged; --full rebuilds them",
        run: image,
    },
    Task {
        name: "image-test",
        help: "Build the image (fast compression, about 11% larger) and boot it in QEMU with KVM: USB stick pulled, corrupt-image checks, A/B trial boot and fallback (Secure Boot up to the kernel), in parallel, and developer mode driven through cargo x dev",
        run: image_test,
    },
    Task {
        name: "push",
        help: "Update a paired machine from dist/update (built by `cargo x image`) over developer mode; it asks to confirm a code unless Remote control is on. Args: [host or IP[:port]] [--bundle DIR] [--advertise HOST the machine reaches this PC at]",
        run: push::run,
    },
    Task {
        name: "feed",
        help: "Serve dist/update as a GitHub-style release feed for Settings > Updates > Update feed (developer mode). Args: [--bundle DIR] [--version X, default the bundle's] [--port N, default 8090]",
        run: feed::run,
    },
    Task {
        name: "dev",
        help: "Developer mode on a paired machine over the network: pair, ping, logs [-f]. Args: [--host HOST] <command>, see `cargo x dev help`",
        run: dev::run,
    },
    Task {
        name: "flash",
        help: "Write dist/miop-<version>.img to a USB stick, keeping its other partitions (such as the saved data). Asks for administrator rights (UAC). Args: [--disk N] [--image FILE] [--yes]",
        run: flash::run,
    },
    Task {
        name: "flasher",
        help: "Build Miop Flasher into dist/: on Windows the .exe plus the Linux binary in WSL (Ubuntu-22.04 when present, for glibc 2.35), on Linux and macOS the native binary. Args: [--distro NAME] [--no-linux]",
        run: flasher::run_task,
    },
    Task {
        name: "vm",
        help: "Boot the test image in QEMU and run shell commands on it, with image/mkosi.extra changes applied without a rebuild. Args: see image/vm-shell.py --help",
        run: vm,
    },
    Task {
        name: "test-cage",
        help: "Run the app self-test on Wayland under the cage fork (headless, software GL, in Debian). Needs cargo x image first",
        run: test_cage,
    },
    Task {
        name: "cage",
        help: "Build and unit-test the cage fork (in Debian)",
        run: cage,
    },
    Task {
        name: "slint",
        help: "Rebuild vendor/i-slint-core from the pinned crate and slint-fork/patches",
        run: slint_fork::run_task,
    },
    Task {
        name: "app",
        help: "Run the app. Args are passed to miop, e.g. a FILE or --add-folder DIR (default: the Home screen)",
        run: app,
    },
    Task {
        name: "test-video",
        help: "App self-test: idle CPU, repaints and draw rate on a clip. Args: [FILE]",
        run: test_video,
    },
    Task {
        name: "torrent",
        help: "Stream a torrent into RAM and print a local URL. Args: [MAGNET|FILE.torrent] [options]",
        run: torrent,
    },
    Task {
        name: "test-torrent",
        help: "Torrent RAM-streaming end-to-end test",
        run: test_torrent,
    },
    Task {
        name: "ext-test",
        help: "Load a torrent-source repository and print the ranked releases for an episode. Args: <index.json link> <anilist id> <episode> [--resolution 1080] [--movie] [--batch]",
        run: ext_test,
    },
    Task {
        name: "test",
        help: "All Rust tests",
        run: test,
    },
    Task {
        name: "icons",
        help: "Copy the Lucide icons listed in crates/ui-view/icons.txt into the UI and generate icons.slint",
        run: assets::icons,
    },
    Task {
        name: "i18n",
        help: "Extract the UI strings into crates/ui-view/i18n/miop.pot",
        run: assets::i18n,
    },
    Task {
        name: "setup",
        help: "Install what the build needs: the WSL distro (Windows) or system packages (Linux/macOS), libmpv and the test clip",
        run: setup::setup,
    },
    Task {
        name: "mockup-assets",
        help: "Fetch the mockup assets (Inter, Lucide, poster art) into .local/mockup-assets",
        run: setup::mockup_assets,
    },
    Task {
        name: "all",
        help: "test + test-video + image-test",
        run: all,
    },
];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let Some(name) = args.first() else {
        print_help();
        return ExitCode::SUCCESS;
    };
    let Some(task) = TASKS.iter().find(|t| t.name == name) else {
        eprintln!("unknown task '{name}'\n");
        print_help();
        return ExitCode::FAILURE;
    };
    let code = match (task.run)(&args[1..]) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\nxtask {name} failed: {e}");
            ExitCode::FAILURE
        }
    };
    if args.iter().any(|a| a == miop_flash::elevate::RELAUNCHED) {
        miop_flash::elevate::wait_for_enter();
    }
    code
}

fn print_help() {
    println!("Usage: cargo x <task> [args]\n\nTasks:");
    for t in TASKS {
        println!("  {:<13} {}", t.name, t.help);
    }
}

fn image(args: &[String]) -> Result<(), String> {
    setup::ensure_build_host()?;
    host_app()?;
    linux_root(&format!(
        "{} VERSION={VERSION} bash image/build.sh {}",
        app_env(),
        args.join(" ")
    ))?;
    publish_image()
}

fn release_env_prefix() -> String {
    RELEASE_PROFILE_ENV
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) const RELEASE_PROFILE_ENV: &[(&str, &str)] = &[
    ("CARGO_INCREMENTAL", "0"),
    ("CARGO_PROFILE_RELEASE_STRIP", "symbols"),
    ("CARGO_PROFILE_RELEASE_PACKAGE_MIOP_UI_VIEW_OPT_LEVEL", "s"),
    (
        "CARGO_PROFILE_RELEASE_PACKAGE_MIOP_UI_VIEW_CODEGEN_UNITS",
        "1",
    ),
];

fn image_test(_: &[String]) -> Result<(), String> {
    setup::ensure_build_host()?;
    host_app()?;
    let env_prefix = release_env_prefix();
    linux_root(&format!(
        "{env_prefix} {} VERSION={VERSION} bash image/build.sh --fast --with-test-image",
        app_env()
    ))?;
    linux_root(&format!(
        "test -f {BUILD_DIR}/miop-{VERSION}.img && \
         for f in manifest.json vmlinuz initrd.img root.img root.chunks; do \
           test -f {BUILD_DIR}/update/$f || {{ echo \"missing release artifact: update/$f\" >&2; exit 1; }}; \
         done"
    ))?;
    load_kvm()?;
    linux_root(&format!(
        "python3 image/test-data.py {BUILD_DIR}/miop-{VERSION}-test.img > /tmp/miop-test-data.log 2>&1 & data_pid=$!; \
         rc=0; python3 image/test-boot.py {BUILD_DIR}/miop-{VERSION}-test.img --suite || rc=$?; \
         wait $data_pid || rc=$?; cat /tmp/miop-test-data.log; \
         python3 image/test-update.py {BUILD_DIR}/miop-{VERSION}-test.img --jobs 2 || rc=$?; \
         python3 image/test-dev.py {BUILD_DIR}/miop-{VERSION}-test.img || rc=$?; \
         python3 image/test-ventoy.py {BUILD_DIR}/miop-{VERSION}-test.img || rc=$?; exit $rc"
    ))
}

pub(crate) fn linux_release_tests() -> Result<(), String> {
    setup::ensure_build_host()?;
    let env_prefix = release_env_prefix();
    linux_root(&format!(
        "PATH=\"$HOME/.cargo/bin:$PATH\" \
         CARGO_TARGET_DIR=\"${{MIOP_TARGET_DIR:-/var/tmp/miop-build/target}}\" \
         {env_prefix} \
         cargo test --workspace --exclude miop-preview --lib --bins --tests --release --locked"
    ))
}

fn vm(args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "--gtk") && setup::uses_container() {
        return vm_on_host(args);
    }
    setup::ensure_build_host()?;
    if args.iter().any(|a| a == "--app") {
        host_app()?;
    }
    load_kvm()?;
    let seed = if args.iter().any(|a| a == "--dev") {
        format!("MIOP_DEV_SEED={}", dev::vm_seed()?)
    } else {
        String::new()
    };
    linux_root(&format!(
        "{} {seed} python3 image/vm-shell.py {}",
        app_env(),
        sh_quote(args)
    ))
}

/// `cargo x vm --gtk` where the image tasks run in a container: the app is still built in the
/// container, so it runs on the image's Debian, but QEMU runs on this machine so it can open a window.
fn vm_on_host(args: &[String]) -> Result<(), String> {
    let on_path = |name: &str| {
        env::var_os("PATH")
            .is_some_and(|paths| env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
    };
    for (tool, package) in [
        ("python3", "python"),
        ("qemu-system-x86_64", "qemu"),
        ("qemu-img", "qemu"),
        ("mcopy", "mtools"),
    ] {
        if !on_path(tool) {
            return Err(format!(
                "--gtk runs the VM on this machine and needs {tool}: install {package}"
            ));
        }
    }
    let rt =
        setup::container_runtime().ok_or("--gtk needs Docker or Podman for the build volume")?;
    let out = Command::new(&rt)
        .args([
            "volume",
            "inspect",
            "miop-build-cache",
            "--format",
            "{{.Mountpoint}}",
        ])
        .output()
        .map_err(|e| format!("cannot start {rt}: {e}"))?;
    if !out.status.success() {
        return Err(
            "no build volume yet: build the test image first (see cargo x image-test)".into(),
        );
    }
    let work = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    if !work.join("out").is_dir() {
        return Err(format!(
            "{} is missing or not readable from this user (it is with rootless Podman, not with root Docker)",
            work.join("out").display()
        ));
    }
    let mut cmd = Command::new("python3");
    cmd.arg("image/vm-shell.py")
        .args(args)
        .current_dir(root())
        .env("WORK", &work);
    if args.iter().any(|a| a == "--app") {
        linux_root(
            "PATH=\"$HOME/.cargo/bin:$PATH\" CARGO_TARGET_DIR=/var/tmp/miop-build/target \
             python3 image/cargo-build.py --release --manifest-path /work/Cargo.toml -p miop-os -p miop-devd",
        )?;
        cmd.env("MIOP_APP_BIN", work.join("target/release/miop"));
    }
    if args.iter().any(|a| a == "--dev") {
        cmd.env("MIOP_DEV_SEED", dev::vm_seed()?);
    }
    run(&mut cmd)
}

fn sh_quote(args: &[String]) -> String {
    args.iter()
        .map(|a| format!("'{}'", a.replace('\'', r"'\''")))
        .collect::<Vec<_>>()
        .join(" ")
}

fn load_kvm() -> Result<(), String> {
    linux_root("modprobe kvm_amd 2>/dev/null || modprobe kvm_intel 2>/dev/null || true")
}

fn test_cage(args: &[String]) -> Result<(), String> {
    linux_root(&format!(
        "{} bash image/test-cage.sh {}",
        app_env(),
        sh_quote(args)
    ))
}

fn cage(_: &[String]) -> Result<(), String> {
    linux("bash cage-fork/build.sh /tmp/miop-cage-out")
}

fn app(args: &[String]) -> Result<(), String> {
    let mut cmd = cargo(&["run", "--release", "-p", "miop-os", "--"]);
    cmd.args(args);
    with_libmpv(&mut cmd)?;
    if cfg!(target_os = "linux") {
        with_portal(&mut cmd)?;
    }
    run(&mut cmd)
}

/// Miop starts `miop-portal` by name to show the login page of a captive portal.
fn with_portal(cmd: &mut Command) -> Result<(), String> {
    let dest = root().join("target/portal");
    if let Err(e) = run(Command::new("sh")
        .arg(root().join("portal/build.sh"))
        .arg(&dest))
    {
        println!(
            "note: captive portal logins will not open, because miop-portal did not build ({e}); \
             it needs the webkitgtk-6.0 development files"
        );
        return Ok(());
    }
    let path = env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(dest.join("usr/bin")).chain(env::split_paths(&path));
    cmd.env("PATH", env::join_paths(dirs).map_err(|e| e.to_string())?);
    Ok(())
}

fn test_video(args: &[String]) -> Result<(), String> {
    let input = if args.is_empty() {
        vec![setup::ensure_test_clip()?.display().to_string()]
    } else {
        args.to_vec()
    };
    let data = env::temp_dir().join("miop-selftest");
    let mut cmd = cargo(&[
        "run",
        "--release",
        "-p",
        "miop-os",
        "--",
        "--selftest",
        "--mute",
        "--data",
    ]);
    cmd.arg(data).args(input);
    with_libmpv(&mut cmd)?;
    run(&mut cmd)
}

fn torrent(args: &[String]) -> Result<(), String> {
    let mut cmd = cargo(&[
        "run",
        "--release",
        "-p",
        "miop-torrent",
        "--example",
        "stream",
        "--",
    ]);
    if args.is_empty() {
        cmd.args(["--budget-mb", "96", "--keep-behind-mb", "16", BBB_MAGNET]);
    } else {
        cmd.args(args);
    }
    println!("Play the printed URL with: cargo x app <url>");
    run(&mut cmd)
}

fn test_torrent(_: &[String]) -> Result<(), String> {
    run(&mut cargo(&[
        "test",
        "-p",
        "miop-torrent",
        "--",
        "--nocapture",
    ]))
}

fn ext_test(args: &[String]) -> Result<(), String> {
    let mut cmd = cargo(&[
        "run",
        "-p",
        "miop-extensions",
        "--example",
        "ext_test",
        "--",
    ]);
    cmd.args(args);
    run(&mut cmd)
}

fn test(_: &[String]) -> Result<(), String> {
    run(&mut cargo(&["test", "--workspace"]))
}

fn all(_: &[String]) -> Result<(), String> {
    test(&[])?;
    test_video(&[])?;
    image_test(&[])
}

fn host_app() -> Result<(), String> {
    if cfg!(windows) || setup::uses_container() {
        return Ok(());
    }
    run(&mut cargo(&[
        "build",
        "--release",
        "-p",
        "miop-os",
        "-p",
        "miop-devd",
        "-p",
        "miop-update",
    ]))
}

fn app_env() -> String {
    if cfg!(windows) || setup::uses_container() {
        String::new()
    } else {
        let bin = std::env::var_os("MIOP_APP_BIN")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("CARGO_TARGET_DIR")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| root().join("target"))
                    .join("release/miop")
            });
        format!(
            "MIOP_APP_BIN={}",
            sh_quote(&[bin.to_string_lossy().into_owned()])
        )
    }
}

pub(crate) fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives in the repo")
        .to_path_buf()
}

fn cargo(args: &[&str]) -> Command {
    let mut c = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    c.args(args).current_dir(root());
    c
}

fn run(cmd: &mut Command) -> Result<(), String> {
    println!("$ {cmd:?}");
    let status = cmd
        .status()
        .map_err(|e| format!("cannot start {:?}: {e}", cmd.get_program()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("exit status {status}"))
    }
}

fn with_libmpv(cmd: &mut Command) -> Result<(), String> {
    if env::var_os("LIBMPV_PATH").is_some() {
        return Ok(());
    }
    if cfg!(windows) {
        cmd.env("LIBMPV_PATH", setup::ensure_libmpv()?);
    } else if let Some(path) = setup::ensure_host_libmpv()? {
        cmd.env("LIBMPV_PATH", path);
    }
    Ok(())
}

pub(crate) fn linux(script: &str) -> Result<(), String> {
    run_linux(script, false)
}

fn linux_root(script: &str) -> Result<(), String> {
    run_linux(script, true)
}

fn run_linux(script: &str, as_root: bool) -> Result<(), String> {
    if cfg!(windows) {
        setup::ensure_build_host()?;
        let distro = setup::distro();
        let win_root = root().display().to_string().replace('\\', "/");
        let out = Command::new("wsl")
            .args(["-d", &distro, "--", "wslpath", "-a", &win_root])
            .output()
            .map_err(|e| format!("cannot start wsl: {e}"))?;
        let wsl_root = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !out.status.success() || wsl_root.is_empty() {
            return Err(format!("WSL distro '{distro}' is not usable"));
        }
        run(Command::new("wsl").args([
            "-d",
            &distro,
            "--exec",
            "bash",
            "-c",
            &format!("set -e; cd '{wsl_root}'; {script}"),
        ]))
    } else if setup::uses_container() {
        let (rt, image) = setup::ensure_container_image()?;
        let mut cmd = Command::new(&rt);
        cmd.args(["run", "--rm", "--privileged", "--network=host"]);
        if std::io::stdin().is_terminal() {
            cmd.arg("-it");
        } else {
            cmd.arg("-i");
        }
        cmd.args(["-e", &format!("MIOP_BUILDER_IMAGE={image}")])
            .arg("-v")
            .arg(format!("{}:/work", root().display()))
            .args(["-v", "miop-build-cache:/var/tmp/miop-build"])
            .args(["-v", "miop-cargo-cache:/usr/local/cargo/registry"])
            .args(["-w", "/work"])
            .arg(&image)
            .args(["bash", "-c", &format!("set -e; {script}")]);
        run(&mut cmd)
    } else {
        setup::ensure_build_host()?;
        let body = format!("set -e; cd '{}'; {script}", root().display());
        if as_root {
            run(&mut setup::elevated(&body))
        } else {
            run(Command::new("bash").args(["-c", &body]))
        }
    }
}

fn publish_image() -> Result<(), String> {
    linux(&format!(
        "mkdir -p dist && cp {BUILD_DIR}/miop-{VERSION}.img dist/ && rm -rf dist/update && cp -r {BUILD_DIR}/update dist/"
    ))?;
    print_published();
    Ok(())
}

fn print_published() {
    let img = root().join("dist").join(format!("miop-{VERSION}.img"));
    println!(
        "\nDone: {}\nFlash it with `cargo x flash`, which keeps the saved data on the stick. Rufus in 'DD Image' mode also works, \
         but it rewrites the whole stick and deletes saved data.",
        img.display()
    );
}
