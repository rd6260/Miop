#!/usr/bin/env python3
"""Boot the Ventoy ISO from a Ventoy stick in QEMU (UEFI) and check that Mio runs from RAM and saves to the
persistence file the user chose in Ventoy.

    python3 image/test-ventoy.py /var/tmp/mio-build/out/mio-ventoy-0.0.0-test.iso

The stick is laid out the way Ventoy2Disk.sh does it (MBR mode: Ventoy's boot code, its data partition, its 32 MiB
VTOYEFI partition), with no root and no mounting: the data partition is FAT32 written with mtools. A stick made by
Ventoy's own installer is usually exFAT; to Mio that makes no difference, since Ventoy hands over where the ISO and
the data file lie on the stick, whatever the file system.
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
WORK = os.environ.get("WORK", "/var/tmp/mio-build")
DEFAULT_ISO = f"{WORK}/out/mio-ventoy-{os.environ.get('VERSION', '0.0.0')}-test.iso"
OVMF_DIR = "/usr/share/OVMF"

VENTOY_VERSION = "1.1.19"
VENTOY_SHA256 = "7eaa775fc5ecaef75ee81b5f0e98c976560db8e1d4032190ea8d70144da1e4a9"
VENTOY_URL = f"https://github.com/ventoy/Ventoy/releases/download/v{VENTOY_VERSION}/ventoy-{VENTOY_VERSION}-linux.tar.gz"
VENTOY_SECTORS = 65536

DISK_MIB = 3072
DATA_MIB = 512
ISO_NAME = "mio-ventoy.iso"
DATA_PATH = "/mio/mio-data.dat"
MACHINES = "/run/mio/stick/mio/machines"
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


def ventoy_json(persistence):
    conf = {
        "control": [
            {"VTOY_MENU_TIMEOUT": "1"},
            {"VTOY_DEFAULT_IMAGE": f"/{ISO_NAME}"},
            {"VTOY_SECONDARY_BOOT_MENU": "0"},
        ],
    }
    if persistence:
        conf["persistence"] = [{"image": f"/{ISO_NAME}", "backend": DATA_PATH, "autosel": 1, "timeout": 1}]
    return json.dumps(conf, indent=2)


def make_stick(iso, tmp):
    """A Ventoy stick holding the ISO as /mio-ventoy.iso and an ext4 data file, as the setup guide has it."""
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
    data = os.path.join(tmp, "mio-data.dat")
    with open(data, "wb") as f:
        f.truncate(DATA_MIB << 20)
    subprocess.run(["mkfs.ext4", "-q", "-F", "-L", "casper-rw", data], check=True)
    conf = os.path.join(tmp, "ventoy.json")
    with open(conf, "w") as f:
        f.write(ventoy_json(True))
    mtools = ["-i", part]
    subprocess.run(["mmd", *mtools, "::ventoy", "::mio"], check=True)
    subprocess.run(["mcopy", *mtools, iso, f"::{ISO_NAME}"], check=True)
    subprocess.run(["mcopy", *mtools, data, f"::{DATA_PATH}"], check=True)
    subprocess.run(["mcopy", *mtools, conf, "::ventoy/ventoy.json"], check=True)
    os.remove(data)
    subprocess.run(["dd", f"if={part}", f"of={disk}", "bs=1M", f"seek={p1_start * 512 >> 20}",
                    "conv=notrunc,sparse", "status=none"], check=True)
    os.remove(part)
    return disk, p1_start


def set_persistence(disk, start, on):
    conf = os.path.join(os.path.dirname(disk), "ventoy.json")
    with open(conf, "w") as f:
        f.write(ventoy_json(on))
    subprocess.run(["mcopy", "-o", "-i", f"{disk}@@{start * 512}", conf, "::ventoy/ventoy.json"], check=True)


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
        if serial.wait_for(rb"root@mio[^\n]*# ", timeout) is None:
            out["boot"] = None
        else:
            serial.run("stty -echo; dmesg -n 1", 10)
            for key, command in commands:
                rc, text = serial.run(command, 120)
                out[key] = text if rc is not None else None
            serial.sock.sendall(b"systemctl poweroff\n")
            qemu.wait(90)
    except subprocess.TimeoutExpired:
        pass
    finally:
        if qemu.poll() is None:
            qemu.kill()
            qemu.wait()
    out["log"] = vm_shell.ANSI.sub(b"", open(log, "rb").read()).decode(errors="replace") if os.path.exists(log) else ""
    return out


SHOW_DATA = "journalctl -b -u mio-data --no-pager -o cat | grep 'MIO: DATA'"
DATA_SOURCE = "findmnt -rn -o SOURCE /run/mio/stick || echo NOT_MOUNTED"
ISO_MOUNTS = "grep -c ' /run/mio/iso ' /proc/mounts || true"
SALT = "sha256sum /run/mio/stick/mio/install-salt | cut -c1-16"


def main():
    sys.stdout.reconfigure(line_buffering=True)
    iso = sys.argv[1] if len(sys.argv) > 1 else DEFAULT_ISO
    if not os.path.isfile(iso):
        print(f"[ventoy] no ISO at {iso}: build with image/build.sh --with-test-image")
        return 1
    tmp = tempfile.mkdtemp(prefix="mio-ventoy-")
    failures = []

    def check(name, ok, detail=""):
        print(f"[ventoy] {'PASS' if ok else 'FAIL'}  {name} {detail}".rstrip())
        if not ok:
            failures.append(name)

    disk, start = make_stick(iso, tmp)
    before = table(disk)
    print(f"[ventoy] Ventoy {VENTOY_VERSION} stick with {os.path.basename(iso)} as /{ISO_NAME}; logs in {tmp}")

    first = boot(disk, tmp, "first", [
        ("mode", "cat /run/mio/boot-mode"),
        ("image", "cat /run/mio/ventoy"),
        ("iso", ISO_MOUNTS),
        ("source", DATA_SOURCE),
        ("store", f"timeout 90 sh -c 'until {STORE_EXISTS}; do sleep 0.5; done' && sync && echo STORE_SAVED"),
        ("salt", SALT),
        ("data", SHOW_DATA),
        ("drives", "lsblk -rn -o NAME,TYPE,FSTYPE,LABEL,PARTLABEL,MOUNTPOINTS"),
    ])
    check("Ventoy starts Mio from the ISO", first.get("boot", "") is not None and first.get("image") == f"/{ISO_NAME}",
          repr(first.get("image")))
    check("the system runs from RAM", first.get("mode") == "ram", repr(first.get("mode")))
    check("the ISO is released after the copy", first.get("iso") == "0", repr(first.get("iso")))
    check("the data file is mounted as the stick's data",
          re.fullmatch(r"/dev/dm-\d+", first.get("source") or "") is not None, repr(first.get("source")))
    check("the data file needs no particular label", "(Ventoy data file)" in (first.get("data") or ""))
    check("the app saves to it", "STORE_SAVED" in (first.get("store") or ""))
    check("the stick's partition table is untouched", table(disk) == before)
    print("[ventoy] block devices:\n" + (first.get("drives") or ""))

    second = boot(disk, tmp, "second", [("store", f"{STORE_EXISTS} && echo STORE_KEPT"), ("salt", SALT)])
    check("the saved data survives a reboot", "STORE_KEPT" in (second.get("store") or ""))
    check("it is the same data", first.get("salt") and second.get("salt") == first.get("salt"),
          f"{first.get('salt')!r} {second.get('salt')!r}")

    set_persistence(disk, start, False)
    third = boot(disk, tmp, "third", [
        ("mode", "cat /run/mio/boot-mode"),
        ("source", DATA_SOURCE),
        ("data", SHOW_DATA),
        ("app", "timeout 60 sh -c \"until grep -q 'without a data file' /run/mio/player.log; do sleep 0.5; done\" && echo APP_TOLD"),
    ])
    check("without a data file Mio still starts from RAM", third.get("mode") == "ram", repr(third.get("mode")))
    check("nothing is mounted as data", third.get("source") == "NOT_MOUNTED", repr(third.get("source")))
    check("mio-data says why", "Ventoy started Mio without a data file" in (third.get("data") or ""))
    check("the app knows it is not saving", "APP_TOLD" in (third.get("app") or ""))

    set_persistence(disk, start, True)
    iso_mib = os.path.getsize(iso) >> 20
    fourth = boot(disk, tmp, "fourth", [
        ("mode", "cat /run/mio/boot-mode /run/mio/boot-why"),
        ("iso", ISO_MOUNTS),
        ("source", DATA_SOURCE),
    ], memory=f"{iso_mib + 300}M")
    check("short of RAM, it runs from the stick", (fourth.get("mode") or "").split() == ["usb", "memory"],
          repr(fourth.get("mode")))
    check("the ISO stays open then", fourth.get("iso") == "1", repr(fourth.get("iso")))
    check("and the data file is still used", (fourth.get("source") or "").startswith("/dev/dm-"), repr(fourth.get("source")))

    if failures:
        for name, run in (("first", first), ("second", second), ("third", third), ("fourth", fourth)):
            print(f"----- {name} boot -----\n{run.get('log', '')[-2500:]}")
        print("[ventoy] logs kept in", tmp)
    else:
        shutil.rmtree(tmp, ignore_errors=True)
    print("[ventoy] RESULT:", "PASS" if not failures else "FAIL (" + ", ".join(failures) + ")")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
