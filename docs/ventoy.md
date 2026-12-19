# Miop on a Ventoy stick

If you already carry a [Ventoy](https://www.ventoy.net) stick, you can start Miop from it next to your other images instead of flashing a stick of its own. Miop still copies itself into RAM and runs from there, the same as on a flashed stick, and saves your settings, profiles and watch history to a file on the Ventoy stick.

A flashed stick also updates itself. On a Ventoy stick you update Miop by copying a new image (see [Updating](#updating)).

## What you need

- A Ventoy stick. Miop is tested with Ventoy 1.1.19; use that version or newer.
- A computer that starts in UEFI mode, with about 2 GB of RAM or more. Miop does not start in legacy BIOS mode.

## Set it up

1. Download `miop-<version>.img.xz` from the [latest release](https://github.com/rd6260/Miop/releases/latest).
2. Unpack it, for example with [7-Zip](https://www.7-zip.org) on Windows or `unxz` on Linux. Ventoy cannot start the packed `.img.xz`.
3. Copy the `.img` file to the Ventoy stick.
4. Start the computer from the stick and pick the Miop image in Ventoy's menu. If Ventoy asks how to boot it, choose normal mode.

That is all. There is no data file to make and no `ventoy.json` to write.

## Where your data is

On its first start Miop makes `ventoy/miop-data.dat` on the stick and saves everything there. It starts at 64 MB and grows up to 2 GB as it fills. Miop does not change the stick's partitions or your other files.

To start over, delete `ventoy/miop-data.dat`. To keep a backup, copy it.

## Good to know

- **Keep the stick plugged in.** Miop runs from RAM, but it saves to the stick the whole time. If the stick comes out, Miop keeps running without saving until you restart it.
- **Low memory.** On a computer without enough free RAM for the copy (about 800 MB), Miop runs straight from the stick and saves nothing.
- **Full stick.** Miop needs at least 32 MB of free space on the stick to make its data file. Without it, Miop works but saves nothing.
- **Videos on the stick.** Miop does not list videos kept on the Ventoy stick itself. Use another drive for them.
- **Secure Boot.** Ventoy asks you to enroll its key the first time you start it with Secure Boot on; follow [Ventoy's Secure Boot steps](https://www.ventoy.net/en/doc_secure.html).

## Updating

Miop checks for new versions and tells you in **Settings → Updates** when one is out, but it cannot install it on a Ventoy stick. To update, download and unpack the new `miop-<version>.img.xz`, copy it to the stick and delete the old image. Its name does not matter: your data is in `ventoy/miop-data.dat` and carries over.
