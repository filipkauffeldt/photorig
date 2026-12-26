# PhotoRig

Fast photo ingest with keyboard-driven culling, captioning, and delivery for Windows, macOS, and Linux.

Downloads and documentation are on [PhotoRig.app](https://photorig.app). Release packages are on [GitHub Releases](https://github.com/filipkauffeldt/photorig/releases/latest).

![PhotoRig grid view with the metadata panel open](site/public/screenshot.png)

## Why PhotoRig

- **Multi-card and live ingest.** Copy multiple memory cards at once to primary and backup drives, or watch folders for incoming tethered and FTP shots, with checksum verification, incremental ingest, custom renaming, and eject on completion. Start culling as photos land.
- **Fast RAW culling.** Browse embedded RAW previews at screen resolution across grid, single, and compare views, with star ratings, rejection, color labels, tags, focus peaking, non-destructive crop and straighten, filters, and histograms.
- **No catalog.** Browse folders directly without importing into a database. Captions, crops, ratings, labels, and tags save to XMP sidecars and inside JPEG and DNG files; other RAW files are left untouched.
- **Works alongside Photo Mechanic.** Compatible with Photo Mechanic `.xmp` IPTC templates, `{variables}`, tab-delimited `=code=` code replacements, and Hot Codes, using the same XMP conventions for tags, ratings, and color labels.
- **Fast captioning.** Expand code replacements as you type, check spelling in free-text fields, copy and paste metadata onto any selection with undo, repeat the previous photo's metadata, and shift capture times in bulk.
- **Transmit.** Upload to saved FTP, FTPS, and SFTP presets with a single shortcut or auto-send on tag. Convert to JPEG with a file-size limit, crop, resize, sRGB conversion, watermark, and rename on upload, with passwords saved in your OS keychain.
- **Built for keyboard speed.** Navigate, cull, caption, open photos in external editors like Photoshop, Lightroom, or darktable, and transmit without leaving the keyboard. Every shortcut is customizable in Settings or `keymap.toml`.
- **Local and offline.** No accounts, no subscriptions, and no telemetry. Everything stays on your machine, and PhotoRig only uses the network when you choose to transmit or opt in to update checks.

## Supported formats

Supports NEF, NRW, CR2, CR3, ARW, DNG, ORF, PEF, RAF, RW2, SRW, JPEG, TIFF, PNG, and Photoshop (PSD, PSB) files out of the box, including RAW + JPEG pairs and camera WAV voice memos. HEIF and video files are also listed and can be tagged, rated, captioned, renamed, and uploaded alongside photos, without decoding HEVC or playing video.

## Install

Download from [PhotoRig.app/download](https://photorig.app/download) or [GitHub Releases](https://github.com/filipkauffeldt/photorig/releases/latest).

| Platform | Package |
| --- | --- |
| macOS, Apple Silicon | `.dmg` disk image |
| Windows, x64 | `.exe` per-user installer |
| Linux, x64 | `.AppImage` or `.rpm` |

Releases are unsigned.

- On Windows, SmartScreen says "Windows protected your PC". Choose **More info**, then **Run anyway**.
- On macOS, Gatekeeper blocks the first launch. Open **System Settings → Privacy & Security** and choose **Open Anyway**.

<details>
<summary>Verify a download with minisign</summary>

Every release is signed with this [minisign](https://jedisct1.github.io/minisign/) public key:

```text
RWRvQ1SYwUckMEkl+xlzoHfEKhOyss4Bzw62z28ErfbS0bjaP8993IQZ
```

Download `SHA256SUMS` and `SHA256SUMS.minisig` next to your package, then run:

```sh
minisign -Vm SHA256SUMS -P RWRvQ1SYwUckMEkl+xlzoHfEKhOyss4Bzw62z28ErfbS0bjaP8993IQZ
sha256sum -c --ignore-missing SHA256SUMS
```

On macOS, run `shasum -a 256 -c --ignore-missing SHA256SUMS` instead.

</details>

## Documentation

Guides are on [PhotoRig.app/docs](https://photorig.app/docs):

- [Switching from Photo Mechanic](https://photorig.app/docs/photo-mechanic)
- [Ingest](https://photorig.app/docs/ingest)
- [Browsing and culling](https://photorig.app/docs/browsing-and-culling)
- [Captioning and metadata](https://photorig.app/docs/captioning-and-metadata)
- [Templates and code replacements](https://photorig.app/docs/templates-and-codes)
- [File operations and export](https://photorig.app/docs/file-operations-and-export)
- [Transmit over FTP, FTPS, and SFTP](https://photorig.app/docs/transmit)
- [External editors](https://photorig.app/docs/external-editor)
- [Customizing shortcuts](https://photorig.app/docs/customizing-shortcuts)
- [Variables](https://photorig.app/docs/variables)
- [Default shortcuts](https://photorig.app/shortcuts)

## Trying changes

There are three apps. They install and run side by side, and each has its own settings, saved state, preview cache and saved passwords.

| App | What it is | Icon | Data folder |
| --- | --- | --- | --- |
| PhotoRig | the releases | white | `photorig` |
| PhotoRig Dev | builds of main | blue | `photorig-dev` |
| PhotoRig Local | anything you build yourself | orange | `photorig-local/<branch>` |

Data folders are in `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, and `~/.config` and `~/.local/share` on Linux.

Your photos are not separate. A test build writes the same files, sidecars and metadata as a release, so try it on copies.

### Run a branch or a pull request

With git and [the build tools](#building-from-source), in your clone:

```sh
cargo local 249          # a pull request
cargo local crop-tool    # a branch, with or without feature/, fix/ or chore/
cargo local main
cargo local              # this folder as it is, uncommitted changes included
cargo local --list       # the branches, newest first
cargo local crop-tool -- --folder path/to/photos   # after -- is for the app
```

A branch or pull request is built in a folder of its own beside the clone, `<clone>-local`, so your checkout is not touched. This runs that pull request's code on your computer.

The first time a branch runs, it takes PhotoRig Dev's settings, keyboard shortcuts, templates and upload destinations, with auto-send off. Passwords are not copied.

### PhotoRig Dev

Install it once from the newest [PhotoRig Dev](https://github.com/filipkauffeldt/photorig/releases?q=PhotoRig+Dev&expanded=true) pre-release, which holds a build of main. **Settings**, **About** shows the build you run and offers a newer one. It is refreshed every 12 hours. A pull request is tried with `cargo local`, as above.

When it finds saved state it cannot read, PhotoRig Dev keeps that under another name and starts over, with the upload destinations carried across and auto-send off.

## Building from source

PhotoRig is built in Rust on [Rune](https://github.com/anomalyco/rune). Default builds use `libjpeg-turbo` and need CMake and NASM alongside Rust.

Ubuntu and Debian:

```sh
sudo apt install build-essential cmake nasm
```

macOS:

```sh
brew install cmake nasm
```

Windows, with the Rust MSVC toolchain and Visual Studio C++ build tools installed:

```powershell
winget install Kitware.CMake NASM.NASM
```

`winget` puts NASM in `%LOCALAPPDATA%\bin\NASM` without adding it to `PATH`. Add it once, then open a new terminal:

```powershell
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$env:LOCALAPPDATA\bin\NASM", "User")
```

Build and run PhotoRig Local:

```sh
cargo run -p photorig-app --release
```

To skip CMake and NASM, build with the pure-Rust `zune-jpeg` decoder instead. It is slower and uses more memory on large JPEGs:

```sh
cargo run -p photorig-app --release --no-default-features
```

<details>
<summary>Building the Windows installer locally</summary>

This requires the Rust MSVC toolchain, Visual Studio C++ build tools with a Windows SDK, CMake, and NASM. Install `cargo-packager` once:

```powershell
cargo install cargo-packager --locked --version 0.11.8
```

A build of your own has no installer. To make PhotoRig Dev's, run this in Git Bash from the repository root, then put the manifest back with `git checkout crates/app/Cargo.toml`:

```sh
packaging/set-channel.sh dev
PHOTORIG_CHANNEL=dev cargo packager -p photorig-app --release --formats nsis
```

The first run downloads NSIS and writes `target\release\photorig-dev_0.0.0-dev_x64-setup.exe`.

</details>

## License

Code and documentation are licensed under [GPL-3.0-or-later](LICENSE). The PhotoRig name, logos, and icons are not granted under the GPL; see [TRADEMARKS.md](TRADEMARKS.md). The photographs and screenshots in `site/public/screenshot.png`, `site/public/screenshot.webp`, and `site/public/og.png` are excluded from the GPL license and remain Copyright © 2026 Filip Kauffeldt, All rights reserved (see [site/COPYRIGHT](site/COPYRIGHT)). Third-party licenses are in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
