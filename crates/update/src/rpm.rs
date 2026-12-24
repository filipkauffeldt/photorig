use std::ffi::OsString;
use std::iter::once;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

use photorig_core::Channel;

use crate::UpdateError;
use crate::install::install_failure;
use crate::self_test::self_test_runs_as_root;

const PKEXEC_DISMISSED: i32 = 126;
const PKEXEC_NOT_AUTHORISED: i32 = 127;
// Switching Dev builds can mean installing an older one, which rpm's own tools refuse unasked.
const MAY_INSTALL_OLDER: bool = matches!(Channel::CURRENT, Channel::Dev);
const SYSTEM_PROGRAM_FOLDERS: [&str; 4] = ["/usr/bin", "/usr/sbin", "/bin", "/sbin"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PackageManager {
    Dnf(PathBuf),
    Zypper(PathBuf),
    Rpm(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Elevation {
    Pkexec(PathBuf),
    AlreadyRoot,
}

pub(crate) fn install_rpm_with_package_manager(rpm: &Path) -> Result<(), UpdateError> {
    let package_manager = find_package_manager(find_system_program)
        .ok_or(UpdateError::InstallerMissing { program: "dnf" })?;
    let elevation = elevation_for_this_run()?;
    let command_line = elevated_command_line(&elevation, &package_manager, rpm);
    let status = command_from(&command_line)
        .status()
        .map_err(install_failure)?;
    check_package_manager_status(status, &package_manager)
}

pub(crate) fn elevated_command_line(
    elevation: &Elevation,
    manager: &PackageManager,
    rpm: &Path,
) -> Vec<OsString> {
    let package_manager_command = package_manager_arguments(manager, rpm);
    match elevation {
        Elevation::Pkexec(pkexec) => once(pkexec.as_os_str().to_owned())
            .chain(package_manager_command)
            .collect(),
        Elevation::AlreadyRoot => package_manager_command,
    }
}

fn elevation_for_this_run() -> Result<Elevation, UpdateError> {
    match self_test_runs_as_root() {
        true => Ok(Elevation::AlreadyRoot),
        false => find_system_program("pkexec")
            .map(Elevation::Pkexec)
            .ok_or(UpdateError::InstallerMissing { program: "pkexec" }),
    }
}

fn command_from(command_line: &[OsString]) -> Command {
    let (program, arguments) = command_line
        .split_first()
        .expect("a command line always starts with the package manager");
    let mut command = Command::new(program);
    command.args(arguments);
    command
}

pub(crate) fn find_package_manager(
    find_program: impl Fn(&str) -> Option<PathBuf>,
) -> Option<PackageManager> {
    find_program("dnf")
        .map(PackageManager::Dnf)
        .or_else(|| find_program("zypper").map(PackageManager::Zypper))
        .or_else(|| find_program("rpm").map(PackageManager::Rpm))
}

pub(crate) fn package_manager_arguments(manager: &PackageManager, rpm: &Path) -> Vec<OsString> {
    let (program, options, older): (&Path, &[&str], Option<&str>) = match manager {
        PackageManager::Dnf(program) => {
            (program, &["install", "--assumeyes", "--nogpgcheck"], None)
        }
        PackageManager::Zypper(program) => (
            program,
            &["--non-interactive", "install", "--allow-unsigned-rpm"],
            Some("--oldpackage"),
        ),
        PackageManager::Rpm(program) => (program, &["--upgrade"], Some("--oldpackage")),
    };
    once(program.as_os_str().to_owned())
        .chain(options.iter().map(OsString::from))
        .chain(older.filter(|_| MAY_INSTALL_OLDER).map(OsString::from))
        .chain(once(rpm.as_os_str().to_owned()))
        .collect()
}

fn check_package_manager_status(
    status: ExitStatus,
    manager: &PackageManager,
) -> Result<(), UpdateError> {
    match status.code() {
        Some(0) => Ok(()),
        Some(PKEXEC_DISMISSED | PKEXEC_NOT_AUTHORISED) => Err(UpdateError::AuthorisationRefused),
        code => Err(UpdateError::PackageManagerFailed {
            program: package_manager_name(manager).to_owned(),
            code: code.unwrap_or(-1),
        }),
    }
}

fn package_manager_name(manager: &PackageManager) -> &'static str {
    match manager {
        PackageManager::Dnf(_) => "dnf",
        PackageManager::Zypper(_) => "zypper",
        PackageManager::Rpm(_) => "rpm",
    }
}

fn find_system_program(name: &str) -> Option<PathBuf> {
    let folders = SYSTEM_PROGRAM_FOLDERS.map(Path::new);
    find_program_in_folders(name, &folders)
}

fn find_program_in_folders(name: &str, folders: &[&Path]) -> Option<PathBuf> {
    folders
        .iter()
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(available: &'static [&'static str]) -> impl Fn(&str) -> Option<PathBuf> {
        move |name| {
            available
                .contains(&name)
                .then(|| PathBuf::from(format!("/usr/bin/{name}")))
        }
    }

    #[test]
    fn a_program_outside_the_system_folders_is_not_found() {
        let system_folder = tempfile::tempdir().expect("temp dir");
        let user_folder = tempfile::tempdir().expect("temp dir");
        std::fs::write(user_folder.path().join("dnf"), b"").expect("write program");

        assert_eq!(
            find_program_in_folders("dnf", &[system_folder.path()]),
            None
        );
    }

    #[test]
    fn the_first_folder_with_the_program_wins() {
        let first_folder = tempfile::tempdir().expect("temp dir");
        let second_folder = tempfile::tempdir().expect("temp dir");
        let first_program = first_folder.path().join("dnf");
        std::fs::write(&first_program, b"").expect("write program");
        std::fs::write(second_folder.path().join("dnf"), b"").expect("write program");

        assert_eq!(
            find_program_in_folders("dnf", &[first_folder.path(), second_folder.path()]),
            Some(first_program)
        );
    }

    #[test]
    fn dnf_is_preferred_when_present() {
        assert_eq!(
            find_package_manager(programs(&["rpm", "zypper", "dnf"])),
            Some(PackageManager::Dnf(PathBuf::from("/usr/bin/dnf")))
        );
    }

    #[test]
    fn zypper_is_used_on_systems_without_dnf() {
        assert_eq!(
            find_package_manager(programs(&["rpm", "zypper"])),
            Some(PackageManager::Zypper(PathBuf::from("/usr/bin/zypper")))
        );
    }

    #[test]
    fn plain_rpm_is_the_last_resort() {
        assert_eq!(
            find_package_manager(programs(&["rpm"])),
            Some(PackageManager::Rpm(PathBuf::from("/usr/bin/rpm")))
        );
        assert_eq!(find_package_manager(programs(&[])), None);
    }

    #[test]
    fn dnf_installs_the_verified_file_through_pkexec_without_asking() {
        let command_line = elevated_command_line(
            &Elevation::Pkexec(PathBuf::from("/usr/bin/pkexec")),
            &PackageManager::Dnf(PathBuf::from("/usr/bin/dnf")),
            Path::new("/tmp/photorig-update-x.rpm"),
        );
        assert_eq!(
            command_line,
            [
                "/usr/bin/pkexec",
                "/usr/bin/dnf",
                "install",
                "--assumeyes",
                "--nogpgcheck",
                "/tmp/photorig-update-x.rpm"
            ]
            .map(OsString::from)
        );
    }

    #[test]
    fn a_root_self_test_runs_the_package_manager_directly() {
        let command_line = elevated_command_line(
            &Elevation::AlreadyRoot,
            &PackageManager::Rpm(PathBuf::from("/usr/bin/rpm")),
            Path::new("/tmp/photorig-update-x.rpm"),
        );
        assert_eq!(
            command_line,
            ["/usr/bin/rpm", "--upgrade", "/tmp/photorig-update-x.rpm"].map(OsString::from)
        );
    }
}
