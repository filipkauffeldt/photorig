use std::path::PathBuf;
use std::time::{Duration, Instant};

use photorig_core::{ImageId, MetadataFields, Orientation, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use photorig_preview::{RgbaImage, encode_jpeg};

use super::edited_photos::{EditedPhotos, OpenedInBackground};
use super::store::SidecarStore;

const PHOTO: ImageId = ImageId(0);

struct Folder {
    directory: tempfile::TempDir,
    photos: EditedPhotos,
}

impl Folder {
    fn jpeg(&self) -> PathBuf {
        self.directory.path().join("a.jpg")
    }

    fn raw(&self) -> PathBuf {
        self.directory.path().join("a.NEF")
    }

    fn wait_for_the_background_open(&mut self) -> OpenedInBackground {
        let give_up = Instant::now() + Duration::from_secs(30);
        while Instant::now() < give_up {
            let arrived = self.photos.take_background_opens();
            if !arrived.opened.is_empty() || !arrived.failures.is_empty() {
                return arrived;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("the background open never arrived");
    }
}

fn captioned_jpeg_folder() -> Folder {
    let directory = tempfile::tempdir().unwrap();
    let jpeg = directory.path().join("a.jpg");
    std::fs::write(&jpeg, grey_jpeg()).unwrap();
    let metadata = PhotoMetadata {
        fields: MetadataFields {
            description: Some("Away fans arrive".into()),
            ..MetadataFields::default()
        },
        rating: Rating(4),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&jpeg, &metadata).unwrap();
    Folder {
        directory,
        photos: EditedPhotos::new(SidecarStore::new()),
    }
}

fn write_captioned(path: &std::path::Path, caption: &str) {
    let metadata = PhotoMetadata {
        fields: MetadataFields {
            description: Some(caption.into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(path, &metadata).unwrap();
}

fn grey_jpeg() -> Vec<u8> {
    let grey = RgbaImage {
        width: 16,
        height: 16,
        pixels: [90, 90, 90, 255].repeat(256),
    };
    encode_jpeg(&grey, 80).unwrap()
}

#[test]
fn a_photo_opened_in_the_background_is_not_open_until_its_read_is_taken() {
    let mut folder = captioned_jpeg_folder();

    folder
        .photos
        .open_in_background(PHOTO, &folder.jpeg(), None)
        .unwrap();

    assert!(!folder.photos.is_open(PHOTO));
    let arrived = folder.wait_for_the_background_open();
    assert_eq!(arrived.opened, vec![PHOTO]);
    assert!(folder.photos.is_open(PHOTO));
}

#[test]
fn a_photo_opened_in_the_background_holds_what_the_file_holds() {
    let mut folder = captioned_jpeg_folder();
    folder
        .photos
        .open_in_background(PHOTO, &folder.jpeg(), None)
        .unwrap();

    folder.wait_for_the_background_open();

    let fields = folder.photos.fields(PHOTO).unwrap();
    assert_eq!(fields.description.as_deref(), Some("Away fans arrive"));
    assert_eq!(folder.photos.marks(PHOTO).unwrap().rating, Rating(4));
}

#[test]
fn a_raw_photo_opened_in_the_background_keeps_the_orientation_of_its_companion_jpeg() {
    let mut folder = captioned_jpeg_folder();
    std::fs::write(folder.raw(), b"raw bytes").unwrap();
    let rotated = PhotoMetadata {
        orientation: Some(Orientation::Rotate90),
        ..read_photo_metadata(&folder.jpeg()).unwrap()
    };
    write_photo_metadata(&folder.jpeg(), &rotated).unwrap();
    folder
        .photos
        .open_in_background(PHOTO, &folder.raw(), Some(&folder.jpeg()))
        .unwrap();
    folder.wait_for_the_background_open();

    folder.photos.save_marks(vec![(
        PHOTO,
        super::edited_photos::Marks {
            rating: Rating(2),
            orientation: Some(Orientation::Rotate90),
            ..Default::default()
        },
    )]);
    folder.photos.wait_for_saves();

    let companion = read_photo_metadata(&folder.jpeg()).unwrap();
    assert_eq!(companion.rating, Rating(2));
    assert_eq!(companion.orientation, Some(Orientation::Rotate90));
}

#[test]
fn a_photo_opened_on_the_ui_thread_meanwhile_keeps_its_edits_when_the_read_lands() {
    let mut folder = captioned_jpeg_folder();
    folder
        .photos
        .open_in_background(PHOTO, &folder.jpeg(), None)
        .unwrap();
    folder.photos.open(PHOTO, &folder.jpeg(), None).unwrap();
    let mut edited = folder.photos.fields(PHOTO).unwrap().clone();
    edited.city = Some("Bonn".into());
    folder.photos.write(vec![(PHOTO, edited)]);
    std::thread::sleep(Duration::from_millis(200));

    let arrived = folder.photos.take_background_opens();

    assert!(arrived.opened.is_empty());
    assert_eq!(
        folder.photos.fields(PHOTO).unwrap().city.as_deref(),
        Some("Bonn")
    );
}

#[test]
fn a_photo_forgotten_before_its_read_lands_is_not_adopted() {
    let mut folder = captioned_jpeg_folder();
    folder
        .photos
        .open_in_background(PHOTO, &folder.jpeg(), None)
        .unwrap();
    folder.photos.forget_what_was_read_of(PHOTO);
    std::thread::sleep(Duration::from_millis(200));

    let arrived = folder.photos.take_background_opens();

    assert!(arrived.opened.is_empty());
    assert!(!folder.photos.is_open(PHOTO));
}

#[test]
fn a_read_from_before_the_photo_was_forgotten_does_not_land_on_the_photo_read_afterwards() {
    let mut folder = captioned_jpeg_folder();
    let later = folder.directory.path().join("later.jpg");
    std::fs::write(&later, grey_jpeg()).unwrap();
    write_captioned(&later, "Home fans leave");
    folder
        .photos
        .open_in_background(PHOTO, &folder.jpeg(), None)
        .unwrap();
    std::thread::sleep(Duration::from_millis(300));

    folder.photos.forget_what_was_read_of(PHOTO);
    folder
        .photos
        .open_in_background(PHOTO, &later, None)
        .unwrap();
    folder.wait_for_the_background_open();

    let fields = folder.photos.fields(PHOTO).unwrap();
    assert_eq!(fields.description.as_deref(), Some("Home fans leave"));
}

#[test]
fn a_quick_run_over_several_photos_opens_the_last_one_with_its_own_fields() {
    let mut folder = captioned_jpeg_folder();
    let paths: Vec<PathBuf> = (0..5)
        .map(|index| {
            let path = folder.directory.path().join(format!("{index}.jpg"));
            std::fs::write(&path, grey_jpeg()).unwrap();
            write_captioned(&path, &format!("caption {index}"));
            path
        })
        .collect();

    for (index, path) in paths.iter().enumerate() {
        folder
            .photos
            .open_in_background(ImageId(index as u64), path, None)
            .unwrap();
    }
    let last = ImageId(4);
    let give_up = Instant::now() + Duration::from_secs(30);
    while !folder.photos.is_open(last) && Instant::now() < give_up {
        folder.photos.take_background_opens();
        std::thread::sleep(Duration::from_millis(2));
    }

    assert_eq!(
        folder.photos.fields(last).unwrap().description.as_deref(),
        Some("caption 4")
    );
    for index in 0..4u64 {
        let opened = folder.photos.fields(ImageId(index));
        let own = format!("caption {index}");
        assert!(opened.is_none_or(|fields| fields.description.as_deref() == Some(own.as_str())));
    }
}

#[test]
fn an_unreadable_photo_comes_back_as_a_failure_and_stays_closed() {
    let mut folder = captioned_jpeg_folder();
    std::fs::write(folder.jpeg(), b"not a jpeg").unwrap();
    folder
        .photos
        .open_in_background(PHOTO, &folder.jpeg(), None)
        .unwrap();

    let arrived = folder.wait_for_the_background_open();

    assert!(arrived.opened.is_empty());
    assert_eq!(arrived.failures.len(), 1);
    assert!(!folder.photos.is_open(PHOTO));
}
