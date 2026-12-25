use std::path::{Path, PathBuf};

use photorig_core::{ColorLabel, ImageId, MetadataFields, Orientation, Rating};
use photorig_meta::{
    Crop, CropStatement, decode_iim, iptc_resources, read_jpeg_segments, read_photo_metadata,
};
use photorig_preview::{RgbaImage, encode_jpeg};

use super::edited_photos::{EditedPhotos, MarkEdit, Marks, TemplatedWrite};
use super::store::SidecarStore;

const PHOTO: ImageId = ImageId(0);

struct Pair {
    folder: tempfile::TempDir,
    photos: EditedPhotos,
}

impl Pair {
    fn raw(&self) -> PathBuf {
        self.folder.path().join("a.NEF")
    }

    fn jpeg(&self) -> PathBuf {
        self.folder.path().join("a.jpg")
    }

    fn settle(&mut self) {
        self.photos.wait_for_saves();
    }

    fn companion_fields(&mut self) -> MetadataFields {
        self.settle();
        read_photo_metadata(&self.jpeg()).unwrap().fields
    }

    fn companion_iptc(&mut self) -> MetadataFields {
        self.settle();
        embedded_iptc_of(&self.jpeg())
    }
}

fn a_pair_open_for_editing() -> Pair {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.NEF"), b"raw bytes").unwrap();
    std::fs::write(folder.path().join("a.jpg"), grey_jpeg()).unwrap();
    let mut photos = EditedPhotos::new(SidecarStore::new());
    let raw = folder.path().join("a.NEF");
    let jpeg = folder.path().join("a.jpg");
    photos.open(PHOTO, &raw, Some(&jpeg)).unwrap();
    Pair { folder, photos }
}

pub(super) fn grey_jpeg() -> Vec<u8> {
    let grey = RgbaImage {
        width: 16,
        height: 16,
        pixels: [90, 90, 90, 255].repeat(256),
    };
    encode_jpeg(&grey, 80).unwrap()
}

pub(super) fn embedded_iptc_of(jpeg: &Path) -> MetadataFields {
    let segments = read_jpeg_segments(std::fs::File::open(jpeg).unwrap()).unwrap();
    let blocks: Vec<u8> = iptc_resources(&segments.photoshop_resources().unwrap())
        .flatten()
        .copied()
        .collect();
    decode_iim(&blocks).unwrap()
}

fn in_city(city: &str) -> MetadataFields {
    MetadataFields {
        city: Some(city.into()),
        headline: Some("Derby".into()),
        keywords: vec!["goal".into()],
        ..MetadataFields::default()
    }
}

#[test]
fn a_field_edit_on_a_pair_reaches_the_jpegs_xmp_and_iptc() {
    let mut pair = a_pair_open_for_editing();

    pair.photos.write(vec![(PHOTO, in_city("Bonn"))]);

    let xmp = pair.companion_fields();
    assert_eq!(xmp.city.as_deref(), Some("Bonn"));
    assert_eq!(xmp.keywords, vec!["goal".to_string()]);
    let iptc = pair.companion_iptc();
    assert_eq!(iptc.city.as_deref(), Some("Bonn"));
    assert_eq!(iptc.headline.as_deref(), Some("Derby"));
    assert_eq!(
        read_photo_metadata(&pair.raw())
            .unwrap()
            .fields
            .city
            .as_deref(),
        Some("Bonn")
    );
}

#[test]
fn an_edit_committed_while_typing_reaches_the_jpeg() {
    let mut pair = a_pair_open_for_editing();
    pair.photos.unsaved_fields_mut(PHOTO).unwrap().description = Some("Late winner".into());
    pair.photos.commit_unsaved_fields(PHOTO);

    assert_eq!(
        pair.companion_fields().description.as_deref(),
        Some("Late winner")
    );
    assert_eq!(
        pair.companion_iptc().description.as_deref(),
        Some("Late winner")
    );
}

