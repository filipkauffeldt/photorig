use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use photorig_update::{DevIdentity, DevSource, LARGEST_DEV_FILE};

use crate::error::PublishError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    MacApp,
    Dmg,
    Nsis,
    AppImage,
    Rpm,
}

impl Format {
    pub(crate) const ALL: [Format; 5] = [
        Format::MacApp,
        Format::Dmg,
        Format::Nsis,
        Format::AppImage,
        Format::Rpm,
    ];

    // The names the list shares with the release manifest.
    pub(crate) fn name_in_list(self) -> &'static str {
        match self {
            Format::MacApp => "app",
            Format::Dmg => "dmg",
            Format::Nsis => "nsis",
            Format::AppImage => "appimage",
            Format::Rpm => "rpm",
        }
    }

    // As `.github/workflows/build-packages.yml` ends the file names.
    pub(crate) fn file_name_end(self) -> &'static str {
        match self {
            Format::MacApp => "mac-arm64.app.tar.gz",
            Format::Dmg => "mac-arm64.dmg",
            Format::Nsis => "win-x64.exe",
            Format::AppImage => "linux-x86_64.AppImage",
            Format::Rpm => "linux-x86_64.rpm",
        }
    }

    /// A file name from a build's artifact is taken only if it is one of these and nothing else.
    pub(crate) fn of(file_name: &str) -> Option<Self> {
        let is_plain = file_name
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "._-".contains(character));
        Self::ALL.into_iter().find(|format| {
            is_plain
                && file_name.starts_with("photorig-dev-")
                && file_name.ends_with(&format!("-{}", format.file_name_end()))
        })
    }
}

#[derive(Debug)]
pub(crate) struct Installer {
    pub(crate) format: Format,
    pub(crate) path: PathBuf,
}

/// The installers in a folder and the folders in it.
pub(crate) fn installers_in(folder: &Path) -> Result<Vec<Installer>, PublishError> {
    let mut installers = Vec::new();
    for entry in std::fs::read_dir(folder).map_err(PublishError::file(folder))? {
        let path = entry.map_err(PublishError::file(folder))?.path();
        if path.is_dir() {
            installers.extend(installers_in(&path)?);
            continue;
        }
        let name = path.file_name().and_then(|name| name.to_str());
        let format = name
            .and_then(Format::of)
            .ok_or_else(|| PublishError::UnknownInstaller(path.clone()))?;
        installers.push(Installer { format, path });
    }
    Ok(installers)
}

/// Whether there is exactly one installer of each kind.
pub(crate) fn are_one_of_each(installers: &[Installer]) -> bool {
    installers.len() == Format::ALL.len()
        && (Format::ALL.iter()).all(|&format| {
            installers
                .iter()
                .any(|installer| installer.format == format)
        })
}

/// The identity all of them carry, which has to be a build of this source at this commit.
pub(crate) fn identity_of(
    installers: &[Installer],
    source: DevSource,
    commit: &str,
) -> Result<DevIdentity, PublishError> {
    let mut shared: Option<DevIdentity> = None;
    for installer in installers {
        let identity = DevIdentity::found_in(&program_in(installer)?).filter(|identity| {
            identity.source == source
                && identity.commit == commit
                && shared.as_ref().is_none_or(|shared| shared == identity)
        });
        shared = Some(identity.ok_or_else(|| PublishError::WrongBuild {
            path: installer.path.clone(),
            expected: format!("{source} at {commit}"),
        })?);
    }
    shared.ok_or(PublishError::NoInstallers)
}

// The app inside the installer, unpacked without running anything from it.
fn program_in(installer: &Installer) -> Result<Vec<u8>, PublishError> {
    let path = &installer.path;
    match installer.format {
        Format::MacApp => output_of(
            "tar",
            Command::new("tar")
                .arg("-xzOf")
                .arg(path)
                .arg("PhotoRig Dev.app/Contents/MacOS/photorig-dev"),
        ),
        Format::Dmg => output_of(
            "7z",
            Command::new("7z")
                .args(["x", "-so"])
                .arg(path)
                .arg("PhotoRig Dev/PhotoRig Dev.app/Contents/MacOS/photorig-dev"),
        ),
        Format::Nsis => output_of(
            "7z",
            Command::new("7z")
                .args(["x", "-so"])
                .arg(path)
                .arg("photorig-dev.exe"),
        ),
        Format::AppImage => output_of(
            "unsquashfs",
            Command::new("unsquashfs")
                .arg("-o")
                .arg(squashfs_offset_of(path)?.to_string())
                .arg("-cat")
                .arg(path)
                .arg("usr/bin/photorig-dev"),
        ),
        Format::Rpm => program_in_rpm(path),
    }
}

