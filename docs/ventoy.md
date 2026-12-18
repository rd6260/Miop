# Mio on a Ventoy stick

If you already carry a [Ventoy](https://www.ventoy.net) stick, you can start Mio from it next to your other ISOs instead of flashing a stick of its own. Mio still copies itself into RAM and runs from there, the same as on a flashed stick. Your settings, profiles and watch history are saved to a data file on the Ventoy stick.

A flashed stick is still the simplest way to run Mio: it sets itself up and updates itself. On a Ventoy stick you update Mio by copying a new ISO (see [Updating](#updating)).

## What you need

- A Ventoy stick. Mio is tested with Ventoy 1.1.19; use that version or newer.
- A computer that starts in UEFI mode. Mio does not start in legacy BIOS mode.

## Set it up

1. **Get the ISO.** Download `mio-ventoy-<version>.iso` from the [latest release](https://github.com/heyngra/Mio/releases/latest).
2. **Rename it to `mio-ventoy.iso`** and copy it to the top folder of the Ventoy stick.

   The name matters. Ventoy links the data file to the ISO by its exact file name, so a fixed name keeps your data when you replace the ISO with a newer one.

3. **Make a data file.** This is where Mio saves everything. 4 GB is plenty.

   - **Linux:** in Ventoy's folder, run
     ```sh
     sudo ./CreatePersistentImg.sh -s 4096 -l mio-data -o mio-data.dat
     ```
     Leave out `-e`: Mio cannot open an encrypted data file.
   - **Windows:** use one of the ready-made ext4 data files from Ventoy's [persistence page](https://www.ventoy.net/en/plugin_persistence.html). Any ext4 data file works, whatever its label.

   Make a folder called `mio` on the stick and put the file in it, as `mio/mio-data.dat`.

4. **Tell Ventoy to use it.** Make a folder called `ventoy` on the stick, if there isn't one, and save this as `ventoy/ventoy.json`:

   ```json
   {
     "control": [
       { "VTOY_SECONDARY_BOOT_MENU": "0" }
     ],
     "persistence": [
       { "image": "/mio-ventoy.iso", "backend": "/mio/mio-data.dat", "autosel": 1, "timeout": 1 }
     ]
   }
   ```

   If you already have a `ventoy.json`, add the `persistence` entry to it rather than replacing the file.

   - `VTOY_SECONDARY_BOOT_MENU` skips Ventoy's "normal mode / grub2 mode" question for every ISO. Leave it out if you use that menu for other ISOs.
   - `autosel` and `timeout` make Ventoy pick the data file on its own after a second. Without them Ventoy waits for you to choose `Boot with /mio/mio-data.dat` each time.

5. **Start Mio.** Start the computer from the Ventoy stick and pick `mio-ventoy.iso`.

The stick then looks like this:

```
mio-ventoy.iso
mio/mio-data.dat
ventoy/ventoy.json
```

## Good to know

- **Keep the stick plugged in.** Mio runs from RAM, but it saves to the data file on the stick the whole time it runs.
- **Low memory.** On a computer without enough free RAM for the copy (about 800 MB), Mio runs straight from the stick and tells you so, as it does on a flashed stick.
- **No data file, nothing saved.** If Ventoy starts Mio without a data file, for example after you chose `Boot without persistence`, Mio works but forgets everything when it turns off. The status bar shows "Not saving".
- **Secure Boot.** Ventoy asks you to enroll its key the first time you start it with Secure Boot on; follow [Ventoy's Secure Boot steps](https://www.ventoy.net/en/doc_secure.html). Mio itself is signed the same way as on a flashed stick.
- **Videos on the stick.** Videos you put on the Ventoy partition show up in Mio's library like those on any other drive. Mio only reads that partition; it never writes to it, apart from the data file.

## Updating

Mio checks for new versions and tells you in **Settings → Updates** when one is out, but it cannot install it on a Ventoy stick. To update:

1. Download `mio-ventoy-<new version>.iso` from the [releases page](https://github.com/heyngra/Mio/releases/latest).
2. Rename it to `mio-ventoy.iso` and copy it over the old one.

Your data file stays as it is, so your settings and history carry over.