#[test]
fn rating_label_and_tag_reach_the_jpeg() {
    let mut pair = a_pair_open_for_editing();

    for mark in [
        MarkEdit::Rating(Rating::new(4).unwrap()),
        MarkEdit::Label(Some(ColorLabel::Red)),
        MarkEdit::Tagged(true),
    ] {
        pair.photos.save_marks(vec![(PHOTO, mark)]);
    }
    pair.settle();

    let companion = read_photo_metadata(&pair.jpeg()).unwrap();
    assert_eq!(companion.rating, Rating::new(4).unwrap());
    assert_eq!(companion.label, Some(ColorLabel::Red));
    assert!(companion.tagged);
}

#[test]
fn a_rotation_leaves_the_jpegs_own_orientation_alone() {
    let mut pair = a_pair_open_for_editing();

    let turned = MarkEdit::Orientation(Some(Orientation::Rotate90));
    pair.photos.save_marks(vec![(PHOTO, turned)]);
    pair.settle();

    assert_eq!(
        read_photo_metadata(&pair.raw()).unwrap().orientation,
        Some(Orientation::Rotate90)
    );
    assert_eq!(read_photo_metadata(&pair.jpeg()).unwrap().orientation, None);
}

#[test]
fn a_crop_reaches_the_jpeg_and_undo_takes_it_back_from_both() {
    let mut pair = a_pair_open_for_editing();
    let crop = Crop {
        left: 0.1,
        top: 0.2,
        right: 0.9,
        bottom: 0.8,
        angle_degrees: 2.5,
    };
    let crops_on_disk = |pair: &mut Pair| {
        pair.settle();
        [pair.raw(), pair.jpeg()].map(|file| read_photo_metadata(&file).unwrap().crop)
    };

    pair.photos
        .save_marks(vec![(PHOTO, MarkEdit::Crop(CropStatement::Cropped(crop)))]);
    assert_eq!(crops_on_disk(&mut pair), [CropStatement::Cropped(crop); 2]);

    pair.photos.undo_latest();
    assert_eq!(crops_on_disk(&mut pair), [CropStatement::Unstated; 2]);
}

#[test]
fn a_template_application_reaches_the_jpeg_with_its_marks() {
    let mut pair = a_pair_open_for_editing();

    pair.photos.write_templated(vec![TemplatedWrite {
        photo: PHOTO,
        fields: in_city("Kiel"),
        marks: Marks {
            rating: Rating::new(2).unwrap(),
            ..Marks::default()
        },
        contact_info: None,
    }]);

    assert_eq!(pair.companion_fields().city.as_deref(), Some("Kiel"));
    assert_eq!(pair.companion_iptc().city.as_deref(), Some("Kiel"));
    assert_eq!(
        read_photo_metadata(&pair.jpeg()).unwrap().rating,
        Rating::new(2).unwrap()
    );
}

#[test]
fn undo_and_redo_restore_the_jpeg_along_with_the_raw() {
    let mut pair = a_pair_open_for_editing();
    pair.photos.write(vec![(PHOTO, in_city("Bonn"))]);
    pair.photos.write(vec![(PHOTO, in_city("Kiel"))]);

    pair.photos.undo_latest();
    assert_eq!(pair.companion_fields().city.as_deref(), Some("Bonn"));
    assert_eq!(pair.companion_iptc().city.as_deref(), Some("Bonn"));

    pair.photos.undo_latest();
    assert_eq!(pair.companion_fields().city, None);
    assert_eq!(pair.companion_iptc().city, None);

    pair.photos.redo_latest();
    assert_eq!(pair.companion_fields().city.as_deref(), Some("Bonn"));
}

#[test]
fn a_lone_photo_never_touches_other_files() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.NEF"), b"raw bytes").unwrap();
    std::fs::write(folder.path().join("a.jpg"), grey_jpeg()).unwrap();
    let before = std::fs::read(folder.path().join("a.jpg")).unwrap();
    let mut photos = EditedPhotos::new(SidecarStore::new());
    photos
        .open(PHOTO, &folder.path().join("a.NEF"), None)
        .unwrap();

    photos.write(vec![(PHOTO, in_city("Bonn"))]);
    photos.wait_for_saves();

    assert_eq!(std::fs::read(folder.path().join("a.jpg")).unwrap(), before);
}