fn program_in_rpm(path: &Path) -> Result<Vec<u8>, PublishError> {
    let failed = |error: std::io::Error| PublishError::Command {
        program: "rpm2cpio",
        reason: error.to_string(),
    };
    let mut archive = Command::new("rpm2cpio")
        .arg(path)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(failed)?;
    let archived = archive.stdout.take().expect("the output is piped");
    let program = output_of(
        "cpio",
        Command::new("cpio")
            .args(["-i", "--quiet", "--to-stdout", "./usr/bin/photorig-dev"])
            .stdin(archived),
    );
    archive.wait().map_err(failed)?;
    program
}

fn output_of(program: &'static str, command: &mut Command) -> Result<Vec<u8>, PublishError> {
    let failed = |reason: String| PublishError::Command { program, reason };
    let mut running = command
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|error| failed(error.to_string()))?;
    let mut output = Vec::new();
    (running.stdout.take().expect("the output is piped"))
        .take(LARGEST_DEV_FILE)
        .read_to_end(&mut output)
        .map_err(|error| failed(error.to_string()))?;
    let status = running.wait().map_err(|error| failed(error.to_string()))?;
    match status.success() {
        true => Ok(output),
        false => Err(PublishError::Unreadable { program, status }),
    }
}

// An AppImage is its runtime, an ELF, with the file system right after it.
fn squashfs_offset_of(path: &Path) -> Result<u64, PublishError> {
    let mut header = [0; ELF_HEADER_BYTES];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::UnexpectedEof => PublishError::UnknownInstaller(path.to_owned()),
            _ => PublishError::file(path)(error),
        })?;
    end_of_elf(&header).ok_or_else(|| PublishError::UnknownInstaller(path.to_owned()))
}

const ELF_HEADER_BYTES: usize = 64;

// ELF-64 header: e_shoff at 0x28, e_shentsize at 0x3a, e_shnum at 0x3c. The section header table
// comes last in the file.
fn end_of_elf(header: &[u8; ELF_HEADER_BYTES]) -> Option<u64> {
    let is_little_endian_elf_64 = header.starts_with(&[0x7f, b'E', b'L', b'F', 2, 1]);
    let table_at = u64::from_le_bytes(header[0x28..0x30].try_into().ok()?);
    let entry_size = u16::from_le_bytes(header[0x3a..0x3c].try_into().ok()?);
    let entries = u16::from_le_bytes(header[0x3c..0x3e].try_into().ok()?);
    let table_size = u64::from(entry_size) * u64::from(entries);
    table_at
        .checked_add(table_size)
        .filter(|_| is_little_endian_elf_64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_dev_installers_names_are_taken() {
        for (name, expected) in [
            (
                "photorig-dev-0.0.0-dev.g5aa8edb-win-x64.exe",
                Some(Format::Nsis),
            ),
            (
                "photorig-dev-main-5aa8edb-7-mac-arm64.dmg",
                Some(Format::Dmg),
            ),
            (
                "photorig-dev-main-5aa8edb-7-mac-arm64.app.tar.gz",
                Some(Format::MacApp),
            ),
            (
                "photorig-dev-x-linux-x86_64.AppImage",
                Some(Format::AppImage),
            ),
            ("photorig-dev-x-linux-x86_64.rpm", Some(Format::Rpm)),
            ("photorig-0.3.0-win-x64.exe", None),
            ("photorig-dev-*-win-x64.exe", None),
            ("../photorig-dev-x-win-x64.exe", None),
            ("photorig-dev-x-win-x64.exe.sh", None),
        ] {
            assert_eq!(Format::of(name), expected, "{name}");
        }
    }

    #[test]
    fn an_appimage_too_short_to_be_one_leaves_out_only_its_own_build() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("photorig-dev-x-linux-x86_64.AppImage");
        std::fs::write(&path, b"\x7fELF").unwrap();

        let problem = squashfs_offset_of(&path).unwrap_err();

        assert!(problem.is_of_one_build(), "{problem}");
    }

    #[test]
    fn the_file_system_of_an_appimage_starts_where_its_runtime_ends() {
        let mut header = [0; ELF_HEADER_BYTES];
        header[..6].copy_from_slice(&[0x7f, b'E', b'L', b'F', 2, 1]);
        header[0x28..0x30].copy_from_slice(&942_712_u64.to_le_bytes());
        header[0x3a..0x3c].copy_from_slice(&64_u16.to_le_bytes());
        header[0x3c..0x3e].copy_from_slice(&30_u16.to_le_bytes());

        assert_eq!(end_of_elf(&header), Some(944_632));
        assert_eq!(end_of_elf(&[0; ELF_HEADER_BYTES]), None);
    }
}
