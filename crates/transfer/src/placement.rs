use std::path::Path;

use crate::fingerprint::SourceFingerprint;
use crate::transport::Transport;
use crate::{IfExists, Result, TransferError};

const MOST_UNIQUE_NAME_ATTEMPTS: u32 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placement {
    pub(crate) file_name: String,
    pub(crate) part_path: String,
    pub(crate) final_path: String,
    pub(crate) old_path: String,
    pub(crate) replaces_existing_file: bool,
}

pub fn numbered_file_name(file_name: &str, attempt: u32) -> String {
    if attempt == 0 {
        return file_name.to_owned();
    }
    let path = Path::new(file_name);
    let stem = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    match path.extension() {
        Some(extension) => format!("{stem}_{attempt}.{}", extension.to_string_lossy()),
        None => format!("{stem}_{attempt}"),
    }
}

pub(crate) fn choose_placement(
    transport: &mut dyn Transport,
    remote_directory: &str,
    wanted_file_name: &str,
    if_exists: IfExists,
    source: &SourceFingerprint,
) -> Result<Option<Placement>> {
    let wanted = placement_named(remote_directory, wanted_file_name, source);
    let exists = transport.remote_file_size(&wanted.final_path)?.is_some();
    match (exists, if_exists) {
        (false, _) => Ok(Some(wanted)),
        (true, IfExists::Replace) => Ok(Some(Placement {
            replaces_existing_file: true,
            ..wanted
        })),
        (true, IfExists::Skip) => Ok(None),
        (true, IfExists::RenameUniquely) => {
            first_unused_placement(transport, remote_directory, wanted_file_name, source).map(Some)
        }
    }
}

