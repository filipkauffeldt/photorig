#!/usr/bin/env bash
# cargo-packager downloads only the tools missing from its cache, and takes linuxdeploy's
# AppImage plugin from a moving "continuous" release, which in turn downloads the AppImage
# runtime from one. Seeding the cache pins every file, and the checksums catch a release
# asset replaced under the same name. The AppRun goes into the AppImage as it is, and
# cargo-packager's own copy would be 0764, which other users could not start.
set -euo pipefail

tools="$HOME/.cache/.cargo-packager/AppImage"
mkdir -p "$tools"
cd "$tools"
curl -fsSL -o AppRun-x86_64 https://github.com/tauri-apps/binary-releases/releases/download/apprun-old/AppRun-x86_64
curl -fsSL -o linuxdeploy-x86_64.AppImage https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
curl -fsSL -o linuxdeploy-plugin-appimage.AppImage https://github.com/linuxdeploy/linuxdeploy-plugin-appimage/releases/download/1-alpha-20250213-1/linuxdeploy-plugin-appimage-x86_64.AppImage
curl -fsSL -o runtime-x86_64 https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
sha256sum -c <<'SUMS'
f30140a43a0a59e46db21bdefdf749b9e9f2c6946e92afabbacf98b8ae73fb4f  AppRun-x86_64
c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d  linuxdeploy-x86_64.AppImage
992d502a248e14ab185448ddf6f6e7d25558cb84d4623c354c3af350c25fccb3  linuxdeploy-plugin-appimage.AppImage
2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  runtime-x86_64
SUMS
chmod 755 AppRun-x86_64 linuxdeploy-x86_64.AppImage linuxdeploy-plugin-appimage.AppImage
