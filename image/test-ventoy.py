#!/usr/bin/env python3
"""Boot the disk image from a Ventoy stick in QEMU (UEFI), through Ventoy itself, and check that Miop runs from RAM and
saves to a data file it makes on the stick without asking.

    python3 image/test-ventoy.py /var/tmp/miop-build/out/miop-0.0.0-test.img

The stick is laid out the way Ventoy2Disk.sh does it (MBR mode: Ventoy's boot code, its data partition, its 32 MiB
VTOYEFI partition), with no root and no mounting: the data partition is FAT32 written with mtools. A stick made by
Ventoy's own installer is usually exFAT.
"""
import hashlib
import importlib.util
import json
import os
import re
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request

from qemu_common import cpu_budget, pick_accel

HERE = os.path.dirname(os.path.abspath(__file__))
WORK = os.environ.get("WORK", "/var/tmp/miop-build")
DEFAULT_IMAGE = f"{WORK}/out/miop-{os.environ.get('VERSION', '0.0.0')}-test.img"
OVMF_DIR = "/usr/share/OVMF"

VENTOY_VERSION = "1.1.19"
VENTOY_SHA256 = "7eaa775fc5ecaef75ee81b5f0e98c976560db8e1d4032190ea8d70144da1e4a9"
VENTOY_URL = f"https://github.com/ventoy/Ventoy/releases/download/v{VENTOY_VERSION}/ventoy-{VENTOY_VERSION}-linux.tar.gz"
VENTOY_SECTORS = 65536

DISK_MIB = 3072
IMAGE_NAME = "miop.img"
DATA_PATH = "/ventoy/miop-data.dat"
DATA_MIB = 64
MACHINES = "/run/miop/stick/miop/machines"
STORE_EXISTS = f"find {MACHINES} -name store.bin -type f -size +0c -print -quit 2>/dev/null | grep -q ."

spec = importlib.util.spec_from_file_location("vm_shell", os.path.join(HERE, "vm-shell.py"))
vm_shell = importlib.util.module_from_spec(spec)
spec.loader.exec_module(vm_shell)


def ventoy_release():
    """Ventoy's Linux release, downloaded once and checked against its pinned SHA-256."""
    cache = os.path.join(WORK, f"ventoy-{VENTOY_VERSION}")
    tree = os.path.join(cache, f"ventoy-{VENTOY_VERSION}")
    if os.path.isfile(os.path.join(tree, "ventoy", "ventoy.disk.img.xz")):
        return tree
    os.makedirs(cache, exist_ok=True)
    archive = os.path.join(cache, os.path.basename(VENTOY_URL))
    if not os.path.isfile(archive):
        with urllib.request.urlopen(VENTOY_URL, timeout=120) as r, open(archive + ".part", "wb") as f:
            shutil.copyfileobj(r, f)
        os.replace(archive + ".part", archive)
    digest = hashlib.sha256(open(archive, "rb").read()).hexdigest()
    if digest != VENTOY_SHA256:
        os.remove(archive)
        raise SystemExit(f"Ventoy {VENTOY_VERSION}: checksum mismatch ({digest})")
    with tarfile.open(archive) as t:
        names = ["boot/boot.img", "boot/core.img.xz", "ventoy/ventoy.disk.img.xz"]
        for name in names:
            t.extract(f"./ventoy-{VENTOY_VERSION}/{name}", cache, filter="data")
    return tree


def xz(path):
    return subprocess.run(["xz", "-dc", path], capture_output=True, check=True).stdout


VENTOY_JSON = json.dumps({
    "control": [
        {"VTOY_MENU_TIMEOUT": "1"},
        {"VTOY_DEFAULT_IMAGE": f"/{IMAGE_NAME}"},
        {"VTOY_SECONDARY_BOOT_MENU": "0"},
    ],
})


def player_image(image, tmp):
    """The test image, starting the app like a release does (but with the serial shell) instead of the self-test."""
    copy = os.path.join(tmp, IMAGE_NAME)
    subprocess.run(["cp", "--sparse=always", image, copy], check=True)
    cfg = os.path.join(tmp, "grub.cfg")
    vm_shell.esp_file(copy, "EFI/debian/grub.cfg", cfg)
    text = open(cfg).read()
    changed = text.replace(" miop.test=poweroff", "").replace("miop.player=test", "miop.player=prod")
    # Service messages would land in the middle of the output of the commands run over the serial shell.
    changed = changed.replace(" systemd.journald.forward_to_console=1", "")
    if changed == text:
        raise SystemExit("the image's grub.cfg has no player test entry: is this the test image?")
    with open(cfg, "w") as f:
        f.write(changed)
    subprocess.run(["mcopy", "-o", "-i", f"{copy}@@1M", cfg, "::EFI/debian/grub.cfg"], check=True)
    return copy


