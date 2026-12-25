use std::fs;
use std::path::{Path, PathBuf};

use photorig_core::Rating;

use super::*;
use crate::capture_time::Endian;
use crate::change::MetadataChange;
use crate::embedded_metadata::read_held_blocks;
use crate::error::MetaError;
use crate::photo::{read_photo_metadata, write_metadata_change, write_photo_metadata};
use crate::tiff::XMP_TAG;
use crate::tiff::tests::{dng_beside, long, packet, tiff_holding};
use crate::{CropStatement, PhotoMetadata, crop_kept_off_the_dng_preview, dng_crop_refusal};

const FRAME: (u32, u32) = (6000, 4000);
const REDUCED: (u32, u32) = (1500, 1000);
const ADOBE: &str = "Adobe Photoshop Lightroom Classic";
const RENDERED: &str = "2026:12:01 10:00:00Z";

fn crop(left: f32, top: f32, right: f32, bottom: f32, angle_degrees: f32) -> Crop {
    Crop {
        left,
        top,
        right,
        bottom,
        angle_degrees,
    }
}

fn of_the_frames_shape() -> Crop {
    crop(0.1, 0.1, 0.9, 0.9, 0.0)
}

#[test]
fn a_crop_is_drawn_only_on_a_preview_known_to_show_the_whole_photo() {
    use DngCropRefusal::{NoWholePreview, PreviewAlreadyCropped, PreviewMayBeCropped};
    let wide = crop(0.0, 0.078_125, 1.0, 0.921_875, 0.0);
    let straightened = crop(0.1, 0.1, 0.9, 0.9, 5.0);
    let adobe = |preview, stated, stated_as_whole| {
        PreviewFacts {
            frame: FRAME,
            preview,
            is_adobes: true,
            rendering: Some("new"),
            stated_as_whole,
        }
        .judged(stated)
    };
    let cameras = |preview, stated| {
        let facts = PreviewFacts {
            frame: FRAME,
            preview,
            is_adobes: false,
            rendering: None,
            stated_as_whole: None,
        };
        facts.judged(stated)
    };
    let cases = [
        ("camera", cameras(REDUCED, None), Ok(())),
        (
            "camera, cropped since",
            cameras(REDUCED, Some(of_the_frames_shape())),
            Ok(()),
        ),
        (
            "a letterboxed thumbnail",
            cameras((160, 120), None),
            Err(NoWholePreview),
        ),
        (
            "of the crop's shape",
            cameras((1600, 900), Some(wide)),
            Err(PreviewAlreadyCropped),
        ),
        (
            "straightened and cut in",
            adobe((1500, 821), Some(straightened), None),
            Err(PreviewAlreadyCropped),
        ),
        ("Adobe, no crop", adobe(REDUCED, None, None), Ok(())),
        (
            "Adobe, a crop of another shape",
            adobe(REDUCED, Some(wide), None),
            Ok(()),
        ),
        (
            "Adobe, full size",
            adobe(FRAME, Some(of_the_frames_shape()), None),
            Ok(()),
        ),
        (
            "Adobe, same shape",
            adobe(REDUCED, Some(of_the_frames_shape()), None),
            Err(PreviewMayBeCropped),
        ),
        (
            "vouched for",
            adobe(REDUCED, Some(of_the_frames_shape()), Some("new")),
            Ok(()),
        ),
        (
            "rendered again since",
            adobe(REDUCED, Some(of_the_frames_shape()), Some("old")),
            Err(PreviewMayBeCropped),
        ),
    ];
    for (name, judged, expected) in cases {
        assert_eq!(judged, expected, "{name}");
    }
}

impl PreviewFacts<'_> {
    fn judged(self, stated: Option<Crop>) -> Result<(), DngCropRefusal> {
        judge(self, stated)
    }
}

#[test]
fn a_trim_of_a_few_pixels_is_still_seen_in_the_preview() {
    let facts = PreviewFacts {
        frame: (3872, 2592),
        preview: (1024, 683),
        is_adobes: true,
        rendering: Some("new"),
        stated_as_whole: None,
    };
    let trim = crop(0.0, 0.002_058, 1.0, 0.997_942, 0.0);

    assert_eq!(
        judge(facts, Some(trim)),
        Err(DngCropRefusal::PreviewAlreadyCropped)
    );
}

