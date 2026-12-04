# culling-experiment

Experimental photo ingest and culling tool (Photo Mechanic-style) built on
[Rune](https://github.com/anomalyco/rune). See [PLAN.md](PLAN.md).

## Windows installer

Needs Rust with the MSVC toolchain and the Visual Studio C++ build tools (with a Windows SDK).
Install the packager once:

```powershell
cargo install cargo-packager --locked --version 0.11.8
```

Then, from the repo root:

```powershell
cargo packager --release
```

This builds the app and writes `target\release\cull-app_0.0.1_x64-setup.exe` (the number is the
version). The first run downloads NSIS. The installer needs no admin rights and installs **Cull**
for the current user, with a Start menu entry.

- To upgrade, bump `version` under `[workspace.package]` in `Cargo.toml`, package again and run
  the new installer. At an unchanged version it offers a reinstall instead of an upgrade.
- Settings and upload presets (`%APPDATA%\culling-experiment`) and saved passwords (Windows
  Credential Manager) survive a reinstall.
- The installer is unsigned, so SmartScreen says "Windows protected your PC". Choose
  **More info**, then **Run anyway**.

License: GPL-3.0-or-later.