fn first_unused_placement(
    transport: &mut dyn Transport,
    remote_directory: &str,
    wanted_file_name: &str,
    source: &SourceFingerprint,
) -> Result<Placement> {
    for attempt in 1..=MOST_UNIQUE_NAME_ATTEMPTS {
        let candidate = placement_named(
            remote_directory,
            &numbered_file_name(wanted_file_name, attempt),
            source,
        );
        if transport.remote_file_size(&candidate.final_path)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(TransferError::NoFreeRemoteName {
        file_name: wanted_file_name.to_owned(),
    })
}

pub(crate) fn placement_named(
    remote_directory: &str,
    file_name: &str,
    source: &SourceFingerprint,
) -> Placement {
    let (part_path, final_path) = remote_paths(remote_directory, file_name, source);
    Placement {
        file_name: file_name.to_owned(),
        old_path: format!("{final_path}.{}.old", source.as_str()),
        part_path,
        final_path,
        replaces_existing_file: false,
    }
}

pub(crate) fn remote_paths(
    remote_directory: &str,
    remote_file_name: &str,
    source: &SourceFingerprint,
) -> (String, String) {
    let directory = remote_directory.trim_end_matches('/');
    let prefix = match (directory.is_empty(), remote_directory.is_empty()) {
        (false, _) => format!("{directory}/"),
        (true, true) => String::new(),
        (true, false) => "/".to_owned(),
    };
    let final_path = format!("{prefix}{remote_file_name}");
    (format!("{final_path}.{}.part", source.as_str()), final_path)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs::File;

    use super::*;

    fn first_card() -> SourceFingerprint {
        SourceFingerprint::of_content(&b"first card"[..]).unwrap()
    }

    fn other_card() -> SourceFingerprint {
        SourceFingerprint::of_content(&b"other card"[..]).unwrap()
    }

    struct ServerWithFiles(HashSet<String>);

    impl Transport for ServerWithFiles {
        fn ensure_remote_directory(&mut self, _remote_directory: &str) -> Result<()> {
            Ok(())
        }

        fn remote_file_size(&mut self, remote_path: &str) -> Result<Option<u64>> {
            Ok(self.0.contains(remote_path).then_some(1))
        }

        fn upload_file(
            &mut self,
            _source: &mut File,
            _remote_path: &str,
            _offset: u64,
            _on_chunk: &mut dyn FnMut(u64) -> Result<()>,
        ) -> Result<()> {
            Ok(())
        }

        fn defer_cancel(&mut self) -> Result<()> {
            Ok(())
        }

        fn remove_file(&mut self, _remote_path: &str) -> Result<()> {
            Ok(())
        }

        fn rename_file(&mut self, _from: &str, _to: &str) -> Result<()> {
            Ok(())
        }
    }

    fn server_holding(paths: &[&str]) -> ServerWithFiles {
        ServerWithFiles(paths.iter().map(|path| (*path).to_owned()).collect())
    }

    #[test]
    fn a_free_name_is_used_as_it_is_whatever_the_policy() {
        let mut server = server_holding(&[]);

        for policy in [IfExists::Replace, IfExists::Skip, IfExists::RenameUniquely] {
            let placement = choose_placement(&mut server, "/in", "a.jpg", policy, &first_card())
                .unwrap()
                .unwrap();
            assert_eq!(placement.final_path, "/in/a.jpg");
            assert!(!placement.replaces_existing_file);
        }
    }

    #[test]
    fn replace_marks_the_existing_file_for_removal() {
        let mut server = server_holding(&["/in/a.jpg"]);

        let placement = choose_placement(
            &mut server,
            "/in",
            "a.jpg",
            IfExists::Replace,
            &first_card(),
        )
        .unwrap()
        .unwrap();

        assert_eq!(placement.final_path, "/in/a.jpg");
        assert!(placement.replaces_existing_file);
    }

    #[test]
    fn skip_places_nothing_when_the_file_is_there() {
        let mut server = server_holding(&["/in/a.jpg"]);

        let placement =
            choose_placement(&mut server, "/in", "a.jpg", IfExists::Skip, &first_card()).unwrap();

        assert_eq!(placement, None);
    }

    #[test]
    fn rename_uniquely_takes_the_first_numbered_name_that_is_free() {
        let mut server = server_holding(&["/in/a.jpg", "/in/a_1.jpg"]);

        let placement = choose_placement(
            &mut server,
            "/in",
            "a.jpg",
            IfExists::RenameUniquely,
            &first_card(),
        )
        .unwrap()
        .unwrap();

        assert_eq!(placement.file_name, "a_2.jpg");
        assert_eq!(
            placement.part_path,
            format!("/in/a_2.jpg.{}.part", first_card().as_str())
        );
    }

    #[test]
    fn remote_paths_put_the_file_in_the_remote_directory_with_a_part_suffix() {
        let (part_path, final_path) = remote_paths("/incoming/2026", "photo.NEF", &first_card());
        assert_eq!(
            part_path,
            format!("/incoming/2026/photo.NEF.{}.part", first_card().as_str())
        );
        assert_eq!(final_path, "/incoming/2026/photo.NEF");

        let (relative_part, relative_final) =
            remote_paths("incoming/2026", "photo.NEF", &first_card());
        assert_eq!(
            relative_part,
            format!("incoming/2026/photo.NEF.{}.part", first_card().as_str())
        );
        assert_eq!(relative_final, "incoming/2026/photo.NEF");

        let (bare_part, bare_final) = remote_paths("", "photo.NEF", &first_card());
        assert_eq!(
            bare_part,
            format!("photo.NEF.{}.part", first_card().as_str())
        );
        assert_eq!(bare_final, "photo.NEF");
    }

    #[test]
    fn the_part_name_differs_between_sources_that_share_a_remote_name() {
        let (first_part, first_final) = remote_paths("/incoming", "DSC_0001.NEF", &first_card());
        let (other_part, other_final) = remote_paths("/incoming", "DSC_0001.NEF", &other_card());

        assert_ne!(first_part, other_part);
        assert_eq!(first_final, other_final);
    }

    #[test]
    fn the_server_root_stays_the_root_and_an_empty_directory_stays_the_login_directory() {
        let (_, in_the_root) = remote_paths("/", "photo.NEF", &first_card());
        let (_, in_the_login_directory) = remote_paths("", "photo.NEF", &first_card());

        assert_eq!(in_the_root, "/photo.NEF");
        assert_eq!(in_the_login_directory, "photo.NEF");
    }

    #[test]
    fn a_trailing_slash_in_the_remote_directory_is_ignored() {
        let (part_path, _) = remote_paths("/incoming/", "photo.NEF", &first_card());
        assert_eq!(
            part_path,
            format!("/incoming/photo.NEF.{}.part", first_card().as_str())
        );
    }

    #[test]
    fn a_numbered_name_keeps_the_extension_and_a_bare_name_gains_a_suffix() {
        assert_eq!(numbered_file_name("a.NEF", 0), "a.NEF");
        assert_eq!(numbered_file_name("a.NEF", 3), "a_3.NEF");
        assert_eq!(numbered_file_name("notes", 2), "notes_2");
    }
}
