use std::fs;
use std::path::{Path, PathBuf};

use cull_core::CardId;
use xxhash_rust::xxh3::xxh3_64;

use crate::IngestError;
use crate::detect::{MountedVolume, mounted_volumes};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    id: CardId,
    identity: String,
    label: String,
    root: PathBuf,
}

impl Card {
    pub fn open(path: &Path) -> Result<Self, IngestError> {
        let root = fs::canonicalize(path)
            .ok()
            .filter(|root| root.is_dir())
            .ok_or_else(|| IngestError::NotAFolder(path.to_owned()))?;
        let card = match mounted_volumes()?
            .into_iter()
            .find(|volume| volume.mount_point == root)
        {
            Some(volume) => Self::from_volume(&volume),
            None => Self::from_folder(root),
        };
        Ok(card)
    }

    pub fn id(&self) -> CardId {
        self.id
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }

    pub(crate) fn from_volume(volume: &MountedVolume) -> Self {
        let label = folder_name(&volume.mount_point);
        let identity = match &volume.filesystem_uuid {
            Some(uuid) => format!("volume:{uuid}"),
            None => format!("volume:{label}:{}", volume.capacity),
        };
        Self::new(identity, label, volume.mount_point.clone())
    }

    fn from_folder(root: PathBuf) -> Self {
        let identity = format!("folder:{}", root.display());
        Self::new(identity, folder_name(&root), root)
    }

    fn new(identity: String, label: String, root: PathBuf) -> Self {
        let id = CardId(xxh3_64(identity.as_bytes()) as u32);
        Self {
            id,
            identity,
            label,
            root,
        }
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}
