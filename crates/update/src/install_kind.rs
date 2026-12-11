use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::UpdateError;
use crate::manifest::PackageFormat;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallKind {
    MacApp {
        bundle: PathBuf,
        executable: PathBuf,
    },
    MacDiskImage,
    WindowsInstaller,
    AppImage {
        file: PathBuf,
    },
    Rpm {
        executable: PathBuf,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum InstallStep {
    ReplaceMacApp {
        bundle: PathBuf,
        executable: PathBuf,
    },
    OpenDiskImage,
    RunWindowsInstaller,
    ReplaceAppImage {
        file: PathBuf,
    },
    InstallRpm {
        executable: PathBuf,
    },
}

impl InstallStep {
    pub(crate) fn package_format(&self) -> PackageFormat {
        match self {
            InstallStep::ReplaceMacApp { .. } => PackageFormat::MacApp,
            InstallStep::OpenDiskImage => PackageFormat::MacDiskImage,
            InstallStep::RunWindowsInstaller => PackageFormat::WindowsInstaller,
            InstallStep::ReplaceAppImage { .. } => PackageFormat::AppImage,
            InstallStep::InstallRpm { .. } => PackageFormat::Rpm,
        }
    }
}

impl InstallKind {
    pub(crate) fn install_steps_in_preference_order(&self) -> Vec<InstallStep> {
        match self {
            InstallKind::MacApp { bundle, executable } => vec![
                InstallStep::ReplaceMacApp {
                    bundle: bundle.clone(),
                    executable: executable.clone(),
                },
                InstallStep::OpenDiskImage,
            ],
            InstallKind::MacDiskImage => vec![InstallStep::OpenDiskImage],
            InstallKind::WindowsInstaller => vec![InstallStep::RunWindowsInstaller],
            InstallKind::AppImage { file } => {
                vec![InstallStep::ReplaceAppImage { file: file.clone() }]
            }
            InstallKind::Rpm { executable } => vec![InstallStep::InstallRpm {
                executable: executable.clone(),
            }],
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct RunningProgram<'a> {
    pub(crate) os: &'a str,
    pub(crate) arch: &'a str,
    pub(crate) appimage: Option<&'a Path>,
    pub(crate) appdir: Option<&'a Path>,
    pub(crate) executable: &'a Path,
}

pub fn install_kind_for_this_computer() -> Result<InstallKind, UpdateError> {
    let executable = std::env::current_exe().map_err(UpdateError::ExecutableUnknown)?;
    let appimage = non_empty_environment_path("APPIMAGE");
    let appdir = non_empty_environment_path("APPDIR");
    let running = RunningProgram {
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        appimage: appimage.as_deref(),
        appdir: appdir.as_deref(),
        executable: &executable,
    };
    choose_install_kind(running).ok_or(UpdateError::UnsupportedComputer)
}

pub(crate) fn choose_install_kind(running: RunningProgram) -> Option<InstallKind> {
    match (running.os, running.arch) {
        ("macos", "aarch64") => Some(mac_install_kind(running.executable)),
        ("windows", "x86_64") => Some(InstallKind::WindowsInstaller),
        ("linux", "x86_64") => Some(linux_install_kind(running)),
        _ => None,
    }
}

fn mac_install_kind(executable: &Path) -> InstallKind {
    match enclosing_app_bundle(executable) {
        Some(bundle) => InstallKind::MacApp {
            bundle,
            executable: executable.to_path_buf(),
        },
        None => InstallKind::MacDiskImage,
    }
}

fn enclosing_app_bundle(executable: &Path) -> Option<PathBuf> {
    let macos_folder = executable.parent()?;
    let contents_folder = macos_folder.parent()?;
    let bundle = contents_folder.parent()?;
    let is_bundle_layout = macos_folder.file_name()? == "MacOS"
        && contents_folder.file_name()? == "Contents"
        && bundle.extension()? == "app";
    is_bundle_layout.then(|| bundle.to_path_buf())
}

const DELETED_EXECUTABLE_SUFFIX: &str = " (deleted)";

fn without_deleted_marker(executable: &Path) -> PathBuf {
    executable
        .to_str()
        .and_then(|text| text.strip_suffix(DELETED_EXECUTABLE_SUFFIX))
        .map_or_else(|| executable.to_path_buf(), PathBuf::from)
}

fn linux_install_kind(running: RunningProgram) -> InstallKind {
    let executable = without_deleted_marker(running.executable);
    match (running.appimage, running.appdir) {
        (Some(appimage), Some(appdir)) if is_strictly_inside(&executable, appdir) => {
            InstallKind::AppImage {
                file: appimage.to_path_buf(),
            }
        }
        _ => InstallKind::Rpm { executable },
    }
}

fn is_strictly_inside(path: &Path, folder: &Path) -> bool {
    if !path.is_absolute() || !folder.is_absolute() {
        return false;
    }
    let path = lexically_normal(path);
    let folder = lexically_normal(folder);
    path != folder && path.starts_with(&folder)
}

fn lexically_normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other),
        }
    }
    normal
}

