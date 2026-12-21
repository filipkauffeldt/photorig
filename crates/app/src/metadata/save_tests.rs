use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use photorig_core::{ColorLabel, ImageId, MetadataFields, Rating};
use photorig_meta::{PhotoMetadata, read_jpeg_segments, read_photo_metadata, write_photo_metadata};

use super::background_open::OpenWanted;
use super::edited_photos::{EditedPhotos, MarkEdit};
use super::pair_tests::{embedded_iptc_of, grey_jpeg};
use super::store::SidecarStore;
use crate::facts::tests::nef_rated_in_camera;

const PHOTO: ImageId = ImageId(0);

struct Shoot {
    folder: tempfile::TempDir,
    photos: EditedPhotos,
}

impl Shoot {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("a.NEF"), b"raw bytes").unwrap();
        std::fs::write(folder.path().join("a.jpg"), grey_jpeg()).unwrap();
        Self {
            folder,
            photos: EditedPhotos::new(SidecarStore::new()),
        }
    }

    fn raw(&self) -> PathBuf {
        self.folder.path().join("a.NEF")
    }

    fn jpeg(&self) -> PathBuf {
        self.folder.path().join("a.jpg")
    }

    fn open_pair(&mut self) {
        let (raw, jpeg) = (self.raw(), self.jpeg());
        self.photos.open(PHOTO, &raw, Some(&jpeg)).unwrap();
    }

    fn on_disk(&mut self, path: &Path) -> PhotoMetadata {
        self.photos.wait_for_saves();
        read_photo_metadata(path).unwrap()
    }

    fn raw_on_disk(&mut self) -> PhotoMetadata {
        let raw = self.raw();
        self.on_disk(&raw)
    }

    fn jpeg_on_disk(&mut self) -> PhotoMetadata {
        let jpeg = self.jpeg();
        self.on_disk(&jpeg)
    }

    fn rate(&mut self, stars: u8) {
        let rated = MarkEdit::Rating(Rating(stars));
        self.photos.save_marks(vec![(PHOTO, rated)]);
    }

    fn rename_the_pair(&mut self) -> (PathBuf, PathBuf) {
        self.photos.wait_for_saves();
        for extension in ["NEF", "jpg", "xmp"] {
            let old_name = self.folder.path().join("a").with_extension(extension);
            if old_name.exists() {
                let new_name = self.folder.path().join("b").with_extension(extension);
                std::fs::rename(old_name, new_name).unwrap();
            }
        }
        let raw = self.folder.path().join("b.NEF");
        let jpeg = self.folder.path().join("b.jpg");
        self.photos.follow_rename(PHOTO, &raw, Some(&jpeg));
        (raw, jpeg)
    }

    fn edit_fields(&mut self, edit: impl FnOnce(&mut MetadataFields)) {
        let mut fields = self.photos.fields(PHOTO).unwrap().clone();
        edit(&mut fields);
        self.photos.write(vec![(PHOTO, fields)]);
    }
}

