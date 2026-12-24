//! Which of the three apps a build is, and every name that keeps them apart.

use std::path::PathBuf;

/// Part of every Dev build's identity, which is how builds that update differently are left out. Goes
/// up when switching to a build made before a change, or back from it, would no longer work.
pub const DEV_UPDATER_FORMAT: u32 = 2;

/// The branch a local build was made from. Empty in the other channels.
pub const LOCAL_BRANCH: &str = env!("PHOTORIG_LOCAL_BRANCH");

const BRANCH_KINDS: [&str; 3] = ["feature/", "fix/", "chore/"];
// Keeps the folder name, with the hash after it, well inside what every file system takes.
const LONGEST_READABLE_FOLDER_NAME: usize = 40;
// 64-bit FNV-1a, from its specification: unlike std's hasher it never changes between builds.
const FNV_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0100_0000_01b3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    Release,
    Dev,
    Local,
}

impl Channel {
    /// The channel this build was compiled for, from `PHOTORIG_CHANNEL`.
    pub const CURRENT: Channel = match Channel::from_variable(option_env!("PHOTORIG_CHANNEL")) {
        Some(channel) => channel,
        None => panic!("PHOTORIG_CHANNEL must be release, dev or local"),
    };

    pub const fn from_variable(value: Option<&str>) -> Option<Channel> {
        let Some(value) = value else {
            return Some(Channel::Local);
        };
        match value.as_bytes() {
            b"release" => Some(Channel::Release),
            b"dev" => Some(Channel::Dev),
            b"local" => Some(Channel::Local),
            _ => None,
        }
    }

    pub const fn word(self) -> &'static str {
        match self {
            Channel::Release => "release",
            Channel::Dev => "dev",
            Channel::Local => "local",
        }
    }

    pub const fn app_name(self) -> &'static str {
        match self {
            Channel::Release => "PhotoRig",
            Channel::Dev => "PhotoRig Dev",
            Channel::Local => "PhotoRig Local",
        }
    }

    pub const fn app_id(self) -> &'static str {
        match self {
            Channel::Release => "app.photorig.PhotoRig",
            Channel::Dev => "app.photorig.PhotoRigDev",
            Channel::Local => "app.photorig.PhotoRigLocal",
        }
    }

    pub const fn keychain_service(self) -> &'static str {
        match self {
            Channel::Release => "photorig",
            Channel::Dev => "photorig-dev",
            Channel::Local => "photorig-local",
        }
    }

    pub const fn keychain_passphrase_service(self) -> &'static str {
        match self {
            Channel::Release => "photorig-passphrase",
            Channel::Dev => "photorig-dev-passphrase",
            Channel::Local => "photorig-local-passphrase",
        }
    }

    /// In the user's cache folder. All local branches share one.
    pub const fn cache_folder(self) -> &'static str {
        match self {
            Channel::Release => "photorig",
            Channel::Dev => "photorig-dev",
            Channel::Local => "photorig-local",
        }
    }

    pub const fn temporary_uploads_folder(self) -> &'static str {
        match self {
            Channel::Release => "photorig-uploads",
            Channel::Dev => "photorig-dev-uploads",
            Channel::Local => "photorig-local-uploads",
        }
    }

    /// Under the user's config folder and data folder. Each local branch has its own.
    pub fn data_folder(self, branch: &str) -> PathBuf {
        match self {
            Channel::Release => "photorig".into(),
            Channel::Dev => "photorig-dev".into(),
            Channel::Local => PathBuf::from("photorig-local").join(folder_name_of_branch(branch)),
        }
    }

    pub fn window_title(self, branch: &str) -> String {
        match self {
            Channel::Release | Channel::Dev => self.app_name().to_owned(),
            Channel::Local => format!("{} · {}", self.app_name(), without_its_kind(branch)),
        }
    }
}

/// `data_folder` of this build.
pub fn current_data_folder() -> PathBuf {
    Channel::CURRENT.data_folder(LOCAL_BRANCH)
}