// A DNG whose first directory holds a preview, stated to be the given application's.
pub(crate) fn dng_showing(
    preview: (u32, u32),
    application: &str,
    rendered: &str,
    xmp: &str,
) -> Vec<u8> {
    dng_showing_with(preview, application, rendered, xmp, None)
}

// DefaultUserCrop's top, left, bottom and right, in hundredths.
pub(crate) fn dng_showing_with(
    preview: (u32, u32),
    application: &str,
    rendered: &str,
    xmp: &str,
    user_crop_percent: Option<[u32; 4]>,
) -> Vec<u8> {
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x0B, 0x08];
    jpeg.extend((preview.1 as u16).to_be_bytes());
    jpeg.extend((preview.0 as u16).to_be_bytes());
    jpeg.extend([0x01, 0x01, 0x11, 0x00, 0xFF, 0xD9]);
    let number = |value| long(Endian::Little, value);
    let user_crop = user_crop_percent.map(|edges| {
        let rationals = edges.map(|edge| [number(edge), number(100)].concat());
        (0xC7B5, 5, rationals.concat())
    });
    let holding = |jpeg_offset: u32| {
        let mut entries = vec![
            (0x0201, 4, number(jpeg_offset)),
            (0x0202, 4, number(jpeg.len() as u32)),
            (XMP_TAG, 1, xmp.as_bytes().to_vec()),
            (0xC612, 1, vec![1, 4, 0, 0]),
            (0xC620, 4, [number(FRAME.0), number(FRAME.1)].concat()),
            (0xC716, 2, format!("{application}\0").into_bytes()),
            (0xC71B, 2, format!("{rendered}\0").into_bytes()),
        ];
        entries.extend(user_crop.clone());
        tiff_holding(Endian::Little, &entries)
    };
    let mut file = holding(holding(0).len() as u32);
    file.extend(&jpeg);
    file
}

fn developed_by_lightroom() -> String {
    packet(
        "<crs:HasSettings>True</crs:HasSettings><crs:Exposure2012>+0.35</crs:Exposure2012><crs:CropConstrainToWarp>1</crs:CropConstrainToWarp>",
    )
}

fn set_crop(path: &Path, to: Option<Crop>) -> crate::Result<()> {
    let before = read_photo_metadata(path)?;
    let after = PhotoMetadata {
        crop: CropStatement::of(to),
        ..before.clone()
    };
    write_metadata_change(path, &MetadataChange::between(&before, &after))
}

fn xmp_inside(path: &Path) -> String {
    let packet = read_held_blocks(path).unwrap().xmp_packet.unwrap();
    String::from_utf8(packet).unwrap()
}

fn render_the_preview_again(path: &Path) {
    let mut bytes = fs::read(path).unwrap();
    let at = bytes
        .windows(RENDERED.len())
        .position(|window| window == RENDERED.as_bytes())
        .unwrap();
    bytes[at + 3] = b'7';
    fs::write(path, bytes).unwrap();
}

#[test]
fn a_crop_written_into_a_dng_shows_until_adobe_renders_the_preview_again() {
    let file = dng_showing(REDUCED, ADOBE, RENDERED, &developed_by_lightroom());
    let (_folder, path) = dng_beside(&file, None);
    assert_eq!(dng_crop_refusal(&path), None);

    set_crop(&path, Some(of_the_frames_shape())).unwrap();

    assert_eq!(
        read_photo_metadata(&path).unwrap().crop,
        CropStatement::Cropped(of_the_frames_shape())
    );
    let written = xmp_inside(&path);
    for kept in [
        "HasSettings>True<",
        "Exposure2012>+0.35<",
        "CropConstrainToWarp>1<",
        "photorig:WholePreview",
    ] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
    assert_eq!(crop_kept_off_the_dng_preview(&path), None);

    render_the_preview_again(&path);

    let shown = read_photo_metadata(&path).unwrap().crop;
    assert_eq!(shown, CropStatement::NoCrop);
    assert_eq!(
        crop_kept_off_the_dng_preview(&path),
        Some(of_the_frames_shape())
    );
    assert_eq!(
        dng_crop_refusal(&path),
        Some(DngCropRefusal::PreviewMayBeCropped)
    );
}

