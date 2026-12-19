use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{root, run, setup};

const USAGE: &str = "usage: cargo x flasher [--distro NAME] [--no-linux] [--check]\n  \
    --distro NAME   on Windows, the WSL distro that builds the Linux binary (default: Ubuntu-22.04, else the build distro)\n  \
    --no-linux      on Windows, build only the .exe\n  \
    --check         run fmt, clippy (-D warnings), tests, size budget, and Linux link/glibc checks";
const GLIBC_DISTRO: &str = "Ubuntu-22.04";
const MAX_BYTES: u64 = 14_680_064;

struct Options {
    distro: Option<String>,
    linux: bool,
    check: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut opts = Options {
        distro: None,
        linux: true,
        check: false,
    };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--distro" => {
                opts.distro = Some(args.next().ok_or("--distro needs a value")?.clone());
            }
            "--no-linux" => opts.linux = false,
            "--check" => opts.check = true,
            other => return Err(format!("unknown argument '{other}'\n{USAGE}")),
        }
    }
    Ok(opts)
}

fn cargo_flasher(args: &[&str]) -> Command {
    let mut cmd = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(flasher_dir()).args(args);
    cmd
}

fn size_ok(path: &Path) -> Result<(), String> {
    let bytes = fs::metadata(path)
        .map_err(|e| format!("cannot stat {}: {e}", path.display()))?
        .len();
    println!("{}: {bytes} bytes (budget {MAX_BYTES})", path.display());
    if bytes > MAX_BYTES {
        return Err(format!(
            "{} is {bytes} bytes, over the {MAX_BYTES} byte budget",
            path.display()
        ));
    }
    Ok(())
}

fn check_linux_binary_script(binary: &str, check_glibc: bool) -> String {
    let glibc = if check_glibc {
        format!(
            "glibc=$(objdump -T \"{binary}\" | grep -o 'GLIBC_[0-9.]*' | sed 's/GLIBC_//' | sort -Vu | tail -1); \
             echo \"highest glibc symbol: $glibc\"; \
             if [ \"$(printf '%s\\n2.35\\n' \"$glibc\" | sort -V | tail -1)\" != \"2.35\" ]; then \
               echo \"the binary needs glibc $glibc, newer than 2.35\" >&2; exit 1; \
             fi; "
        )
    } else {
        String::new()
    };
    format!(
        "{glibc}\
         if ldd \"{binary}\" | grep -Ev 'linux-vdso|ld-linux|libc\\.so|libm\\.so|libgcc_s\\.so'; then \
           echo 'the binary links a library beyond libc, libm and libgcc_s' >&2; exit 1; \
         fi"
    )
}

pub fn run_task(args: &[String]) -> Result<(), String> {
    let opts = parse(args)?;
    if opts.check {
        run(&mut cargo_flasher(&["fmt", "--check"]))?;
        run(&mut cargo_flasher(&[
            "clippy",
            "--locked",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ]))?;
        run(&mut cargo_flasher(&["test", "--locked"]))?;
    }
    let dist = root().join("dist");
    fs::create_dir_all(&dist).map_err(|e| format!("cannot create {}: {e}", dist.display()))?;
    let mut built = Vec::new();
    if cfg!(windows) {
        let exe = native(&dist, None, "miop-flasher-windows-x86_64.exe")?;
        if opts.check {
            size_ok(&exe)?;
        }
        built.push(exe);
        if opts.linux {
            let linux_bin = wsl_linux(&dist, opts.distro, opts.check)?;
            if opts.check {
                size_ok(&linux_bin)?;
            }
            built.push(linux_bin);
        }
    } else if cfg!(target_os = "macos") {
        built.push(mac_universal(&dist, opts.check)?);
    } else {
        let name = format!("miop-flasher-linux-{}", env::consts::ARCH);
        let bin = native(&dist, None, &name)?;
        if opts.check {
            size_ok(&bin)?;
            let script = check_linux_binary_script(&bin.display().to_string(), false);
            run(Command::new("bash").args(["-c", &format!("set -e; {script}")]))?;
        }
        built.push(bin);
    }
    println!("\nDone:");
    for path in built {
        let size = fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        println!("  {} ({:.1} MB)", path.display(), size as f64 / 1e6);
    }
    Ok(())
}

fn flasher_dir() -> PathBuf {
    root().join("flasher")
}

fn target_dir() -> PathBuf {
    env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| flasher_dir().join("target"))
}

