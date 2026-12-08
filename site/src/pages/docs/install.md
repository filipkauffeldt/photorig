---
layout: ../../layouts/Doc.astro
title: Installation
description: Install PhotoRig on Windows, macOS, or Linux, or build it from source.
---

Prebuilt installers are available on the [Download](/download) page.

## Windows

The Windows installer runs for the current user, creates a Start menu shortcut, and does not require administrator privileges. Because the installer is currently unsigned, Microsoft Defender SmartScreen may display a "Windows protected your PC" warning. Select **More info**, then **Run anyway** to continue.

Settings and upload presets are stored in `%APPDATA%\photorig`, and saved credentials are stored in Windows Credential Manager. Both are preserved across upgrades and reinstalls.

## Building from source

Building PhotoRig with the default libjpeg-turbo decoder requires Rust, CMake, and NASM.

On Ubuntu or Debian:

```sh
sudo apt install build-essential cmake nasm
```

On Windows, with the Rust MSVC toolchain and Visual Studio C++ build tools installed:

```powershell
winget install Kitware.CMake NASM.NASM
```

Then build and run PhotoRig:

```sh
cargo run -p photorig-app --release
```

If you prefer to build without CMake and NASM, disable default features to use the pure-Rust JPEG decoder instead. It is slower and uses more memory on large JPEGs:

```sh
cargo run -p photorig-app --release --no-default-features
```
