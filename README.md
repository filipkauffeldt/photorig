# PhotoRig

Fast photo ingest, culling, IPTC metadata, and wire delivery ([photorig.app](https://photorig.app)),
built in Rust on [Rune](https://github.com/anomalyco/rune). See [PLAN.md](PLAN.md).

## Install

Download PhotoRig from [GitHub Releases](https://github.com/filipkauffeldt/photorig/releases/latest):
the dmg for macOS (Apple Silicon), the installer for Windows (x64), the AppImage or the rpm for
Linux (x64). The apps are not signed with a certificate Windows or macOS trusts:

- Windows: SmartScreen says "Windows protected your PC". Choose **More info**, then **Run
  anyway**.
- macOS: the first launch is blocked. Open **System Settings → Privacy & Security** and choose
  **Open Anyway**.

### Verify a download

Every release is signed with this [minisign](https://jedisct1.github.io/minisign/) key:

```
RWRvQ1SYwUckMEkl+xlzoHfEKhOyss4Bzw62z28ErfbS0bjaP8993IQZ
```

Download `SHA256SUMS` and `SHA256SUMS.minisig` next to your package, then:

```sh
minisign -Vm SHA256SUMS -P RWRvQ1SYwUckMEkl+xlzoHfEKhOyss4Bzw62z28ErfbS0bjaP8993IQZ
sha256sum -c --ignore-missing SHA256SUMS
```

On macOS, use `shasum -a 256 -c --ignore-missing SHA256SUMS`.

## Building

The app decodes JPEGs with libjpeg-turbo by default. Building it needs CMake and NASM next to
Rust.

On Ubuntu:

```sh
sudo apt install build-essential cmake nasm
```

On Windows, with Rust's MSVC toolchain and the Visual Studio C++ build tools already installed:

```powershell
winget install Kitware.CMake NASM.NASM
```

winget puts NASM in `%LOCALAPPDATA%\bin\NASM` without adding it to PATH. Add it to your user
PATH once, then open a new terminal:

```powershell
[Environment]::SetEnvironmentVariable("Path", [Environment]::GetEnvironmentVariable("Path", "User") + ";$env:LOCALAPPDATA\bin\NASM", "User")
```

`cmake --version` and `nasm -v` should both answer. Then build and run:

```sh
cargo build -p photorig-app --release
cargo run -p photorig-app --release
```

If CMake is missing, the build stops in `turbojpeg-sys` with ``is `cmake` not installed?``. If
NASM is missing, it stops with `No CMAKE_ASM_NASM_COMPILER could be found`. Install the missing
tool as above, or build with the pure-Rust decoder (zune-jpeg) instead. It is slower and peaks
higher on large JPEGs:

```sh
cargo build -p photorig-app --release --no-default-features
cargo run -p photorig-app --release --no-default-features
```

## Windows installer

Needs Rust with the MSVC toolchain, the Visual Studio C++ build tools (with a Windows SDK), and
CMake and NASM (see [Building](#building)).
Install the packager once:

```powershell
cargo install cargo-packager --locked --version 0.11.8
```

Then, from the repo root:

```powershell
cargo packager --release
```

This builds the app and writes `target\release\photorig_<version>_x64-setup.exe`. The first run
downloads NSIS. The installer needs no admin rights and installs **PhotoRig** for the current user,
with a Start menu entry.

- To upgrade, bump `version` under `[workspace.package]` in `Cargo.toml`, package again and run
  the new installer. At an unchanged version it offers a reinstall instead of an upgrade.
- Settings and upload presets (`%APPDATA%\photorig`) and saved passwords (Windows
  Credential Manager) survive a reinstall.
- The installer is unsigned, so SmartScreen says "Windows protected your PC". Choose
  **More info**, then **Run anyway**.

License: GPL-3.0-or-later.