fn non_empty_environment_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(|value: OsString| PathBuf::from(value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn linux(
        appimage: Option<&str>,
        appdir: Option<&str>,
        executable: &str,
    ) -> Option<InstallKind> {
        choose_install_kind(RunningProgram {
            os: "linux",
            arch: "x86_64",
            appimage: appimage.map(Path::new),
            appdir: appdir.map(Path::new),
            executable: Path::new(executable),
        })
    }

    fn mac(executable: &str) -> Option<InstallKind> {
        choose_install_kind(RunningProgram {
            os: "macos",
            arch: "aarch64",
            appimage: None,
            appdir: None,
            executable: Path::new(executable),
        })
    }

    #[test]
    #[cfg(unix)]
    fn an_appimage_run_updates_the_appimage_file() {
        assert_eq!(
            linux(
                Some("/home/me/Apps/photorig.AppImage"),
                Some("/tmp/.mount_photorABC"),
                "/tmp/.mount_photorABC/usr/bin/photorig"
            ),
            Some(InstallKind::AppImage {
                file: PathBuf::from("/home/me/Apps/photorig.AppImage")
            })
        );
    }

    #[test]
    #[cfg(unix)]
    fn appimage_variables_inherited_by_an_installed_copy_are_ignored() {
        assert_eq!(
            linux(
                Some("/home/me/Apps/other.AppImage"),
                Some("/tmp/.mount_otherXYZ"),
                "/usr/bin/photorig"
            ),
            Some(InstallKind::Rpm {
                executable: PathBuf::from("/usr/bin/photorig")
            })
        );
    }

    #[test]
    #[cfg(unix)]
    fn a_path_that_climbs_out_of_the_appimage_folder_is_not_inside_it() {
        assert_eq!(
            linux(
                Some("/home/me/photorig.AppImage"),
                Some("/tmp/.mount_photorABC"),
                "/tmp/.mount_photorABC/../photorig"
            ),
            Some(InstallKind::Rpm {
                executable: PathBuf::from("/tmp/.mount_photorABC/../photorig")
            })
        );
    }

    #[test]
    #[cfg(unix)]
    fn a_folder_with_a_similar_name_is_not_the_appimage_folder() {
        assert!(matches!(
            linux(
                Some("/home/me/photorig.AppImage"),
                Some("/tmp/.mount_photor"),
                "/tmp/.mount_photorABC/usr/bin/photorig"
            ),
            Some(InstallKind::Rpm { .. })
        ));
    }

    #[test]
    #[cfg(unix)]
    fn only_one_appimage_variable_means_an_rpm_install() {
        assert!(matches!(
            linux(
                Some("/home/me/photorig.AppImage"),
                None,
                "/usr/bin/photorig"
            ),
            Some(InstallKind::Rpm { .. })
        ));
        assert!(matches!(
            linux(
                None,
                Some("/tmp/.mount_photorABC"),
                "/tmp/.mount_photorABC/usr/bin/photorig"
            ),
            Some(InstallKind::Rpm { .. })
        ));
    }

    #[test]
    #[cfg(unix)]
    fn an_rpm_replaced_while_running_still_relaunches_the_installed_path() {
        assert_eq!(
            linux(None, None, "/usr/bin/photorig (deleted)"),
            Some(InstallKind::Rpm {
                executable: PathBuf::from("/usr/bin/photorig")
            })
        );
    }

    #[test]
    #[cfg(unix)]
    fn an_appimage_replaced_while_running_is_still_recognised() {
        assert_eq!(
            linux(
                Some("/home/me/Apps/photorig.AppImage"),
                Some("/tmp/.mount_photorABC"),
                "/tmp/.mount_photorABC/usr/bin/photorig (deleted)"
            ),
            Some(InstallKind::AppImage {
                file: PathBuf::from("/home/me/Apps/photorig.AppImage")
            })
        );
    }

    #[test]
    fn the_deleted_marker_is_removed_only_from_the_end_of_a_path() {
        assert_eq!(
            without_deleted_marker(Path::new("/usr/bin/photorig (deleted)")),
            PathBuf::from("/usr/bin/photorig")
        );
        assert_eq!(
            without_deleted_marker(Path::new("/opt/photo (deleted)/photorig")),
            PathBuf::from("/opt/photo (deleted)/photorig")
        );
        assert_eq!(
            without_deleted_marker(Path::new("/usr/bin/photorig")),
            PathBuf::from("/usr/bin/photorig")
        );
    }

    #[test]
    fn a_mac_app_bundle_is_replaced_in_place() {
        assert_eq!(
            mac("/Applications/PhotoRig.app/Contents/MacOS/photorig"),
            Some(InstallKind::MacApp {
                bundle: PathBuf::from("/Applications/PhotoRig.app"),
                executable: PathBuf::from("/Applications/PhotoRig.app/Contents/MacOS/photorig"),
            })
        );
    }

    #[test]
    fn a_mac_binary_outside_a_bundle_gets_the_disk_image() {
        assert_eq!(
            mac("/usr/local/bin/photorig"),
            Some(InstallKind::MacDiskImage)
        );
    }

    #[test]
    fn windows_runs_the_installer() {
        let kind = choose_install_kind(RunningProgram {
            os: "windows",
            arch: "x86_64",
            appimage: None,
            appdir: None,
            executable: Path::new(r"C:\Program Files\PhotoRig\photorig.exe"),
        });
        assert_eq!(kind, Some(InstallKind::WindowsInstaller));
    }

    #[test]
    fn computers_without_a_release_build_get_nothing() {
        let intel_mac = RunningProgram {
            os: "macos",
            arch: "x86_64",
            appimage: None,
            appdir: None,
            executable: Path::new("/Applications/PhotoRig.app/Contents/MacOS/photorig"),
        };
        let arm_linux = RunningProgram {
            os: "linux",
            arch: "aarch64",
            ..intel_mac
        };
        assert_eq!(choose_install_kind(intel_mac), None);
        assert_eq!(choose_install_kind(arm_linux), None);
    }

    #[test]
    fn a_mac_app_falls_back_to_the_disk_image() {
        let kind = InstallKind::MacApp {
            bundle: PathBuf::from("/Applications/PhotoRig.app"),
            executable: PathBuf::from("/Applications/PhotoRig.app/Contents/MacOS/photorig"),
        };
        let formats: Vec<_> = kind
            .install_steps_in_preference_order()
            .iter()
            .map(InstallStep::package_format)
            .collect();
        assert_eq!(
            formats,
            [PackageFormat::MacApp, PackageFormat::MacDiskImage]
        );
    }
}
