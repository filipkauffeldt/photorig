use std::path::Path;

use crate::transport::Transport;
use crate::{IfExists, Result, TransferError};

const MOST_UNIQUE_NAME_ATTEMPTS: u32 = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Placement {
    pub(crate) file_name: String,
    pub(crate) part_path: String,
    pub(crate) final_path: String,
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
) -> Result<Option<Placement>> {
    let wanted = placement_named(remote_directory, wanted_file_name);
    let exists = transport.remote_file_size(&wanted.final_path)?.is_some();
    match (exists, if_exists) {
        (false, _) => Ok(Some(wanted)),
        (true, IfExists::Replace) => Ok(Some(Placement {
            replaces_existing_file: true,
            ..wanted
        })),
        (true, IfExists::Skip) => Ok(None),
        (true, IfExists::RenameUniquely) => {
            first_unused_placement(transport, remote_directory, wanted_file_name).map(Some)
        }
    }
}

fn first_unused_placement(
    transport: &mut dyn Transport,
    remote_directory: &str,
    wanted_file_name: &str,
) -> Result<Placement> {
    for attempt in 1..=MOST_UNIQUE_NAME_ATTEMPTS {
        let candidate = placement_named(
            remote_directory,
            &numbered_file_name(wanted_file_name, attempt),
        );
        if transport.remote_file_size(&candidate.final_path)?.is_none() {
            return Ok(candidate);
        }
    }
    Err(TransferError::NoFreeRemoteName {
        file_name: wanted_file_name.to_owned(),
    })
}

fn placement_named(remote_directory: &str, file_name: &str) -> Placement {
    let (part_path, final_path) = remote_paths(remote_directory, file_name);
    Placement {
        file_name: file_name.to_owned(),
        part_path,
        final_path,
        replaces_existing_file: false,
    }
}

pub(crate) fn remote_paths(remote_directory: &str, remote_file_name: &str) -> (String, String) {
    let directory = remote_directory.trim_end_matches('/');
    let prefix = match (directory.is_empty(), remote_directory.is_empty()) {
        (false, _) => format!("{directory}/"),
        (true, true) => String::new(),
        (true, false) => "/".to_owned(),
    };
    let final_path = format!("{prefix}{remote_file_name}");
    (format!("{final_path}.part"), final_path)
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::fs::File;

    use super::*;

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
            let placement = choose_placement(&mut server, "/in", "a.jpg", policy)
                .unwrap()
                .unwrap();
            assert_eq!(placement.final_path, "/in/a.jpg");
            assert!(!placement.replaces_existing_file);
        }
    }

    #[test]
    fn replace_marks_the_existing_file_for_removal() {
        let mut server = server_holding(&["/in/a.jpg"]);

        let placement = choose_placement(&mut server, "/in", "a.jpg", IfExists::Replace)
            .unwrap()
            .unwrap();

        assert_eq!(placement.final_path, "/in/a.jpg");
        assert!(placement.replaces_existing_file);
    }

    #[test]
    fn skip_places_nothing_when_the_file_is_there() {
        let mut server = server_holding(&["/in/a.jpg"]);

        let placement = choose_placement(&mut server, "/in", "a.jpg", IfExists::Skip).unwrap();

        assert_eq!(placement, None);
    }

    #[test]
    fn rename_uniquely_takes_the_first_numbered_name_that_is_free() {
        let mut server = server_holding(&["/in/a.jpg", "/in/a_1.jpg"]);

        let placement = choose_placement(&mut server, "/in", "a.jpg", IfExists::RenameUniquely)
            .unwrap()
            .unwrap();

        assert_eq!(placement.file_name, "a_2.jpg");
        assert_eq!(placement.part_path, "/in/a_2.jpg.part");
    }

    #[test]
    fn remote_paths_put_the_file_in_the_remote_directory_with_a_part_suffix() {
        let (part_path, final_path) = remote_paths("/incoming/2026", "photo.NEF");
        assert_eq!(part_path, "/incoming/2026/photo.NEF.part");
        assert_eq!(final_path, "/incoming/2026/photo.NEF");

        let (relative_part, relative_final) = remote_paths("incoming/2026", "photo.NEF");
        assert_eq!(relative_part, "incoming/2026/photo.NEF.part");
        assert_eq!(relative_final, "incoming/2026/photo.NEF");

        let (bare_part, bare_final) = remote_paths("", "photo.NEF");
        assert_eq!(bare_part, "photo.NEF.part");
        assert_eq!(bare_final, "photo.NEF");
    }

    #[test]
    fn the_server_root_stays_the_root_and_an_empty_directory_stays_the_login_directory() {
        let (_, in_the_root) = remote_paths("/", "photo.NEF");
        let (_, in_the_login_directory) = remote_paths("", "photo.NEF");

        assert_eq!(in_the_root, "/photo.NEF");
        assert_eq!(in_the_login_directory, "photo.NEF");
    }

    #[test]
    fn a_trailing_slash_in_the_remote_directory_is_ignored() {
        let (part_path, _) = remote_paths("/incoming/", "photo.NEF");
        assert_eq!(part_path, "/incoming/photo.NEF.part");
    }

    #[test]
    fn a_numbered_name_keeps_the_extension_and_a_bare_name_gains_a_suffix() {
        assert_eq!(numbered_file_name("a.NEF", 0), "a.NEF");
        assert_eq!(numbered_file_name("a.NEF", 3), "a_3.NEF");
        assert_eq!(numbered_file_name("notes", 2), "notes_2");
    }
}
