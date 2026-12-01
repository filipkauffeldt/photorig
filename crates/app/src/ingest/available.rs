use std::path::Path;

use cull_core::CardId;
use cull_ingest::Card;

use super::media::Media;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CardOrigin {
    MountedVolume,
    AddedFolder,
}

#[derive(Debug, Clone)]
pub(crate) struct AvailableCard {
    pub(crate) card: Card,
    pub(crate) media: Media,
    pub(crate) origin: CardOrigin,
    pub(crate) file_count: Option<u32>,
    pub(crate) checked: bool,
}

#[derive(Debug, Default)]
pub(crate) struct AvailableCards {
    cards: Vec<AvailableCard>,
}

impl AvailableCards {
    pub(crate) fn all(&self) -> &[AvailableCard] {
        &self.cards
    }

    pub(crate) fn add(&mut self, card: Card, media: Media, origin: CardOrigin) -> bool {
        if let Some(known) = self.find_mut(card.id()) {
            known.checked = true;
            return false;
        }
        self.cards.push(AvailableCard {
            card,
            media,
            origin,
            file_count: None,
            checked: true,
        });
        true
    }

    pub(crate) fn remove_volume(&mut self, id: CardId) {
        self.cards
            .retain(|known| known.card.id() != id || known.origin != CardOrigin::MountedVolume);
    }

    pub(crate) fn record_file_count(&mut self, id: CardId, files: u32) {
        if let Some(known) = self.find_mut(id) {
            known.file_count = Some(files);
        }
    }

    pub(crate) fn toggle(&mut self, id: CardId) {
        if let Some(known) = self.find_mut(id) {
            known.checked = !known.checked;
        }
    }

    pub(crate) fn media_of(&self, id: CardId) -> Option<Media> {
        self.cards
            .iter()
            .find(|known| known.card.id() == id)
            .map(|known| known.media)
    }

    fn find_mut(&mut self, id: CardId) -> Option<&mut AvailableCard> {
        self.cards.iter_mut().find(|known| known.card.id() == id)
    }
}

pub(crate) fn count_files_on_card(card_root: &Path) -> u32 {
    let camera_folder = card_root.join("DCIM");
    let start = match camera_folder.is_dir() {
        true => camera_folder,
        false => card_root.to_owned(),
    };
    let mut unvisited = vec![start];
    let mut files = 0;
    while let Some(folder) = unvisited.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let is_hidden = entry.file_name().to_string_lossy().starts_with('.');
            match entry.file_type() {
                Ok(kind) if !is_hidden && kind.is_dir() => unvisited.push(entry.path()),
                Ok(kind) if !is_hidden && kind.is_file() => files += 1,
                _ => {}
            }
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_the_files_below_dcim_and_skips_hidden_ones() {
        let card = tempfile::tempdir().unwrap();
        let photos = card.path().join("DCIM/100ND5");
        std::fs::create_dir_all(&photos).unwrap();
        for name in ["a.NEF", "a.WAV", "._a.NEF"] {
            std::fs::write(photos.join(name), b"").unwrap();
        }
        std::fs::write(card.path().join("outside.JPG"), b"").unwrap();

        assert_eq!(count_files_on_card(card.path()), 2);
    }

    #[test]
    fn a_folder_added_by_hand_stays_when_a_volume_with_its_id_goes() {
        let folder = tempfile::tempdir().unwrap();
        let card = Card::open(folder.path()).unwrap();
        let mut cards = AvailableCards::default();
        cards.add(card.clone(), Media::Folder, CardOrigin::AddedFolder);

        cards.remove_volume(card.id());

        assert_eq!(cards.all().len(), 1);
    }
}