def make_stick(image, tmp):
    """A Ventoy stick with the image copied onto it. ventoy.json only answers Ventoy's menus for the test."""
    ventoy = ventoy_release()
    disk = os.path.join(tmp, "ventoy.img")
    sectors = DISK_MIB * 2048
    p1_start, p1_end = 2048, sectors - VENTOY_SECTORS - 1
    p2_start = p1_end + 1
    p1_end -= p2_start % 8
    p2_start = p1_end + 1
    with open(disk, "wb") as f:
        f.truncate(sectors * 512)
    layout = f"label: dos\nstart={p1_start}, size={p1_end - p1_start + 1}, type=c, bootable\nstart={p2_start}, size={VENTOY_SECTORS}, type=ef\n"
    subprocess.run(["sfdisk", "--quiet", disk], input=layout, text=True, check=True)
    with open(disk, "r+b") as f:
        f.write(open(os.path.join(ventoy, "boot", "boot.img"), "rb").read()[:446])
        f.seek(512)
        f.write(xz(os.path.join(ventoy, "boot", "core.img.xz"))[: 2047 * 512])
        f.seek(p2_start * 512)
        f.write(xz(os.path.join(ventoy, "ventoy", "ventoy.disk.img.xz"))[: VENTOY_SECTORS * 512])
        f.seek(384)
        f.write(os.urandom(16))
        f.seek(440)
        f.write(os.urandom(4))

    part = os.path.join(tmp, "part1.img")
    with open(part, "wb") as f:
        f.truncate((p1_end - p1_start + 1) * 512)
    subprocess.run(["mkfs.vfat", "-F", "32", "-n", "VENTOY", part], check=True, stdout=subprocess.DEVNULL)
    conf = os.path.join(tmp, "ventoy.json")
    with open(conf, "w") as f:
        f.write(VENTOY_JSON)
    subprocess.run(["mmd", "-i", part, "::ventoy"], check=True)
    subprocess.run(["mcopy", "-i", part, image, f"::{IMAGE_NAME}"], check=True)
    subprocess.run(["mcopy", "-i", part, conf, "::ventoy/ventoy.json"], check=True)
    subprocess.run(["dd", f"if={part}", f"of={disk}", "bs=1M", f"seek={p1_start * 512 >> 20}",
                    "conv=notrunc,sparse", "status=none"], check=True)
    os.remove(part)
    return disk, p1_start


class Files:
    """The files on the stick's data partition, while no VM runs."""

    def __init__(self, disk, start, tmp):
        self.at = ["-i", f"{disk}@@{start * 512}"]
        self.tmp = tmp

    def names(self):
        out = subprocess.run(["mdir", *self.at, "-b", "::ventoy"], capture_output=True, text=True, check=True).stdout
        return sorted(line.rsplit("/", 1)[-1] for line in out.split())

    def digest(self, name):
        p = subprocess.Popen(["mcopy", *self.at, f"::{name}", "-"], stdout=subprocess.PIPE)
        digest = hashlib.file_digest(p.stdout, "sha256").hexdigest()
        return digest if p.wait() == 0 else None

    def put(self, name, size):
        local = os.path.join(self.tmp, "put")
        with open(local, "wb") as f:
            f.write(b"not a file system")
            f.truncate(size)
        subprocess.run(["mcopy", "-o", *self.at, local, f"::{name}"], check=True)
        os.remove(local)

    def delete(self, name):
        subprocess.run(["mdel", *self.at, f"::{name}"], check=True)

    def free(self):
        out = subprocess.run(["mdir", *self.at, "::"], capture_output=True, text=True, check=True).stdout
        return int(re.sub(r"\D", "", re.search(r"([\d ]+) bytes free", out).group(1)))


def table(disk):
    return subprocess.run(["sfdisk", "-d", disk], capture_output=True, text=True, check=True).stdout