fn build(target: Option<&str>) -> Result<PathBuf, String> {
    let mut cmd = Command::new(env::var("CARGO").unwrap_or_else(|_| "cargo".into()));
    cmd.current_dir(flasher_dir())
        .args(["build", "--release", "--locked"]);
    if let Some(target) = target {
        cmd.args(["--target", target]);
    }
    run(&mut cmd)?;
    let mut out = target_dir();
    if let Some(target) = target {
        out.push(target);
    }
    out.push("release");
    out.push(format!("miop-flasher{}", env::consts::EXE_SUFFIX));
    Ok(out)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("cannot copy {} to {}: {e}", from.display(), to.display()))
}

fn native(dist: &Path, target: Option<&str>, name: &str) -> Result<PathBuf, String> {
    let binary = build(target)?;
    let out = dist.join(name);
    copy(&binary, &out)?;
    Ok(out)
}

fn mac_universal(dist: &Path, check: bool) -> Result<PathBuf, String> {
    const TARGETS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-apple-darwin"];
    run(Command::new("rustup").args(["target", "add"]).args(TARGETS))?;
    let slices = TARGETS
        .iter()
        .map(|t| build(Some(t)))
        .collect::<Result<Vec<_>, _>>()?;
    if check {
        for slice in &slices {
            size_ok(slice)?;
        }
    }
    let out = dist.join("miop-flasher-macos-universal");
    run(Command::new("lipo")
        .arg("-create")
        .arg("-output")
        .arg(&out)
        .args(&slices))?;
    Ok(out)
}

fn wsl_distros() -> Vec<String> {
    let Ok(out) = Command::new("wsl").args(["-l", "-q"]).output() else {
        return Vec::new();
    };
    let units: Vec<u16> = out
        .stdout
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    String::from_utf16_lossy(&units)
        .lines()
        .map(|l| l.trim().trim_matches('\0').to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

fn wsl_path(distro: &str, path: &Path) -> Result<String, String> {
    let win = path.display().to_string().replace('\\', "/");
    let out = Command::new("wsl")
        .args(["-d", distro, "--", "wslpath", "-a", &win])
        .output()
        .map_err(|e| format!("cannot start wsl: {e}"))?;
    let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || path.is_empty() {
        return Err(format!("WSL distro '{distro}' is not usable"));
    }
    Ok(path)
}

fn wsl_linux(dist: &Path, wanted: Option<String>, check: bool) -> Result<PathBuf, String> {
    let distro = match wanted {
        Some(name) => name,
        None if wsl_distros().iter().any(|d| d == GLIBC_DISTRO) => GLIBC_DISTRO.to_string(),
        None => {
            let fallback = setup::distro();
            println!(
                "note: WSL distro {GLIBC_DISTRO} is missing, so the Linux binary is built in {fallback} and needs that distro's glibc or newer; `wsl --install -d {GLIBC_DISTRO}` (with Rust inside) builds one that runs on glibc 2.35"
            );
            fallback
        }
    };
    let flasher = wsl_path(&distro, &flasher_dir())?;
    let dist_wsl = wsl_path(&distro, dist)?;
    let name = "miop-flasher-linux-x86_64";
    let extra_check = if check {
        format!(
            "; {}",
            check_linux_binary_script(
                "$CARGO_TARGET_DIR/release/miop-flasher",
                distro == GLIBC_DISTRO
            )
        )
    } else {
        String::new()
    };
    let script = format!(
        "set -e; [ -f \"$HOME/.cargo/env\" ] && . \"$HOME/.cargo/env\"; \
         command -v cargo > /dev/null || {{ echo 'Rust is not installed in this distro: curl https://sh.rustup.rs -sSf | sh' >&2; exit 1; }}; \
         export CARGO_TARGET_DIR=\"$HOME/.cache/miop-flasher-target\" CARGO_INCREMENTAL=0; \
         cd '{flasher}'; cargo build --release --locked{extra_check}; \
         cp \"$CARGO_TARGET_DIR/release/miop-flasher\" '{dist_wsl}/{name}'"
    );
    run(Command::new("wsl").args(["-d", &distro, "--exec", "bash", "-c", &script]))?;
    Ok(dist.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_parse() {
        let o = parse(&args(&["--distro", "Ubuntu", "--no-linux", "--check"])).unwrap();
        assert_eq!(o.distro.as_deref(), Some("Ubuntu"));
        assert!(!o.linux);
        assert!(o.check);
        assert!(parse(&args(&["--distro"])).is_err());
        assert!(parse(&args(&["--bogus"])).is_err());
    }
}
