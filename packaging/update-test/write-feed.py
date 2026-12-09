"""Writes latest.json for the packages in a folder, in the schema the Release workflow uses.

Usage: write-feed.py <folder> <version> <base url>

Each package needs its cargo-packager .sig beside it. Packages that are not in the folder are
left out, so one OS's job can serve a feed with only its own packages.
"""

import json
import pathlib
import sys

folder, version, base_url = pathlib.Path(sys.argv[1]), sys.argv[2], sys.argv[3].rstrip("/")

packages = [
    ("platforms", "macos-aarch64", f"photorig-{version}-mac-arm64.app.tar.gz", "app"),
    ("platforms", "windows-x86_64", f"photorig-{version}-win-x64.exe", "nsis"),
    ("platforms", "linux-x86_64", f"photorig-{version}-linux-x86_64.AppImage", "appimage"),
    ("top", "macos-aarch64-dmg", f"photorig-{version}-mac-arm64.dmg", "dmg"),
    ("top", "linux-x86_64-rpm", f"photorig-{version}-linux-x86_64.rpm", "rpm"),
]

manifest = {
    "version": version,
    "notes": "* Update test",
    "pub_date": "2026-01-01T00:00:00Z",
    "platforms": {},
}
for place, key, file_name, package_format in packages:
    if not (folder / file_name).exists():
        continue
    entry = {
        "url": f"{base_url}/{file_name}",
        "signature": (folder / f"{file_name}.sig").read_text().strip(),
        "format": package_format,
    }
    if place == "platforms":
        manifest["platforms"][key] = entry
    else:
        manifest[key] = entry

(folder / "latest.json").write_text(json.dumps(manifest, indent=2))
print(json.dumps(manifest, indent=2))