def boot(disk, tmp, name, commands, memory="3G", timeout=300):
    """Boot the stick, wait for the serial root shell, run the commands and power off; returns their output."""
    vars_copy = os.path.join(tmp, f"{name}.vars.fd")
    shutil.copy(f"{OVMF_DIR}/OVMF_VARS_4M.fd", vars_copy)
    sock = os.path.join(tmp, f"{name}.sock")
    log = os.path.join(tmp, f"{name}.log")
    accel = pick_accel("test")
    qemu = subprocess.Popen([
        "qemu-system-x86_64", "-machine", f"q35,accel={accel}",
        "-cpu", "host" if accel == "kvm" else "max", "-smp", str(cpu_budget()), "-m", memory,
        "-drive", f"if=pflash,format=raw,unit=0,file={OVMF_DIR}/OVMF_CODE_4M.fd,readonly=on",
        "-drive", f"if=pflash,format=raw,unit=1,file={vars_copy}",
        "-device", "qemu-xhci,id=xhci",
        "-drive", f"if=none,id=stick,format=raw,file={disk}",
        "-device", "usb-storage,bus=xhci.0,drive=stick,id=stickdev,bootindex=0",
        "-chardev", f"socket,id=ser,path={sock},server=on,wait=off", "-serial", "chardev:ser",
        "-nic", "none", "-display", "none", "-device", "virtio-gpu-pci,xres=1920,yres=1080",
        "-audiodev", "none,id=snd0", "-device", "intel-hda", "-device", "hda-duplex,audiodev=snd0",
    ], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    out = {}
    try:
        for _ in range(100):
            if os.path.exists(sock):
                break
            time.sleep(0.1)
        serial = vm_shell.Serial(sock, log)
        if serial.wait_for(rb"root@miop[^\n]*# ", timeout) is None:
            out["boot"] = None
        else:
            serial.run("stty -echo; dmesg -n 1", 10)
            for key, command in commands:
                rc, text = serial.run(command, 120)
                out[key] = text if rc is not None else None
            serial.sock.sendall(b"systemctl poweroff\n")
            # Keep reading: the VM blocks on a full serial port and would never finish shutting down.
            deadline = time.time() + 90
            while qemu.poll() is None and time.time() < deadline:
                serial.pump()
    except OSError:
        pass
    finally:
        try:
            out["off"] = qemu.wait(5) == 0
        except subprocess.TimeoutExpired:
            out["off"] = False
        if qemu.poll() is None:
            qemu.kill()
            qemu.wait()
    out["log"] = vm_shell.ANSI.sub(b"", open(log, "rb").read()).decode(errors="replace") if os.path.exists(log) else ""
    return out


SHOW_DATA = "journalctl -b -u miop-data --no-pager -o cat | grep 'MIOP: DATA'"
DATA_SOURCE = "findmnt -rn -o SOURCE /run/miop/stick || echo NOT_MOUNTED"
IMAGE_IN_USE = f"losetup -ln -O BACK-FILE | grep -cF '/{IMAGE_NAME}' || true"
SALT = "sha256sum /run/miop/stick/miop/install-salt | cut -c1-16"
MODE = "cat /run/miop/boot-mode /run/miop/boot-why 2>/dev/null"
APP_UP = "timeout 90 sh -c 'until pgrep -x miop >/dev/null; do sleep 0.5; done' && echo APP_UP"


def main():
    sys.stdout.reconfigure(line_buffering=True)
    image = sys.argv[1] if len(sys.argv) > 1 else DEFAULT_IMAGE
    if not os.path.isfile(image):
        print(f"[ventoy] no image at {image}: build with image/build.sh --with-test-image")
        return 1
    tmp = tempfile.mkdtemp(prefix="miop-ventoy-", dir=WORK if os.path.isdir(WORK) else None)
    failures, boots = [], {}

    def check(name, ok, detail=""):
        print(f"[ventoy] {'PASS' if ok else 'FAIL'}  {name} {detail}".rstrip())
        if not ok:
            failures.append(name)

    def run(name, commands, **kw):
        boots[name] = boot(disk, tmp, name, commands, **kw)
        return lambda key: boots[name].get(key) or ""

    copy = player_image(image, tmp)
    disk, start = make_stick(copy, tmp)
    os.remove(copy)
    files = Files(disk, start, tmp)
    before, image_before = table(disk), files.digest(IMAGE_NAME)
    print(f"[ventoy] Ventoy {VENTOY_VERSION} stick with {os.path.basename(image)} as /{IMAGE_NAME}; logs in {tmp}")

    first = run("first", [
        ("mode", MODE),
        ("info", "cat /run/miop/ventoy"),
        ("in_use", IMAGE_IN_USE),
        ("source", DATA_SOURCE),
        ("size", f"stat -c %s /run/miop/ventoy-host{DATA_PATH}"),
        ("store", f"timeout 90 sh -c 'until {STORE_EXISTS}; do sleep 0.5; done' && sync && echo STORE_SAVED"),
        ("salt", SALT),
        ("data", SHOW_DATA),
    ])
    check("Ventoy starts Miop from the image", f"IMG_PATH=/{IMAGE_NAME}" in first("info"), repr(first("info")))
    check("the system runs from RAM", first("mode") == "ram", repr(first("mode")))
    check("the image is released after the copy", first("in_use") == "0", repr(first("in_use")))
    check("the data file is made without asking", f"creating {DATA_PATH}" in first("data"), repr(first("data")))
    check("and mounted as the stick's data", re.fullmatch(r"/dev/loop\d+", first("source")) is not None,
          repr(first("source")))
    check(f"it is {DATA_MIB} MiB", first("size") == str(DATA_MIB << 20), repr(first("size")))
    check("the app saves to it", "STORE_SAVED" in first("store"))
    check("the stick's partition table is untouched", table(disk) == before)
    check("the image on the stick is untouched", files.digest(IMAGE_NAME) == image_before)
    check("nothing else is left on the stick", files.names() == ["miop-data.dat", "ventoy.json"], repr(files.names()))

    second = run("second", [("store", f"{STORE_EXISTS} && echo STORE_KEPT"), ("salt", SALT), ("data", SHOW_DATA)])
    check("the saved data survives a reboot", "STORE_KEPT" in second("store"))
    check("it is the same data", first("salt") != "" and second("salt") == first("salt"),
          f"{first('salt')!r} {second('salt')!r}")
    check("the file is not made again", "mounted" in second("data") and "creating" not in second("data"))

    files.put(DATA_PATH, DATA_MIB << 20)
    damaged = files.digest(DATA_PATH)
    third = run("damaged", [("source", DATA_SOURCE), ("data", SHOW_DATA), ("app", APP_UP)])
    check("a damaged data file is not used", third("source") == "NOT_MOUNTED", repr(third("data")))
    check("and left as it is", files.digest(DATA_PATH) == damaged)
    check("Miop still starts", "APP_UP" in third("app"))

    files.delete(DATA_PATH)
    files.put(DATA_PATH + ".new", 1 << 20)
    fourth = run("cut-short", [("source", DATA_SOURCE), ("data", SHOW_DATA)])
    check("a first start cut short is made up for", fourth("source").startswith("/dev/loop"), repr(fourth("data")))
    check("with no half-made file left", files.names() == ["miop-data.dat", "ventoy.json"], repr(files.names()))

    files.delete(DATA_PATH)
    root_mib = int(re.search(r"root image is (\d+) MiB", first("log")).group(1))
    fifth = run("low-ram", [
        ("mode", MODE),
        ("data", SHOW_DATA),
        ("app", "timeout 90 sh -c \"until grep -q 'running from the Ventoy stick' /run/miop/player.log; do sleep 0.5; done\" && echo APP_TOLD"),
    ], memory=f"{root_mib + 450}M")
    check("short of RAM, it runs from the stick", fifth("mode").split() == ["usb", "memory"], repr(fifth("mode")))
    check("the app knows it is not saving", "APP_TOLD" in fifth("app"), repr(fifth("data")))
    check("and the stick is not written to", files.names() == ["ventoy.json"], repr(files.names()))

    files.put("/filler", files.free() - (20 << 20))
    sixth = run("full", [("source", DATA_SOURCE), ("data", SHOW_DATA), ("app", APP_UP)])
    check("a full stick gets no data file", "no room" in sixth("data") and files.names() == ["ventoy.json"],
          repr(sixth("data")))
    check("Miop still starts on a full stick", "APP_UP" in sixth("app"))

    stuck = [name for name, result in boots.items() if not result["off"]]
    check("every start shuts down cleanly", not stuck, repr(stuck) if stuck else "")

    if failures:
        for name, result in boots.items():
            print(f"----- {name} boot -----\n{result.get('log', '')[-2500:]}")
        print("[ventoy] logs kept in", tmp)
    else:
        shutil.rmtree(tmp, ignore_errors=True)
    print("[ventoy] RESULT:", "PASS" if not failures else "FAIL (" + ", ".join(failures) + ")")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
