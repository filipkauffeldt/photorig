use std::collections::HashMap;

use semver::Version;
use serde::Deserialize;

use crate::UpdateError;
use crate::version::parse_version;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PackageFormat {
    MacApp,
    MacDiskImage,
    WindowsInstaller,
    AppImage,
    Rpm,
}

impl PackageFormat {
    pub(crate) fn named(name: &str) -> Option<Self> {
        ALL_FORMATS
            .into_iter()
            .find(|&format| manifest_format_name(format) == name)
    }
}

/// What the signed Dev list says a file holds, so that no other signed file passes for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ExpectedContents {
    pub(crate) size: u64,
    pub(crate) sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PackageLink {
    pub(crate) format: PackageFormat,
    pub(crate) url: String,
    pub(crate) signature: String,
    pub(crate) expected: Option<ExpectedContents>,
}

#[derive(Clone, Debug)]
pub(crate) struct ReleaseManifest {
    pub(crate) version: Version,
    pub(crate) notes: String,
    pub(crate) packages: Vec<PackageLink>,
}

impl ReleaseManifest {
    pub(crate) fn package(&self, format: PackageFormat) -> Option<&PackageLink> {
        self.packages
            .iter()
            .find(|package| package.format == format)
    }
}

#[derive(Deserialize)]
struct ManifestDocument {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    platforms: HashMap<String, PackageEntry>,
    #[serde(rename = "macos-aarch64-dmg")]
    macos_disk_image: Option<PackageEntry>,
    #[serde(rename = "linux-x86_64-rpm")]
    linux_rpm: Option<PackageEntry>,
}

#[derive(Deserialize)]
struct PackageEntry {
    url: String,
    signature: String,
    format: String,
}

const ALL_FORMATS: [PackageFormat; 5] = [
    PackageFormat::MacApp,
    PackageFormat::MacDiskImage,
    PackageFormat::WindowsInstaller,
    PackageFormat::AppImage,
    PackageFormat::Rpm,
];

pub(crate) fn parse_manifest(json: &str) -> Result<ReleaseManifest, UpdateError> {
    let document: ManifestDocument =
        serde_json::from_str(json).map_err(|error| UpdateError::MalformedManifest {
            message: error.to_string(),
        })?;
    let version = parse_version(&document.version).map_err(|_| UpdateError::MalformedManifest {
        message: format!("{} is not a version", document.version),
    })?;
    let packages = ALL_FORMATS
        .into_iter()
        .filter_map(|format| package_link(&document, format).transpose())
        .collect::<Result<Vec<_>, _>>()?;
    Ok(ReleaseManifest {
        version,
        notes: document.notes.unwrap_or_default(),
        packages,
    })
}

fn package_link(
    document: &ManifestDocument,
    format: PackageFormat,
) -> Result<Option<PackageLink>, UpdateError> {
    let Some(entry) = manifest_entry(document, format) else {
        return Ok(None);
    };
    if entry.format != manifest_format_name(format) {
        return Err(UpdateError::MalformedManifest {
            message: format!(
                "expected format {} but found {}",
                manifest_format_name(format),
                entry.format
            ),
        });
    }
    if !is_web_url(&entry.url) {
        return Err(UpdateError::MalformedManifest {
            message: format!("{} is not a web address", entry.url),
        });
    }
    Ok(Some(PackageLink {
        format,
        url: entry.url.clone(),
        signature: entry.signature.trim().to_owned(),
        expected: None,
    }))
}

fn manifest_entry(document: &ManifestDocument, format: PackageFormat) -> Option<&PackageEntry> {
    match format {
        PackageFormat::MacApp => document.platforms.get("macos-aarch64"),
        PackageFormat::WindowsInstaller => document.platforms.get("windows-x86_64"),
        PackageFormat::AppImage => document.platforms.get("linux-x86_64"),
        PackageFormat::MacDiskImage => document.macos_disk_image.as_ref(),
        PackageFormat::Rpm => document.linux_rpm.as_ref(),
    }
}

fn manifest_format_name(format: PackageFormat) -> &'static str {
    match format {
        PackageFormat::MacApp => "app",
        PackageFormat::MacDiskImage => "dmg",
        PackageFormat::WindowsInstaller => "nsis",
        PackageFormat::AppImage => "appimage",
        PackageFormat::Rpm => "rpm",
    }
}

