use std::path::{Path, PathBuf};

use photorig_core::CardId;
use photorig_core::path::{canonicalize, drive_designator};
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
        let root = canonicalize(path)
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

    /// The card that had this identity and label, whether or not it is there now.
    pub fn opened_before(identity: String, label: String, root: PathBuf) -> Self {
        Self::new(identity, label, root)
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

    /// What the ledger knows its files by.
    pub fn identity(&self) -> &str {
        &self.identity
    }

    pub(crate) fn from_volume(volume: &MountedVolume) -> Self {
        let mount_name = folder_name(&volume.mount_point);
        let identity = match &volume.filesystem_uuid {
            Some(uuid) => format!("volume:{uuid}"),
            None => format!("volume:{mount_name}:{}", volume.capacity),
        };
        let label = volume_label(
            volume.volume_label.as_deref(),
            &volume.mount_point,
            &mount_name,
        );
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

fn volume_label(volume_name: Option<&str>, mount_point: &Path, mount_name: &str) -> String {
    match (volume_name, drive_designator(mount_point)) {
        (Some(name), Some(drive)) => format!("{name} ({drive})"),
        (None, Some(drive)) => drive,
        (Some(name), None) => name.to_owned(),
        (None, None) => mount_name.to_owned(),
    }
}

fn folder_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows_volume(label: Option<&str>) -> MountedVolume {
        MountedVolume {
            mount_point: PathBuf::from(r"D:\"),
            filesystem_uuid: None,
            volume_label: label.map(str::to_owned),
            file_system: "exFAT".to_owned(),
            capacity: 128_000_000_000,
        }
    }

    #[test]
    fn a_windows_card_is_named_by_its_volume_label_then_its_drive() {
        let card = Card::from_volume(&windows_volume(Some("NIKON D5")));

        assert_eq!(card.label(), "NIKON D5 (D:)");
    }

    #[test]
    fn a_windows_card_without_a_label_is_named_by_its_drive() {
        let card = Card::from_volume(&windows_volume(None));

        assert_eq!(card.label(), "D:");
    }

    #[test]
    fn a_card_mounted_in_a_folder_is_named_by_the_folder() {
        let volume = MountedVolume {
            mount_point: PathBuf::from("/media/filip/NIKON D5"),
            ..windows_volume(None)
        };

        assert_eq!(Card::from_volume(&volume).label(), "NIKON D5");
    }

    #[test]
    fn a_drive_opened_before_is_the_same_card_while_it_is_away() {
        let drive = Card::from_volume(&windows_volume(Some("NIKON D5")));
        let [identity, label] = [drive.identity(), drive.label()].map(str::to_owned);

        let remembered = Card::opened_before(identity, label, drive.root().to_owned());

        assert_eq!(remembered, drive);
    }

    #[test]
    fn a_card_keeps_its_identity_when_its_label_changes() {
        let labelled = Card::from_volume(&windows_volume(Some("NIKON D5")));
        let unlabelled = Card::from_volume(&windows_volume(None));

        assert_eq!(labelled.id(), unlabelled.id());
    }
}
