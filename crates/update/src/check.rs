use semver::Version;

use crate::UpdateError;
use crate::feed::UpdateFeed;
use crate::http::fetch_manifest_text;
use crate::install_kind::{InstallKind, InstallStep};
use crate::manifest::{PackageLink, ReleaseManifest, parse_manifest};
use crate::version::{is_offered_update, release_version_of_this_build};

#[derive(Clone, Debug)]
pub enum UpdateCheck {
    UpToDate,
    Available(Box<AvailableUpdate>),
}

#[derive(Clone, Debug)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: String,
    pub(crate) package: Package,
    pub(crate) disk_image_fallback: Option<Package>,
}

impl AvailableUpdate {
    pub fn has_disk_image_fallback(&self) -> bool {
        self.disk_image_fallback.is_some()
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Package {
    pub(crate) link: PackageLink,
    pub(crate) step: InstallStep,
}

pub fn check_for_update(
    feed: &UpdateFeed,
    running_version: &str,
    install_kind: &InstallKind,
) -> Result<UpdateCheck, UpdateError> {
    let running = release_version_of_this_build(running_version)?;
    let manifest_text = fetch_manifest_text(feed.manifest_url())?;
    let manifest = parse_manifest(&manifest_text)?;
    decide_update(&running, &manifest, install_kind)
}

pub(crate) fn decide_update(
    running: &Version,
    manifest: &ReleaseManifest,
    install_kind: &InstallKind,
) -> Result<UpdateCheck, UpdateError> {
    match is_offered_update(running, &manifest.version) {
        true => available_update(manifest, install_kind)
            .map(|update| UpdateCheck::Available(Box::new(update))),
        false => Ok(UpdateCheck::UpToDate),
    }
}

pub(crate) fn available_update(
    manifest: &ReleaseManifest,
    install_kind: &InstallKind,
) -> Result<AvailableUpdate, UpdateError> {
    let mut packages = packages_for_this_computer(manifest, install_kind).into_iter();
    let Some(package) = packages.next() else {
        return Err(UpdateError::NoPackageForThisComputer {
            version: manifest.version.to_string(),
        });
    };
    Ok(AvailableUpdate {
        version: manifest.version.to_string(),
        notes: manifest.notes.clone(),
        package,
        disk_image_fallback: packages.next(),
    })
}

fn packages_for_this_computer(
    manifest: &ReleaseManifest,
    install_kind: &InstallKind,
) -> Vec<Package> {
    install_kind
        .install_steps_in_preference_order()
        .into_iter()
        .filter_map(|step| {
            manifest.package(step.package_format()).map(|link| Package {
                link: link.clone(),
                step,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::manifest::PackageFormat;

    fn manifest(version: &str, formats: &[PackageFormat]) -> ReleaseManifest {
        ReleaseManifest {
            version: Version::parse(version).expect("test versions parse"),
            notes: "notes".to_owned(),
            packages: formats
                .iter()
                .map(|format| PackageLink {
                    format: *format,
                    url: format!("https://example.com/{format:?}"),
                    signature: "c2ln".to_owned(),
                    expected: None,
                })
                .collect(),
        }
    }

    fn running(version: &str) -> Version {
        Version::parse(version).expect("test versions parse")
    }

    fn mac_app() -> InstallKind {
        InstallKind::MacApp {
            bundle: PathBuf::from("/Applications/PhotoRig.app"),
            executable: PathBuf::from("/Applications/PhotoRig.app/Contents/MacOS/photorig"),
        }
    }

    #[test]
    fn a_newer_release_with_a_package_for_this_computer_is_available() {
        let release = manifest("0.2.0", &[PackageFormat::WindowsInstaller]);
        let check = decide_update(&running("0.1.0"), &release, &InstallKind::WindowsInstaller)
            .expect("the decision succeeds");
        let UpdateCheck::Available(update) = check else {
            panic!("expected an update, got {check:?}");
        };
        assert_eq!(update.version, "0.2.0");
        assert_eq!(update.notes, "notes");
        assert_eq!(update.package.step, InstallStep::RunWindowsInstaller);
        assert!(update.disk_image_fallback.is_none());
    }

    #[test]
    fn the_same_release_is_up_to_date_even_without_a_package() {
        let release = manifest("0.1.0", &[]);
        let check = decide_update(&running("0.1.0"), &release, &InstallKind::WindowsInstaller);
        assert!(matches!(check, Ok(UpdateCheck::UpToDate)));
    }

    #[test]
    fn a_newer_release_without_a_package_for_this_computer_is_an_error() {
        let release = manifest("0.2.0", &[PackageFormat::WindowsInstaller]);
        let check = decide_update(
            &running("0.1.0"),
            &release,
            &InstallKind::Rpm {
                executable: PathBuf::from("/usr/bin/photorig"),
            },
        );
        assert!(matches!(
            check,
            Err(UpdateError::NoPackageForThisComputer { .. })
        ));
    }

    #[test]
    fn a_mac_app_update_keeps_the_disk_image_as_a_fallback() {
        let release = manifest(
            "0.2.0",
            &[PackageFormat::MacApp, PackageFormat::MacDiskImage],
        );
        let Ok(UpdateCheck::Available(update)) =
            decide_update(&running("0.1.0"), &release, &mac_app())
        else {
            panic!("expected an update");
        };
        assert_eq!(update.package.link.format, PackageFormat::MacApp);
        let fallback = update.disk_image_fallback.expect("the dmg is the fallback");
        assert_eq!(fallback.step, InstallStep::OpenDiskImage);
    }

    #[test]
    fn a_mac_release_without_the_app_archive_offers_the_disk_image() {
        let release = manifest("0.2.0", &[PackageFormat::MacDiskImage]);
        let Ok(UpdateCheck::Available(update)) =
            decide_update(&running("0.1.0"), &release, &mac_app())
        else {
            panic!("expected an update");
        };
        assert_eq!(update.package.step, InstallStep::OpenDiskImage);
        assert!(update.disk_image_fallback.is_none());
    }
}