fn is_web_url(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

#[cfg(test)]
mod tests {
    use super::*;

    const RELEASE_MANIFEST: &str = r#"{
        "version": "0.2.0",
        "notes": "* Faster previews\n* Fewer crashes",
        "pub_date": "2026-12-09T10:00:00Z",
        "platforms": {
            "macos-aarch64": {"url": "https://example.com/photorig-0.2.0-mac-arm64.app.tar.gz", "signature": "c2lnLWFwcA==", "format": "app"},
            "windows-x86_64": {"url": "https://example.com/photorig-0.2.0-win-x64.exe", "signature": "c2lnLW5zaXM=", "format": "nsis"},
            "linux-x86_64": {"url": "https://example.com/photorig-0.2.0-linux-x86_64.AppImage", "signature": "c2lnLWFwcGltYWdl\n", "format": "appimage"}
        },
        "macos-aarch64-dmg": {"url": "https://example.com/photorig-0.2.0-mac-arm64.dmg", "signature": "c2lnLWRtZw==", "format": "dmg"},
        "linux-x86_64-rpm": {"url": "https://example.com/photorig-0.2.0-linux-x86_64.rpm", "signature": "c2lnLXJwbQ==", "format": "rpm"}
    }"#;

    #[test]
    fn reads_the_version_notes_and_every_package_of_a_release() {
        let manifest = parse_manifest(RELEASE_MANIFEST).expect("the release manifest parses");
        assert_eq!(manifest.version, Version::new(0, 2, 0));
        assert_eq!(manifest.notes, "* Faster previews\n* Fewer crashes");
        assert_eq!(manifest.packages.len(), 5);
        let rpm = manifest
            .package(PackageFormat::Rpm)
            .expect("the rpm is listed");
        assert_eq!(
            rpm.url,
            "https://example.com/photorig-0.2.0-linux-x86_64.rpm"
        );
        assert_eq!(rpm.signature, "c2lnLXJwbQ==");
    }

    #[test]
    fn trims_the_newline_a_signature_file_may_end_with() {
        let manifest = parse_manifest(RELEASE_MANIFEST).expect("the release manifest parses");
        let appimage = manifest
            .package(PackageFormat::AppImage)
            .expect("the AppImage is listed");
        assert_eq!(appimage.signature, "c2lnLWFwcGltYWdl");
    }

    #[test]
    fn a_release_without_extra_packages_lists_only_the_platforms() {
        let manifest = parse_manifest(
            r#"{"version": "v0.3.0", "platforms": {
                "linux-x86_64": {"url": "https://example.com/a.AppImage", "signature": "c2ln", "format": "appimage"}
            }}"#,
        )
        .expect("a platforms-only manifest parses");
        assert_eq!(manifest.version, Version::new(0, 3, 0));
        assert_eq!(manifest.notes, "");
        assert!(manifest.package(PackageFormat::Rpm).is_none());
        assert!(manifest.package(PackageFormat::AppImage).is_some());
    }

    #[test]
    fn platforms_photorig_does_not_build_are_ignored() {
        let manifest = parse_manifest(
            r#"{"version": "0.3.0", "platforms": {
                "linux-aarch64": {"url": "https://example.com/a.AppImage", "signature": "c2ln", "format": "appimage"}
            }}"#,
        )
        .expect("an unknown platform is not an error");
        assert!(manifest.packages.is_empty());
    }

    #[test]
    fn a_package_in_the_wrong_format_is_malformed() {
        let result = parse_manifest(
            r#"{"version": "0.3.0", "platforms": {
                "windows-x86_64": {"url": "https://example.com/a.msi", "signature": "c2ln", "format": "wix"}
            }}"#,
        );
        assert!(matches!(result, Err(UpdateError::MalformedManifest { .. })));
    }

    #[test]
    fn a_package_url_that_is_not_a_web_address_is_malformed() {
        let result = parse_manifest(
            r#"{"version": "0.3.0", "linux-x86_64-rpm":
                {"url": "file:///etc/passwd", "signature": "c2ln", "format": "rpm"}}"#,
        );
        assert!(matches!(result, Err(UpdateError::MalformedManifest { .. })));
    }

    #[test]
    fn a_version_that_is_not_semver_is_malformed() {
        let result = parse_manifest(r#"{"version": "latest", "platforms": {}}"#);
        assert!(matches!(result, Err(UpdateError::MalformedManifest { .. })));
    }

    #[test]
    fn text_that_is_not_json_is_malformed() {
        let result = parse_manifest("<html>rate limited</html>");
        assert!(matches!(result, Err(UpdateError::MalformedManifest { .. })));
    }
}
