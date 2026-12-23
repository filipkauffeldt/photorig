use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const PHOTO_FOLDER: &str = "DCIM";

// Where cameras record clips outside DCIM. A trailing `*` stands for the rest of a numbered name.
const CLIP_FOLDERS: [&str; 8] = [
    // Sony XAVC S on SD and on CFexpress Type A: Sony help guides, ilc/2380 "import" and
    // pro/z200nx800 "proxy recording"
    "PRIVATE/M4ROOT/CLIP",
    "M4ROOT/CLIP",
    // Sony XAVC in MXF, placed the same two ways: pro/z200nx800 "proxy recording"
    "PRIVATE/XDROOT/Clip",
    "XDROOT/Clip",
    // AVCHD: CatDV "Camera formats, containers, and codecs"
    "PRIVATE/AVCHD/BDMV/STREAM",
    // Canon XF-HEVC S, XF-AVC S and RAW: Canon manuals C017, C018, C022 "folder settings"
    "XFVC/REEL_*",
    "CRM/REEL_*",
    // Canon XF in MXF: CatDV "Camera formats, containers, and codecs"
    "CONTENTS/CLIPS*",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Takes {
    EveryFile,
    // What lies beside clips is the camera's own index: XML, thumbnails, clip information.
    ClipsOnly,
}

#[derive(Debug)]
pub(crate) struct FolderToWalk {
    pub(crate) path: PathBuf,
    pub(crate) takes: Takes,
}

pub(crate) fn folders_to_walk(card_root: &Path) -> io::Result<Vec<FolderToWalk>> {
    let mut folders = camera_folders(card_root)?;
    if folders.is_empty() {
        folders.push(FolderToWalk {
            path: card_root.to_owned(),
            takes: Takes::EveryFile,
        });
    }
    Ok(folders)
}

pub(crate) fn camera_folders(card_root: &Path) -> io::Result<Vec<FolderToWalk>> {
    let photo_folders = folders_matching(card_root, PHOTO_FOLDER)?;
    let mut folders: Vec<FolderToWalk> = photo_folders
        .into_iter()
        .map(|path| FolderToWalk {
            path,
            takes: Takes::EveryFile,
        })
        .collect();
    for pattern in CLIP_FOLDERS {
        let clip_folders = folders_matching(card_root, pattern)?;
        folders.extend(clip_folders.into_iter().map(|path| FolderToWalk {
            path,
            takes: Takes::ClipsOnly,
        }));
    }
    Ok(folders)
}

// Exact names are asked for rather than listed: FAT and exFAT ignore letter case, and every
// mounted volume is asked again at each poll, however many entries its root has.
fn folders_matching(card_root: &Path, pattern: &str) -> io::Result<Vec<PathBuf>> {
    match pattern.strip_suffix('*') {
        Some(numbered) => numbered_folders(card_root, numbered),
        None => {
            let folder = folder_at(card_root, pattern);
            Ok(folder.is_dir().then_some(folder).into_iter().collect())
        }
    }
}

fn numbered_folders(card_root: &Path, pattern_start: &str) -> io::Result<Vec<PathBuf>> {
    let (parent, name_start) = pattern_start
        .rsplit_once('/')
        .expect("a numbered folder lies in a named one");
    let parent = folder_at(card_root, parent);
    if !parent.is_dir() {
        return Ok(Vec::new());
    }
    let mut folders = Vec::new();
    for entry in fs::read_dir(parent)? {
        let entry = entry?;
        let is_numbered = entry.file_name().to_string_lossy().starts_with(name_start);
        if is_numbered && entry.path().is_dir() {
            folders.push(entry.path());
        }
    }
    Ok(folders)
}

fn folder_at(card_root: &Path, names: &str) -> PathBuf {
    let mut folder = card_root.to_owned();
    folder.extend(names.split('/'));
    folder
}