#[test]
fn removing_a_crop_from_a_dng_changes_no_other_setting() {
    let file = dng_showing(REDUCED, ADOBE, RENDERED, &developed_by_lightroom());
    let (_folder, path) = dng_beside(&file, None);
    set_crop(&path, Some(of_the_frames_shape())).unwrap();

    set_crop(&path, None).unwrap();

    let shown = read_photo_metadata(&path).unwrap().crop;
    assert_eq!(shown, CropStatement::NoCrop);
    let written = xmp_inside(&path);
    for kept in [
        "HasCrop>False<",
        "HasSettings>True<",
        "Exposure2012>+0.35<",
        "CropConstrainToWarp>1<",
    ] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
    assert!(!written.contains("CropLeft"), "{written}");
}

#[test]
fn a_crop_a_dng_cannot_take_is_refused_without_holding_back_what_came_with_it() {
    let cut_to_wide = packet(
        "<crs:HasCrop>True</crs:HasCrop><crs:CropLeft>0</crs:CropLeft><crs:CropTop>0.078125</crs:CropTop><crs:CropRight>1</crs:CropRight><crs:CropBottom>0.921875</crs:CropBottom>",
    );
    let applied = packet("<crs:AlreadyApplied>True</crs:AlreadyApplied>");
    let cases = [
        (
            dng_showing((1600, 900), ADOBE, RENDERED, &cut_to_wide),
            DngCropRefusal::PreviewAlreadyCropped,
        ),
        (
            dng_showing(REDUCED, ADOBE, RENDERED, &applied),
            DngCropRefusal::CropAlreadyApplied,
        ),
    ];
    for (file, refusal) in cases {
        let (_folder, path) = dng_beside(&file, None);
        assert_eq!(dng_crop_refusal(&path), Some(refusal));
        let before = read_photo_metadata(&path).unwrap();
        let cropped = PhotoMetadata {
            crop: CropStatement::Cropped(crop(0.2, 0.2, 0.8, 0.8, 0.0)),
            ..before.clone()
        };
        let change = MetadataChange::between(&before, &cropped);

        let refused = write_metadata_change(&path, &change);

        assert!(matches!(refused, Err(MetaError::DngCropRefused(why)) if why == refusal));
        assert_eq!(fs::read(&path).unwrap(), file, "{refusal}");

        let rated_too = change.and_rating(Rating::new(4).unwrap());
        assert!(write_metadata_change(&path, &rated_too).is_err());
        let after = read_photo_metadata(&path).unwrap();
        assert_eq!(after.rating, Rating::new(4).unwrap(), "{refusal}");
        assert!(!xmp_inside(&path).contains("CropLeft>0.2<"), "{refusal}");
    }
}

#[test]
fn a_crop_saved_into_a_dng_leaves_the_sidecar_unless_another_raw_reads_it() {
    let beside =
        packet("<crs:HasCrop>False</crs:HasCrop><crs:Exposure2012>+0.35</crs:Exposure2012>");
    for is_shared in [false, true] {
        let file = dng_showing(REDUCED, "A camera", RENDERED, &packet(""));
        let (folder, path) = dng_beside(&file, Some(&beside));
        if is_shared {
            fs::write(folder.path().join("L1000093.CR2"), b"the original").unwrap();
        }

        set_crop(&path, Some(of_the_frames_shape())).unwrap();

        let shown = read_photo_metadata(&path).unwrap();
        assert_eq!(
            shown.crop.stated_crop(),
            Some(of_the_frames_shape()),
            "{is_shared}"
        );
        let sidecar = fs::read_to_string(sidecar_of(folder.path())).unwrap();
        assert!(sidecar.contains("Exposure2012"), "{sidecar}");
        assert_eq!(sidecar.contains("HasCrop"), is_shared, "{sidecar}");
        assert!(!xmp_inside(&path).contains("WholePreview"));
    }
}

fn sidecar_of(folder: &Path) -> PathBuf {
    folder.join("L1000093.xmp")
}

#[test]
fn writing_all_of_a_dngs_metadata_never_writes_a_crop() {
    let file = dng_showing(REDUCED, "A camera", RENDERED, &packet(""));
    let (_folder, path) = dng_beside(&file, None);
    let mut whole = read_photo_metadata(&path).unwrap();
    whole.crop = CropStatement::Cropped(of_the_frames_shape());

    write_photo_metadata(&path, &whole).unwrap();

    assert_eq!(fs::read(&path).unwrap(), file);
}