fn without_its_kind(branch: &str) -> &str {
    BRANCH_KINDS
        .iter()
        .find_map(|kind| branch.strip_prefix(kind))
        .unwrap_or(branch)
}

// The hash of the whole name keeps apart branches that read alike: `fix/a` and `feature/a`, and
// names that differ only in case, which Windows and macOS would put in one folder.
fn folder_name_of_branch(branch: &str) -> String {
    let readable: String = without_its_kind(branch)
        .chars()
        .map(|character| match character.is_ascii_alphanumeric() {
            true => character.to_ascii_lowercase(),
            false => '-',
        })
        .take(LONGEST_READABLE_FOLDER_NAME)
        .collect();
    let hash = branch.bytes().fold(FNV_OFFSET_BASIS, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
    });
    format!("{readable}-{hash:016x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names_of(channel: Channel) -> [String; 8] {
        [
            channel.app_name().into(),
            channel.app_id().into(),
            channel.keychain_service().into(),
            channel.keychain_passphrase_service().into(),
            channel.cache_folder().into(),
            channel.temporary_uploads_folder().into(),
            channel
                .data_folder("main")
                .to_string_lossy()
                .replace('\\', "/"),
            channel.window_title("feature/crop-tool"),
        ]
    }

    #[test]
    fn each_channel_has_names_of_its_own() {
        assert_eq!(
            names_of(Channel::Release),
            [
                "PhotoRig",
                "app.photorig.PhotoRig",
                "photorig",
                "photorig-passphrase",
                "photorig",
                "photorig-uploads",
                "photorig",
                "PhotoRig",
            ]
        );
        assert_eq!(
            names_of(Channel::Dev),
            [
                "PhotoRig Dev",
                "app.photorig.PhotoRigDev",
                "photorig-dev",
                "photorig-dev-passphrase",
                "photorig-dev",
                "photorig-dev-uploads",
                "photorig-dev",
                "PhotoRig Dev",
            ]
        );
        assert_eq!(
            names_of(Channel::Local),
            [
                "PhotoRig Local",
                "app.photorig.PhotoRigLocal",
                "photorig-local",
                "photorig-local-passphrase",
                "photorig-local",
                "photorig-local-uploads",
                "photorig-local/main-1f5962a2ce9803c8",
                "PhotoRig Local · crop-tool",
            ]
        );
    }

    #[test]
    fn a_build_without_the_variable_is_local_and_an_unknown_value_is_no_channel() {
        assert_eq!(Channel::from_variable(None), Some(Channel::Local));
        for channel in [Channel::Release, Channel::Dev, Channel::Local] {
            assert_eq!(Channel::from_variable(Some(channel.word())), Some(channel));
        }
        for unknown in ["", "Release", "nightly", "dev "] {
            assert_eq!(Channel::from_variable(Some(unknown)), None, "{unknown:?}");
        }
    }

    #[test]
    fn every_branch_gets_a_bounded_folder_name_of_its_own_that_any_system_takes() {
        let long = "feature/".to_owned() + &"long-".repeat(60);
        let branches = [
            "feature/crop-tool",
            "fix/crop-tool",
            "crop-tool",
            "Crop-Tool",
            "crop/tool",
            "crop.tool",
            "åäö",
            "con",
            &long,
            &(long.clone() + "er"),
        ];

        let folders: Vec<String> = branches
            .iter()
            .map(|branch| folder_name_of_branch(branch))
            .collect();

        for (position, folder) in folders.iter().enumerate() {
            assert!(
                folder.len() <= LONGEST_READABLE_FOLDER_NAME + 17,
                "{folder}"
            );
            assert!(
                folder
                    .chars()
                    .all(|character| character.is_ascii_lowercase()
                        || character.is_ascii_digit()
                        || character == '-'),
                "{folder}"
            );
            assert!(!folders[..position].contains(folder), "{folder}");
        }
        assert!(folders[0].starts_with("crop-tool-"));
    }
}
