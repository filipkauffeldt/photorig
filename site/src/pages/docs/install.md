---
layout: ../../layouts/Doc.astro
title: Installation
description: Install PhotoRig on Windows, macOS, or Linux, verify downloads, or build from source.
---

Prebuilt packages are available on the [Download](/download) page and on [GitHub Releases](https://github.com/filipkauffeldt/photorig/releases/latest).

| Platform | Package |
| --- | --- |
| Windows, x64 | `.exe` per-user installer |
| macOS, Apple Silicon | `.dmg` disk image |
| Linux, x64 | `.AppImage` or `.rpm` |

## Windows

Run the `.exe` installer. It installs for the current user, creates a Start menu shortcut, and does not require administrator privileges.

Because releases are unsigned, Microsoft Defender SmartScreen may display "Windows protected your PC". Choose **More info**, then **Run anyway**.

Settings and what PhotoRig remembers between starts, such as upload presets, trusted servers, the folder list and panel sizes, live in `%APPDATA%\photorig`, and saved passwords live in Windows Credential Manager. Both survive upgrades and reinstalls.

## macOS

Open the `.dmg` disk image and drag **PhotoRig** into **Applications**.

Because releases are signed ad hoc rather than notarized by Apple, Gatekeeper blocks the first launch. Open **System Settings → Privacy & Security** and choose **Open Anyway**.

Settings and what PhotoRig remembers between starts, such as upload presets, trusted servers, the folder list and panel sizes, live in `~/Library/Application Support/photorig`, and saved passwords live in macOS Keychain.

## Linux

PhotoRig ships two x64 packages for Linux.

| Format | How to install or run |
| --- | --- |
| `.AppImage` | Run `chmod +x photorig-*.AppImage`, then launch the file directly. |
| `.rpm` | Install on Fedora, RHEL, or openSUSE with `sudo dnf install ./photorig-*.rpm`. |

Settings live in `~/.config/photorig`. What PhotoRig remembers between starts, such as upload presets, trusted servers, the folder list and panel sizes, lives in `~/.local/share/photorig`. Saved passwords live in your desktop Secret Service (GNOME Keyring or KWallet).

## Verify a download

Every release is signed with [minisign](https://jedisct1.github.io/minisign/) using this public key:

```text
RWRvQ1SYwUckMEkl+xlzoHfEKhOyss4Bzw62z28ErfbS0bjaP8993IQZ
```

Download `SHA256SUMS` and `SHA256SUMS.minisig` next to your package, then run:

```sh
minisign -Vm SHA256SUMS -P RWRvQ1SYwUckMEkl+xlzoHfEKhOyss4Bzw62z28ErfbS0bjaP8993IQZ
sha256sum -c --ignore-missing SHA256SUMS
```

On macOS, run `shasum -a 256 -c --ignore-missing SHA256SUMS` instead of `sha256sum`.

## Updates

Update checks are opt-in. On the first launch of a release build, PhotoRig asks whether to check for updates at startup. You can change this choice or check manually at any time in **Settings → About**.

PhotoRig verifies every update against its built-in minisign public key before installing. Development and source builds do not check for updates automatically.

## Building from source

Default builds use `libjpeg-turbo` for faster thumbnail and screen-size decoding, and require Rust, CMake, and NASM.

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

`winget` installs NASM to `%LOCALAPPDATA%\bin\NASM` without adding it to `PATH`. Add it once, then open a new terminal:

```powershell
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$env:LOCALAPPDATA\bin\NASM", "User")
```

Build and run:

```sh
cargo run -p photorig-app --release
```

To skip CMake and NASM, disable default features to build with the pure-Rust `zune-jpeg` decoder. It is slower and uses more memory on large JPEGs:

```sh
cargo run -p photorig-app --release --no-default-features
```
