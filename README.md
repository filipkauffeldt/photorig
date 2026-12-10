# PhotoRig

Fast photo ingest, culling, captioning, and delivery for Windows, macOS, and Linux.

Downloads and documentation are on [PhotoRig.app](https://photorig.app). Release packages are on [GitHub Releases](https://github.com/filipkauffeldt/photorig/releases/latest).

![PhotoRig grid view with the metadata panel open](site/public/screenshot.png)

## Why PhotoRig

- **Multi-card ingest.** Copy multiple memory cards at once to primary and backup drives with checksum verification, incremental ingest, custom renaming, and eject on completion. Start culling as photos land.
- **Fast RAW culling.** Browse embedded RAW previews at screen resolution across grid, single, and compare views, with star ratings, color labels, tags, filters, and histograms.
- **No catalog.** Browse folders directly without importing into a database. Captions, ratings, labels, and tags save to XMP sidecars and inside JPEGs, leaving RAW files untouched.
- **Works alongside Photo Mechanic.** Compatible with Photo Mechanic `.xmp` IPTC templates, `{variables}`, and tab-delimited `=code=` code replacements, using the same XMP conventions for tags, ratings, and color labels.
- **Fast captioning.** Expand code replacements as you type, copy and paste metadata onto any selection with undo, repeat the previous photo's metadata, and shift capture times in bulk.
- **Transmit.** Upload to saved FTP, FTPS, and SFTP presets with a single shortcut or auto-send on tag. Convert to JPEG with a file-size limit, crop, resize, watermark, and rename on upload, with passwords saved in your OS keychain.
- **Built for keyboard speed.** Navigate, cull, caption, open photos in external editors like Photoshop, Lightroom, or darktable, and transmit without leaving the keyboard. Every shortcut is customizable in Settings or `keymap.toml`.
- **Local and offline.** No accounts, no subscriptions, and no telemetry. Everything stays on your machine, and PhotoRig only uses the network when you choose to transmit or opt in to update checks.

## Supported formats

Supports NEF, NRW, CR2, CR3, ARW, DNG, ORF, PEF, RW2, SRW, and JPEG files out of the box, including RAW + JPEG pairs and camera WAV voice memos. Fujifilm RAF and video files are not supported yet.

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

## Building from source

PhotoRig is built in Rust on [Rune](https://github.com/anomalyco/rune). Default builds use `libjpeg-turbo` and need CMake and NASM alongside Rust.

Ubuntu and Debian:

```sh
sudo apt install build-essential cmake nasm libxkbcommon-dev libwayland-dev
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

Build and run:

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

Run from the repository root:

```powershell
cargo packager --release
```

The first run downloads NSIS and writes `target\release\photorig_<version>_x64-setup.exe`. Settings and upload presets in `%APPDATA%\photorig` and saved passwords in Windows Credential Manager survive reinstalls.

</details>

## License

Licensed under [GPL-3.0-or-later](LICENSE). Third-party licenses are in [THIRD_PARTY_NOTICES.txt](THIRD_PARTY_NOTICES.txt).