fn captioned_by_the_agency() -> PhotoMetadata {
    PhotoMetadata {
        fields: MetadataFields {
            description: Some("Away fans arrive".into()),
            headline: Some("Derby".into()),
            creator: Some("Ada Lind".into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    }
}

fn caption(text: &str) -> PhotoMetadata {
    PhotoMetadata {
        fields: MetadataFields {
            description: Some(text.into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    }
}

fn embedded_xmp_of(jpeg: &Path) -> String {
    let segments = read_jpeg_segments(std::fs::File::open(jpeg).unwrap()).unwrap();
    segments
        .xmp_packet()
        .map(|packet| String::from_utf8_lossy(packet).into_owned())
        .unwrap_or_default()
}

fn remove_the_xmp_of(jpeg: &Path) {
    let bytes = std::fs::read(jpeg).unwrap();
    let signature = photorig_meta::XMP_APP1_SIGNATURE;
    let start = bytes
        .windows(signature.len())
        .position(|window| window == signature)
        .expect("an XMP segment")
        - 4;
    let length = usize::from(u16::from_be_bytes([bytes[start + 2], bytes[start + 3]]));
    let mut without = bytes[..start].to_vec();
    without.extend_from_slice(&bytes[start + 2 + length..]);
    std::fs::write(jpeg, without).unwrap();
}

#[test]
fn rating_a_pair_keeps_what_only_the_jpeg_holds() {
    let mut shoot = Shoot::new();
    write_photo_metadata(&shoot.jpeg(), &captioned_by_the_agency()).unwrap();
    shoot.open_pair();

    shoot.rate(4);

    let companion = shoot.jpeg_on_disk();
    assert_eq!(companion.rating, Rating(4));
    assert_eq!(companion.fields, captioned_by_the_agency().fields);
    assert_eq!(
        embedded_iptc_of(&shoot.jpeg()),
        captioned_by_the_agency().fields
    );
    assert_eq!(shoot.raw_on_disk().fields, MetadataFields::default());
}

#[test]
fn a_field_changed_both_here_and_on_disk_takes_our_value_and_leaves_the_others() {
    let mut shoot = Shoot::new();
    shoot.open_pair();
    let mut elsewhere = caption("From Lightroom");
    elsewhere.fields.city = Some("Kiel".into());
    elsewhere.label = Some(ColorLabel::Blue);
    write_photo_metadata(&shoot.raw(), &elsewhere).unwrap();
    write_photo_metadata(&shoot.jpeg(), &elsewhere).unwrap();

    shoot.edit_fields(|fields| fields.description = Some("Ours".into()));

    for metadata in [shoot.raw_on_disk(), shoot.jpeg_on_disk()] {
        assert_eq!(metadata.fields.description.as_deref(), Some("Ours"));
        assert_eq!(metadata.fields.city.as_deref(), Some("Kiel"));
        assert_eq!(metadata.label, Some(ColorLabel::Blue));
    }
}

#[test]
fn clearing_a_field_clears_it_from_the_sidecar_and_both_places_in_the_jpeg() {
    let mut shoot = Shoot::new();
    write_photo_metadata(&shoot.raw(), &captioned_by_the_agency()).unwrap();
    write_photo_metadata(&shoot.jpeg(), &captioned_by_the_agency()).unwrap();
    shoot.open_pair();

    shoot.edit_fields(|fields| fields.description = None);

    assert_eq!(shoot.raw_on_disk().fields.description, None);
    let companion = shoot.jpeg_on_disk();
    assert_eq!(companion.fields.description, None);
    assert_eq!(companion.fields.headline.as_deref(), Some("Derby"));
    assert_eq!(embedded_iptc_of(&shoot.jpeg()).description, None);
}

#[test]
fn undo_and_redo_give_each_file_of_a_pair_back_its_own_values() {
    let mut shoot = Shoot::new();
    let mut of_the_raw = caption("Raw caption");
    of_the_raw.rating = Rating(1);
    let mut of_the_jpeg = caption("Jpeg caption");
    of_the_jpeg.rating = Rating(5);
    write_photo_metadata(&shoot.raw(), &of_the_raw).unwrap();
    write_photo_metadata(&shoot.jpeg(), &of_the_jpeg).unwrap();
    shoot.open_pair();
    shoot.edit_fields(|fields| fields.description = Some("Shared".into()));
    shoot.rate(3);

    shoot.photos.undo_latest();
    shoot.photos.undo_latest();

    let raw = shoot.raw_on_disk();
    assert_eq!(raw.fields.description.as_deref(), Some("Raw caption"));
    assert_eq!(raw.rating, Rating(1));
    let companion = shoot.jpeg_on_disk();
    assert_eq!(
        companion.fields.description.as_deref(),
        Some("Jpeg caption")
    );
    assert_eq!(companion.rating, Rating(5));
    assert_eq!(
        embedded_iptc_of(&shoot.jpeg()).description.as_deref(),
        Some("Jpeg caption")
    );

    shoot.photos.redo_latest();
    shoot.photos.redo_latest();
    for metadata in [shoot.raw_on_disk(), shoot.jpeg_on_disk()] {
        assert_eq!(metadata.fields.description.as_deref(), Some("Shared"));
        assert_eq!(metadata.rating, Rating(3));
    }
}

#[test]
fn undoing_a_rating_of_a_rejected_photo_gives_back_the_rejection() {
    let mut shoot = Shoot::new();
    let rejected = PhotoMetadata {
        raw_rating: Some(-1),
        rating: Rating(1),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&shoot.raw(), &rejected).unwrap();
    let sidecar = shoot.folder.path().join("a.xmp");
    let written = std::fs::read_to_string(&sidecar).unwrap();
    std::fs::write(&sidecar, written.replace(">1<", ">-1<")).unwrap();
    shoot.open_pair();
    shoot.rate(3);

    shoot.photos.undo_latest();

    assert_eq!(shoot.raw_on_disk().raw_rating, Some(-1));
}

#[test]
fn a_first_sidecar_keeps_the_in_camera_rating_through_a_caption_edit() {
    let mut shoot = Shoot::new();
    let raw = nef_rated_in_camera("NIKON Z 6", "2026:12:01 10:00:00", 3);
    std::fs::write(shoot.raw(), raw).unwrap();
    shoot.open_pair();

    shoot.edit_fields(|fields| fields.description = Some("Late winner".into()));

    let reread = shoot.raw_on_disk();
    assert_eq!(reread.rating, Rating(3));
    assert_eq!(reread.fields.description.as_deref(), Some("Late winner"));
}

#[test]
fn a_rating_of_zero_given_over_an_in_camera_rating_stays_zero() {
    let mut shoot = Shoot::new();
    let raw = nef_rated_in_camera("NIKON Z 6", "2026:12:01 10:00:00", 3);
    std::fs::write(shoot.raw(), raw).unwrap();
    shoot.open_pair();

    shoot.rate(0);
    shoot.edit_fields(|fields| fields.description = Some("Late winner".into()));

    assert_eq!(shoot.raw_on_disk().rating, Rating(0));
}

#[test]
fn undo_reaches_a_photo_forgotten_before_its_files_were_renamed() {
    let mut shoot = Shoot::new();
    shoot.open_pair();
    shoot.rate(4);
    shoot.photos.forget_what_was_read_of(PHOTO);
    let (renamed_raw, renamed_jpeg) = shoot.rename_the_pair();

    shoot.photos.undo_latest();

    assert_eq!(shoot.on_disk(&renamed_raw).rating, Rating(0));
    assert_eq!(shoot.on_disk(&renamed_jpeg).rating, Rating(0));
}

#[test]
fn an_edit_reaches_the_new_names_when_its_background_open_crossed_a_rename() {
    let mut shoot = Shoot::new();
    write_photo_metadata(&shoot.jpeg(), &captioned_by_the_agency()).unwrap();
    let (raw, jpeg) = (shoot.raw(), shoot.jpeg());
    shoot.photos.hold_background_opens();
    let _opening = shoot.photos.open_several_in_background(vec![OpenWanted {
        photo: PHOTO,
        path: raw,
        companion: Some(jpeg),
    }]);
    let (renamed_raw, renamed_jpeg) = shoot.rename_the_pair();

    shoot.photos.release_background_opens();
    let give_up = Instant::now() + Duration::from_secs(30);
    while !shoot.photos.is_open(PHOTO) {
        assert!(Instant::now() < give_up, "the open never arrived");
        shoot.photos.take_background_opens();
        std::thread::sleep(Duration::from_millis(2));
    }
    shoot.rate(2);

    assert_eq!(shoot.on_disk(&renamed_raw).rating, Rating(2));
    let companion = shoot.on_disk(&renamed_jpeg);
    assert_eq!(companion.rating, Rating(2));
    assert_eq!(companion.fields, captioned_by_the_agency().fields);
    assert!(!shoot.folder.path().join("a.xmp").exists());
}

#[test]
fn a_mark_given_while_typing_saves_the_mark_and_leaves_the_typing_to_its_commit() {
    let mut shoot = Shoot::new();
    shoot.open_pair();
    shoot.photos.unsaved_fields_mut(PHOTO).unwrap().city = Some("Bonn".into());

    shoot.rate(2);
    assert_eq!(shoot.raw_on_disk().fields.city, None);
    shoot.photos.commit_unsaved_fields(PHOTO);
    shoot.photos.undo_latest();

    let raw = shoot.raw_on_disk();
    assert_eq!(raw.fields.city, None);
    assert_eq!(raw.rating, Rating(2));
}

#[test]
fn undoing_a_date_given_after_a_time_shift_gives_each_file_its_shifted_date() {
    let mut shoot = Shoot::new();
    let dated = |date: &str| PhotoMetadata {
        fields: MetadataFields {
            date_created: Some(date.into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&shoot.raw(), &dated("2026-12-01T10:00:00")).unwrap();
    write_photo_metadata(&shoot.jpeg(), &dated("2026-12-01T10:00:00")).unwrap();
    shoot.open_pair();
    write_photo_metadata(&shoot.raw(), &dated("2026-12-01T11:00:00")).unwrap();
    write_photo_metadata(&shoot.jpeg(), &dated("2026-12-01T11:00:00")).unwrap();
    shoot.photos.adopt_date_created(
        PHOTO,
        Some("2026-12-01T11:00:00".into()),
        Some(Some("2026-12-01T11:00:00".into())),
    );
    shoot.edit_fields(|fields| fields.date_created = Some("2026-12-24".into()));

    shoot.photos.undo_latest();

    for metadata in [shoot.raw_on_disk(), shoot.jpeg_on_disk()] {
        assert_eq!(
            metadata.fields.date_created.as_deref(),
            Some("2026-12-01T11:00:00")
        );
    }
}

#[test]
fn editing_one_field_of_an_iim_only_jpeg_leaves_the_others_where_they_are() {
    let mut shoot = Shoot::new();
    write_photo_metadata(&shoot.jpeg(), &captioned_by_the_agency()).unwrap();
    remove_the_xmp_of(&shoot.jpeg());
    let jpeg = shoot.jpeg();
    shoot.photos.open(PHOTO, &jpeg, None).unwrap();

    shoot.edit_fields(|fields| fields.city = Some("Bonn".into()));

    let read_back = shoot.jpeg_on_disk().fields;
    assert_eq!(read_back.city.as_deref(), Some("Bonn"));
    assert_eq!(read_back.headline.as_deref(), Some("Derby"));
    assert_eq!(read_back.creator.as_deref(), Some("Ada Lind"));
    let xmp = embedded_xmp_of(&shoot.jpeg());
    assert!(xmp.contains("Bonn"));
    assert!(!xmp.contains("Derby"), "{xmp}");
}
