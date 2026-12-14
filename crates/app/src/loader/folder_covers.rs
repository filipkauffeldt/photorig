use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rune::Pixels;

use super::thumbnails::BASE_THUMBNAIL_EDGE;
use crate::display_color::DisplayColors;
use crate::error::{AppError, describe};
use crate::facts::read_capture_facts;
use crate::library::{self, Item};
use crate::settings::SortOrder;
use crate::state::compare_in_sort_order;

const TILES_PER_COVER: usize = 4;

pub(crate) type CoverTiles = [Pixels; TILES_PER_COVER];

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct CoverRequest {
    pub(crate) folder: PathBuf,
    pub(crate) photo_count: usize,
    pub(crate) sort: SortOrder,
}

#[derive(Default)]
pub(crate) struct FolderCovers {
    held: HashMap<CoverRequest, CoverTiles>,
}

impl FolderCovers {
    pub(crate) fn tiles_for(
        &mut self,
        requests: &[CoverRequest],
        decode_inline: bool,
    ) -> Vec<CoverTiles> {
        let mut still_wanted: HashMap<CoverRequest, CoverTiles> = HashMap::new();
        for request in requests {
            still_wanted.entry(request.clone()).or_insert_with(|| {
                (self.held.remove(request))
                    .unwrap_or_else(|| start_decoding(request.clone(), decode_inline))
            });
        }
        let tiles_in_request_order = (requests.iter())
            .map(|request| still_wanted[request].clone())
            .collect();
        self.held = still_wanted;
        tiles_in_request_order
    }
}

fn start_decoding(request: CoverRequest, decode_inline: bool) -> CoverTiles {
    let tiles = CoverTiles::default();
    if decode_inline {
        decode_into(&request, &tiles);
        return tiles;
    }
    let filled_by_the_thread = tiles.clone();
    let spawned = std::thread::Builder::new()
        .name("folder-cover".into())
        .spawn(move || decode_into(&request, &filled_by_the_thread));
    if let Err(source) = spawned {
        eprintln!("{}", describe(&AppError::SpawnWorkerThread { source }));
    }
    tiles
}

fn decode_into(request: &CoverRequest, tiles: &CoverTiles) {
    match first_photos_in_sort_order(&request.folder, request.sort) {
        Ok(photos) => {
            for (photo, tile) in photos.iter().zip(tiles) {
                decode_tile(photo, tile);
            }
        }
        Err(error) => eprintln!("folder cover: {}", describe(&error)),
    }
}

fn first_photos_in_sort_order(folder: &Path, sort: SortOrder) -> Result<Vec<Item>, AppError> {
    let mut photos: Vec<_> = library::items_in_folder(folder)?
        .into_iter()
        .map(|photo| {
            let path = photo.path();
            let capture_time = match sort.needs_capture_times() {
                true => read_capture_facts(&path).capture_time,
                false => None,
            };
            (path, capture_time, photo)
        })
        .collect();
    photos.sort_by(
        |(first_path, first_time, _), (second_path, second_time, _)| {
            compare_in_sort_order((first_path, *first_time), (second_path, *second_time), sort)
        },
    );
    Ok(photos
        .into_iter()
        .take(TILES_PER_COVER)
        .map(|(_, _, photo)| photo)
        .collect())
}

fn decode_tile(photo: &Item, tile: &Pixels) {
    match photo.thumbnail(BASE_THUMBNAIL_EDGE) {
        Ok(image) => DisplayColors::of(photo).show(tile, image),
        Err(error) => eprintln!("thumbnail {}: {}", photo.name(), describe(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display_color::tests::{adobe_rgb_photo_in, assert_shows_adobe_rgb_in_srgb};
    use crate::facts::tests::jpeg_taken_with;

    fn folder_of(photos: &[(&str, u32)]) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        for (name, second) in photos {
            let taken = format!("2026:12:01 10:00:{second:02}");
            let jpeg = jpeg_taken_with("NIKON Z 6", &taken, 1);
            std::fs::write(folder.path().join(name), jpeg).unwrap();
        }
        folder
    }

    fn cover_names(folder: &Path, sort: SortOrder) -> Vec<String> {
        let photos = first_photos_in_sort_order(folder, sort).unwrap();
        photos.iter().map(Item::name).collect()
    }

    #[test]
    fn covers_a_folder_with_its_first_four_photos_in_the_sort_order() {
        let folder = folder_of(&[
            ("a.jpg", 5),
            ("b.jpg", 4),
            ("c.jpg", 3),
            ("d.jpg", 2),
            ("e.jpg", 1),
        ]);

        assert_eq!(
            cover_names(folder.path(), SortOrder::CaptureTime),
            ["e.jpg", "d.jpg", "c.jpg", "b.jpg"]
        );
        assert_eq!(
            cover_names(folder.path(), SortOrder::Filename),
            ["a.jpg", "b.jpg", "c.jpg", "d.jpg"]
        );
    }

    #[test]
    fn leaves_the_tiles_without_a_photo_empty() {
        let folder = folder_of(&[("a.jpg", 1)]);
        let request = CoverRequest {
            folder: folder.path().to_owned(),
            photo_count: 1,
            sort: SortOrder::CaptureTime,
        };

        let tiles = FolderCovers::default().tiles_for(&[request], true);

        let sizes = tiles[0].each_ref().map(Pixels::size);
        assert_eq!(sizes, [(48, 32), (0, 0), (0, 0), (0, 0)]);
    }

    #[test]
    fn requests_for_the_same_folder_share_one_cover() {
        let folder = folder_of(&[("a.jpg", 1)]);
        let request = CoverRequest {
            folder: folder.path().to_owned(),
            photo_count: 1,
            sort: SortOrder::CaptureTime,
        };
        let mut covers = FolderCovers::default();
        covers.tiles_for(&[request.clone(), request.clone()], true);

        let [first, second] = covers
            .tiles_for(&[request.clone(), request], true)
            .try_into()
            .unwrap_or_else(|_| panic!("two covers"));
        first[1].set(1, 1, vec![0; 4]);

        assert_eq!(second[1].size(), (1, 1));
    }

    #[test]
    fn a_cover_tile_of_an_adobe_rgb_photo_holds_srgb_values() {
        let folder = tempfile::tempdir().unwrap();
        adobe_rgb_photo_in(folder.path());
        let request = CoverRequest {
            folder: folder.path().to_owned(),
            photo_count: 1,
            sort: SortOrder::CaptureTime,
        };

        let tiles = FolderCovers::default().tiles_for(&[request], true);

        assert_shows_adobe_rgb_in_srgb(&tiles[0][0]);
    }
}
