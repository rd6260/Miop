<div align="center">
  <h1>
    <picture>
      <source media="(prefers-color-scheme: dark)" srcset="docs/images/wordmark-dark.svg">
      <img src="docs/images/wordmark.svg" height="72" alt="Miop">
    </picture>
  </h1>
  A portable OS Anime Player <br>
  Plug your USB to your computer and watch Anime in seconds!
  <br><br>
  <a href="https://github.com/rd6260/Miop/releases/latest"><img src="https://img.shields.io/github/v/release/rd6260/Miop?label=release" alt="Latest release"></a>
  <a href="https://github.com/rd6260/Miop/releases"><img src="https://img.shields.io/github/downloads/rd6260/Miop/total" alt="Downloads"></a>
  <a href="https://github.com/rd6260/Miop/commits/main"><img src="https://img.shields.io/github/last-commit/rd6260/Miop" alt="Last commit"></a>
  <a href="LICENSE"><img src="https://img.shields.io/github/license/rd6260/Miop" alt="License: GPL-3.0"></a>
  <a href="https://github.com/rd6260/Miop/stargazers"><img src="https://img.shields.io/github/stars/rd6260/Miop" alt="Stars"></a>
  <br><br>
  <img src="docs/images/home.webp" alt="Miop's home screen">
</div>

## About

Miop is an anime player wrapped in a precisely prepared Linux distribution, so it takes the most performance of your hardware that you can get. Weighing a bit over 500 MB on the stick, it is a light-weight option to watch anime without any distractions or slow-downs.

Based entirely around the *live-boot* concept, you only need the USB plugged in to boot to the system and when you want to modify your saved data.

Separate encrypted profiles between devices make Miop a good option to hop on between different devices, or to take with you to, for example, a friend! 

<table>
  <tr>
    <td><img src="docs/images/shelves.webp" alt="Shelves on the home screen"></td>
    <td><img src="docs/images/search.webp" alt="Search with the on-screen keyboard"></td>
  </tr>
  <tr>
    <td colspan="2"><img src="docs/images/series.webp" alt="A series page with its episodes"></td>
  </tr>
</table>

## Features

- **Files from the machine you boot**: Miop finds the drives inside the computer and mounts them read-only.
- **Network shares**: Miop supports SMB, NFS, FTP, WebDAV and SFTP.
- **Torrent streaming**: episodes play while they download, straight into RAM. Nothing is written to any disk, and it's gone when you shut down.
- **Extension system**: Miop comes with no pre-installed sources (except your local files), but it's capabilities can be further increased with community made extensions.
- **AniList and MyAnimeList**: Miop offers synchronization with AniList and MyAnimeList, both library and watch state wise.
- **Player**: A lightweight player that supports subtitle styling, audio and subtitle language picks, skips opening and ending (via AniSkip or chapters), episode picker, and a sleep timer to name a few.
- **Touch, and gamepad support**
- **Bluetooth device support** - including auto-correction of delay for Bluetooth headphones
- **Sound and network**: Bluetooth headphones and speakers, Wi-Fi, and WireGuard.

## Installation

To install Miop you'll need a USB stick of 2 GB or more and an x86-64 PC or laptop with UEFI.

1. Download Miop Flasher for your system from the [latest release](https://github.com/rd6260/Miop/releases/latest): `miop-flasher-windows-x86_64.exe`, `miop-flasher-linux-x86_64` or `miop-flasher-macos-universal.zip`.
2. Run it, pick the stick, and flash. It downloads the newest image itself and checks its signature before writing anything.
3. Restart the computer with the stick plugged in and pick it in the boot menu (usually F12, F10, F9 or Esc right after power on).

Flashing again with Miop Flasher keeps your saved data.

<details>
<summary>Without Miop Flasher</summary>

Download `miop-<version>.img.xz` from the [latest release](https://github.com/rd6260/Miop/releases/latest) and write it with [Rufus](https://rufus.ie) (DD image mode), [balenaEtcher](https://etcher.balena.io) or `dd`. The first boot sets up the rest of the stick.

</details>

Already use a [Ventoy](https://www.ventoy.net) stick? Miop can start from it too: see [Miop on a Ventoy stick](docs/ventoy.md).

## Development

Miop is written in Rust. The UI is [Slint](https://slint.dev), playback is [libmpv](https://mpv.io), torrents are [librqbit](https://github.com/ikatson/rqbit), and the system is Debian 13 built with [mkosi](https://github.com/systemd/mkosi), running a fork of the [cage](https://github.com/cage-kiosk/cage) Wayland kiosk.

See [CONTRIBUTING.md](CONTRIBUTING.md) to build it and run it in a VM.

Some ideas come from [Shiru](https://github.com/RockinChaos/Shiru) and Hayase. BitLocker support uses a patched [dislocker](https://github.com/Aorimn/dislocker).

## I am a casual user, not a programmer and I found a bug/I have a suggestion! What should I do????
If you want to contribute to the greater society (hi!), then please open up an issue with your GitHub account. It would be amazing if you have any logs/reproduction steps, but anything matters. Any ideas on what to implement would also be nice.

## Disclaimer

> [!IMPORTANT]
> Miop is a player. It does not host, ship or link to any media, and it comes with no torrent sources. What you play, and where it comes from, is up to you. Do NOT use Miop in order to break laws in your country of residence.

Miop is not affiliated with AniList, MyAnimeList, AniSkip or any of the projects listed above.

## License

GPL-3.0. See [LICENSE](LICENSE).

## Credits

This project is a fork of [heyngra/Mio](https://github.com/heyngra/Mio), created by [heyngra](https://github.com/heyngra). Most of the work here is theirs and that of [Mio's other contributors](https://github.com/heyngra/Mio/graphs/contributors). Thank you!
