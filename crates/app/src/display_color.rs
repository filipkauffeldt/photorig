use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use moxcms::{
    ColorProfile, DataColorSpace, Layout, ParsingOptions, RenderingIntent, ToneReprCurve,
    Transform8BitExecutor, TransformOptions, WHITE_POINT_D50, Xyzd,
};
use photorig_core::{is_picture_path, is_video_path};
use photorig_meta::{JpegSegments, adobe_rgb_1998_compatible_profile, read_jpeg_segments};
use photorig_preview::{CameraColorSpace, Preview, PreviewFormat, RawInfo, RgbaImage};
use rune::Pixels;

use crate::clip_picture::{movie_for_pictures, picture_file_of, read_stored_picture};
use crate::facts::is_jpeg;
use crate::library::Item;
use crate::picture_file;

const SRGB_COLORANT_TOLERANCE: f64 = 0.003;
const SRGB_CURVE_TOLERANCE: f32 = 0.003;
const SRGB_CURVE_SAMPLES: u16 = 33;
// A sampled curve can hold one entry per 16-bit value, more than moxcms reads by default.
const MOST_CURVE_ENTRIES: usize = 1 << 16;
const CONVERTED_AT_ONCE: usize = 16 * 1024;
const MOST_CACHED_PROFILES: usize = 32;
const FNV_128_OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

type SharedTransform = Result<Option<Arc<Transform8BitExecutor>>, UnusableProfile>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum UnusableProfile {
    #[error("its color profile is damaged")]
    Damaged,
    #[error("its color profile is not RGB")]
    NotRgb,
    #[error("its color profile is of an unsupported kind")]
    Unsupported,
}

#[derive(Clone, Default)]
pub(crate) struct DisplayColors {
    to_srgb: Option<Arc<Transform8BitExecutor>>,
}

impl DisplayColors {
    pub(crate) fn of(item: &Item) -> Self {
        let profile = match item {
            Item::File { path, .. } => profile_of_file(path),
            Item::Synthetic(_) => None,
        };
        Self::of_profile(profile.as_deref())
    }

    pub(crate) fn of_profile(profile: Option<&[u8]>) -> Self {
        Self {
            to_srgb: profile.and_then(transform_for_display),
        }
    }

    pub(crate) fn of_jpeg_header(
        header: &JpegSegments,
        camera_color_space: Option<CameraColorSpace>,
    ) -> Self {
        let embedded_profile = header.icc_profile();
        let profile = source_profile(embedded_profile.as_deref(), camera_color_space);
        Self::of_profile(profile.as_deref())
    }

    pub(crate) fn of_jpeg(jpeg: &[u8]) -> Self {
        Self::of_profile(profile_in_jpeg(jpeg).as_deref())
    }

    pub(crate) fn changes_pixels(&self) -> bool {
        self.to_srgb.is_some()
    }

    pub(crate) fn show(&self, texture: &Pixels, mut picture: RgbaImage) {
        if let Some(transform) = &self.to_srgb {
            convert_in_place(transform, &mut picture.pixels);
        }
        texture.set(picture.width, picture.height, picture.pixels);
    }
}

pub(crate) fn source_profile(
    embedded_profile: Option<&[u8]>,
    camera_color_space: Option<CameraColorSpace>,
) -> Option<Cow<'_, [u8]>> {
    match (embedded_profile, camera_color_space) {
        (Some(profile), _) => Some(Cow::Borrowed(profile)),
        (None, Some(CameraColorSpace::AdobeRgb)) => {
            Some(Cow::Owned(adobe_rgb_1998_compatible_profile()))
        }
        (None, _) => None,
    }
}

pub(crate) fn convert_pixels_to_srgb(
    profile: &[u8],
    rgba: &mut [u8],
) -> Result<(), UnusableProfile> {
    if let Some(transform) = transform_to_srgb(profile)? {
        convert_in_place(&transform, rgba);
    }
    Ok(())
}

fn transform_for_display(profile: &[u8]) -> Option<Arc<Transform8BitExecutor>> {
    transform_to_srgb(profile).ok().flatten()
}

fn profile_of_file(path: &Path) -> Option<Vec<u8>> {
    if is_video_path(path) {
        return profile_of_clip(path);
    }
    match (is_jpeg(path), is_picture_path(path)) {
        (true, _) => profile_of_jpeg(path),
        (_, true) => picture_file::header_of(path).ok()?.icc_profile,
        (false, false) => profile_of_raw(path),
    }
}

fn profile_of_clip(path: &Path) -> Option<Vec<u8>> {
    let movie = movie_for_pictures(path);
    if movie.pictures.is_empty() {
        return profile_of_jpeg(&picture_file_of(path)?);
    }
    let largest_picture = read_stored_picture(path, movie.pictures.last()).ok()?;
    profile_in_jpeg(largest_picture.as_slice())
}

fn profile_of_jpeg(path: &Path) -> Option<Vec<u8>> {
    profile_in_jpeg(BufReader::new(File::open(path).ok()?))
}

fn profile_in_jpeg(jpeg: impl Read) -> Option<Vec<u8>> {
    let header = read_jpeg_segments(jpeg).ok()?;
    let camera_color_space = header
        .exif_tiff()
        .and_then(|tiff| RawInfo::from_bytes(tiff).ok())
        .and_then(|info| info.color_space);
    source_profile(header.icc_profile().as_deref(), camera_color_space).map(Cow::into_owned)
}

fn profile_of_raw(path: &Path) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let info = RawInfo::from_reader(&mut file).ok()?;
    let embedded_profile = info
        .full_jpeg()
        .or(info.previews.last())
        .filter(|preview| preview.format == PreviewFormat::Jpeg)
        .and_then(|preview| profile_in_embedded_jpeg(&mut file, preview));
    source_profile(embedded_profile.as_deref(), info.color_space).map(Cow::into_owned)
}

fn profile_in_embedded_jpeg(file: &mut File, preview: &Preview) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(preview.file_offset)).ok()?;
    read_jpeg_segments(BufReader::new(file.take(preview.byte_length)))
        .ok()?
        .icc_profile()
}

fn transform_to_srgb(profile: &[u8]) -> SharedTransform {
    static TRANSFORMS: OnceLock<Mutex<TransformCache>> = OnceLock::new();
    TRANSFORMS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .transform_to_srgb(profile)
}

#[derive(Default)]
struct TransformCache {
    by_fingerprint: HashMap<u128, SharedTransform>,
}

impl TransformCache {
    fn transform_to_srgb(&mut self, profile: &[u8]) -> SharedTransform {
        let fingerprint = fingerprint_of(profile);
        if let Some(known) = self.by_fingerprint.get(&fingerprint) {
            return known.clone();
        }
        let built = build_transform_to_srgb(profile);
        if self.by_fingerprint.len() >= MOST_CACHED_PROFILES {
            self.by_fingerprint.clear();
        }
        self.by_fingerprint.insert(fingerprint, built.clone());
        built
    }
}

fn fingerprint_of(profile: &[u8]) -> u128 {
    profile.iter().fold(FNV_128_OFFSET_BASIS, |hash, &byte| {
        (hash ^ u128::from(byte)).wrapping_mul(FNV_128_PRIME)
    })
}

pub(crate) fn icc_profile_is_grey(profile: &[u8]) -> bool {
    parsed_profile(profile).is_some_and(|profile| profile.color_space == DataColorSpace::Gray)
}

pub(crate) fn icc_profile_is_srgb(profile: &[u8]) -> bool {
    parsed_profile(profile).is_some_and(|profile| is_srgb(&profile))
}

fn parsed_profile(profile: &[u8]) -> Option<ColorProfile> {
    let options = ParsingOptions {
        max_allowed_trc_size: MOST_CURVE_ENTRIES,
        ..ParsingOptions::default()
    };
    ColorProfile::new_from_slice_with_options(profile, options).ok()
}

fn is_srgb(profile: &ColorProfile) -> bool {
    let srgb = ColorProfile::new_srgb();
    let colorants = [
        (profile.red_colorant, srgb.red_colorant),
        (profile.green_colorant, srgb.green_colorant),
        (profile.blue_colorant, srgb.blue_colorant),
    ];
    // Version 2 profiles record the device's white, version 4 profiles the D50 connection space's.
    let is_srgb_media_white = |white: Xyzd| {
        [srgb.media_white_point, Some(WHITE_POINT_D50.to_xyzd())]
            .into_iter()
            .flatten()
            .any(|expected| is_close(white, expected))
    };
    profile.color_space == DataColorSpace::Rgb
        && colorants
            .into_iter()
            .all(|(found, expected)| is_close(found, expected))
        && profile.media_white_point.is_some_and(is_srgb_media_white)
        && [&profile.red_trc, &profile.green_trc, &profile.blue_trc]
            .into_iter()
            .all(|curve| follows_curve_of(curve.as_ref(), srgb.red_trc.as_ref()))
}

fn is_close(found: Xyzd, expected: Xyzd) -> bool {
    [
        found.x - expected.x,
        found.y - expected.y,
        found.z - expected.z,
    ]
    .iter()
    .all(|difference| difference.abs() <= SRGB_COLORANT_TOLERANCE)
}

fn follows_curve_of(found: Option<&ToneReprCurve>, expected: Option<&ToneReprCurve>) -> bool {
    let evaluator = |curve: Option<&ToneReprCurve>| curve?.make_linear_evaluator().ok();
    let (Some(found), Some(expected)) = (evaluator(found), evaluator(expected)) else {
        return false;
    };
    (0..SRGB_CURVE_SAMPLES).all(|step| {
        let encoded = f32::from(step) / f32::from(SRGB_CURVE_SAMPLES - 1);
        let difference = found.evaluate_value(encoded) - expected.evaluate_value(encoded);
        difference.abs() <= SRGB_CURVE_TOLERANCE
    })
}

fn build_transform_to_srgb(profile: &[u8]) -> SharedTransform {
    let source = parsed_profile(profile).ok_or(UnusableProfile::Damaged)?;
    let source = match source.color_space {
        DataColorSpace::Rgb => source,
        DataColorSpace::Gray => rgb_with_the_grey_curve(source).ok_or(UnusableProfile::NotRgb)?,
        _ => return Err(UnusableProfile::NotRgb),
    };
    if is_srgb(&source) {
        return Ok(None);
    }
    let options = TransformOptions {
        rendering_intent: RenderingIntent::RelativeColorimetric,
        ..TransformOptions::default()
    };
    source
        .create_transform_8bit(
            Layout::Rgba,
            &ColorProfile::new_srgb(),
            Layout::Rgba,
            options,
        )
        .map(Some)
        .map_err(|_| UnusableProfile::Unsupported)
}

// Grey pixels hold equal red, green and blue. With sRGB's primaries and the grey curve in each
// channel they come out as that grey.
fn rgb_with_the_grey_curve(grey: ColorProfile) -> Option<ColorProfile> {
    let curve = grey.gray_trc?;
    let mut rgb = ColorProfile::new_srgb();
    rgb.red_trc = Some(curve.clone());
    rgb.green_trc = Some(curve.clone());
    rgb.blue_trc = Some(curve);
    rgb.cicp = None;
    Some(rgb)
}

fn convert_in_place(transform: &Arc<Transform8BitExecutor>, rgba: &mut [u8]) {
    let mut converted = [0; CONVERTED_AT_ONCE];
    for chunk in rgba.chunks_mut(CONVERTED_AT_ONCE) {
        let converted = &mut converted[..chunk.len()];
        transform
            .transform(chunk, converted)
            .expect("both buffers hold the same whole RGBA pixels");
        chunk.copy_from_slice(converted);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use moxcms::curve_from_gamma;
    use photorig_meta::{
        ExifByteOrder, ExifColorSpace, ExifFacts, encode_exif_tiff, srgb_compatible_profile,
    };

    use super::*;
    use crate::picture_file::tests::png_of;

    pub(crate) const STORED: [u8; 3] = [128, 64, 64];
    pub(crate) const ADOBE_RGB_STORED_SHOWN_IN_SRGB: [u8; 3] = [146, 62, 62];

    pub(crate) fn solid_jpeg(color_space: ExifColorSpace) -> Vec<u8> {
        let [red, green, blue] = STORED;
        let picture = RgbaImage {
            width: 64,
            height: 48,
            pixels: [red, green, blue, 255].repeat(64 * 48),
        };
        let jpeg = photorig_preview::encode_jpeg(&picture, 100).unwrap();
        let tiff = encode_exif_tiff(&exif_in(color_space), ExifByteOrder::LittleEndian);
        with_app_segment(&jpeg, 0xe1, &[b"Exif\0\0".as_slice(), &tiff].concat())
    }

    fn exif_in(color_space: ExifColorSpace) -> ExifFacts {
        ExifFacts {
            camera_make: None,
            camera: Default::default(),
            software: None,
            capture_time: None,
            capture_offset: None,
            shooting: Default::default(),
            pixel_size: (64, 48),
            color_space,
            gps: None,
        }
    }

    pub(crate) fn with_app_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
        let length = u16::try_from(payload.len() + 2).unwrap();
        let mut with_segment = jpeg[..2].to_vec();
        with_segment.extend([0xff, marker]);
        with_segment.extend(length.to_be_bytes());
        with_segment.extend(payload);
        with_segment.extend(&jpeg[2..]);
        with_segment
    }

    pub(crate) fn assert_says_srgb(jpeg: &[u8]) {
        let header = photorig_meta::read_jpeg_segments(jpeg).unwrap();
        let exif = RawInfo::from_bytes(header.exif_tiff().unwrap()).unwrap();
        assert_eq!(header.icc_profile(), Some(srgb_compatible_profile()));
        assert_eq!(exif.color_space, Some(CameraColorSpace::Srgb));
    }

    pub(crate) fn assert_color_at(jpeg: &[u8], column: u32, row: u32, expected: [u8; 3]) {
        let image = photorig_preview::decode_jpeg(jpeg, None).unwrap();
        let start = ((row * image.width + column) * 4) as usize;
        let found = &image.pixels[start..start + 3];
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(&found, expected)| found.abs_diff(expected) <= 3),
            "shows {found:?}, expected {expected:?}"
        );
    }

    fn photo_at(folder: &Path, name: &str, bytes: &[u8]) -> Item {
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        Item::File {
            path,
            companion: None,
            voice_memo: None,
        }
    }

    pub(crate) fn adobe_rgb_photo_in(folder: &Path) -> Item {
        photo_at(folder, "adobe.jpg", &solid_jpeg(ExifColorSpace::AdobeRgb))
    }

    pub(crate) fn assert_shows_adobe_rgb_in_srgb(texture: &Pixels) {
        assert_close_to(texture, ADOBE_RGB_STORED_SHOWN_IN_SRGB);
    }

    fn assert_close_to(texture: &Pixels, expected: [u8; 3]) {
        let first_pixel = texture
            .with_rgba(|_, _, rgba| [rgba[0], rgba[1], rgba[2]])
            .expect("the texture holds a picture");
        assert!(
            first_pixel
                .iter()
                .zip(expected)
                .all(|(found, wanted)| found.abs_diff(wanted) <= 3),
            "shows {first_pixel:?}, expected {expected:?}"
        );
    }

    fn shown(photo: &Item) -> Pixels {
        let texture = Pixels::new();
        DisplayColors::of(photo).show(&texture, photo.thumbnail(64).unwrap());
        texture
    }

    #[test]
    fn shows_a_photo_the_camera_marked_adobe_rgb_in_srgb() {
        let folder = tempfile::tempdir().unwrap();
        let photo = adobe_rgb_photo_in(folder.path());

        assert_shows_adobe_rgb_in_srgb(&shown(&photo));
    }

    #[test]
    fn shows_a_photo_with_an_embedded_adobe_rgb_profile_in_srgb() {
        let folder = tempfile::tempdir().unwrap();
        let chunk = [
            b"ICC_PROFILE\0\x01\x01".as_slice(),
            &adobe_rgb_1998_compatible_profile(),
        ]
        .concat();
        let jpeg = with_app_segment(&solid_jpeg(ExifColorSpace::Uncalibrated), 0xe2, &chunk);
        let photo = photo_at(folder.path(), "a.jpg", &jpeg);

        assert_shows_adobe_rgb_in_srgb(&shown(&photo));
    }

    fn adobe_rgb_pixels() -> Vec<u8> {
        [10, 200, 90, 255, 128, 64, 64, 255, 250, 250, 5, 128].repeat(500)
    }

    #[test]
    fn reuses_the_transform_built_for_a_profile() {
        let mut cache = TransformCache::default();
        let profile = adobe_rgb_1998_compatible_profile();

        let first = cache.transform_to_srgb(&profile).unwrap().unwrap();
        let second = cache.transform_to_srgb(&profile).unwrap().unwrap();

        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_reused_transform_converts_like_a_fresh_one() {
        let mut cache = TransformCache::default();
        let profile = adobe_rgb_1998_compatible_profile();
        let fresh = build_transform_to_srgb(&profile).unwrap().unwrap();
        let _ = cache.transform_to_srgb(&profile);
        let reused = cache.transform_to_srgb(&profile).unwrap().unwrap();
        let mut converted_by_fresh = adobe_rgb_pixels();
        let mut converted_by_reused = adobe_rgb_pixels();

        convert_in_place(&fresh, &mut converted_by_fresh);
        convert_in_place(&reused, &mut converted_by_reused);

        assert_eq!(converted_by_fresh, converted_by_reused);
        assert_ne!(converted_by_reused, adobe_rgb_pixels());
    }

    #[test]
    fn keeps_skipping_an_srgb_profile_once_it_is_remembered() {
        let mut cache = TransformCache::default();
        let profile = srgb_compatible_profile();

        assert!(matches!(cache.transform_to_srgb(&profile), Ok(None)));
        assert!(matches!(cache.transform_to_srgb(&profile), Ok(None)));
    }

    #[test]
    fn keeps_working_after_more_profiles_than_it_remembers() {
        let mut cache = TransformCache::default();
        let adobe = adobe_rgb_1998_compatible_profile();
        for variation in 0..=MOST_CACHED_PROFILES {
            let _ = cache.transform_to_srgb(&[adobe.as_slice(), &[variation as u8]].concat());
        }

        assert!(matches!(cache.transform_to_srgb(&adobe), Ok(Some(_))));
    }

    #[test]
    fn leaves_the_values_of_an_srgb_photo_alone() {
        let folder = tempfile::tempdir().unwrap();
        let photo = photo_at(folder.path(), "a.jpg", &solid_jpeg(ExifColorSpace::Srgb));

        assert!(!DisplayColors::of(&photo).changes_pixels());
        assert_close_to(&shown(&photo), STORED);
    }

    fn encoded(change: impl FnOnce(&mut ColorProfile)) -> Vec<u8> {
        let mut profile = ColorProfile::new_srgb();
        profile.cicp = None;
        change(&mut profile);
        profile.encode().unwrap()
    }

    fn with_curve(curve: ToneReprCurve) -> Vec<u8> {
        encoded(|profile| {
            profile.red_trc = Some(curve.clone());
            profile.green_trc = Some(curve.clone());
            profile.blue_trc = Some(curve);
        })
    }

    fn sampled_srgb_curve(entries: u32) -> ToneReprCurve {
        let curve = ColorProfile::new_srgb().red_trc.unwrap();
        let srgb = curve.make_linear_evaluator().unwrap();
        let sample = |step| srgb.evaluate_value(step as f32 / (entries - 1) as f32);
        ToneReprCurve::Lut(
            (0..entries)
                .map(|step| (sample(step) * 65535.0).round() as u16)
                .collect(),
        )
    }

    #[test]
    fn accepts_the_srgb_profile_the_app_generates() {
        assert!(icc_profile_is_srgb(&srgb_compatible_profile()));
    }

    #[test]
    fn accepts_an_srgb_profile_whose_media_white_is_d50() {
        let profile =
            encoded(|profile| profile.media_white_point = Some(WHITE_POINT_D50.to_xyzd()));

        assert!(icc_profile_is_srgb(&profile));
    }

    #[test]
    fn accepts_sampled_srgb_curves_up_to_one_entry_per_16_bit_value() {
        for entries in [1024, 1 << 16] {
            let profile = with_curve(sampled_srgb_curve(entries));

            assert!(icc_profile_is_srgb(&profile), "{entries} entries");
        }
    }

    #[test]
    fn refuses_other_colorants_whatever_the_profile_is_called() {
        let profile = encoded(|profile| {
            let adobe = ColorProfile::new_adobe_rgb();
            profile.green_colorant = adobe.green_colorant;
        });

        assert!(!icc_profile_is_srgb(&profile));
    }

    #[test]
    fn refuses_a_plain_gamma_curve() {
        assert!(!icc_profile_is_srgb(&with_curve(curve_from_gamma(2.2))));
    }

    #[test]
    fn refuses_some_other_media_white() {
        let profile = encoded(|profile| {
            profile.media_white_point = Some(Xyzd::new(1.05, 1.0, 1.089));
        });

        assert!(!icc_profile_is_srgb(&profile));
    }

    #[test]
    fn refuses_bytes_that_are_not_a_readable_rgb_matrix_profile() {
        let srgb = srgb_compatible_profile();
        let mut grey = srgb.clone();
        grey[16..20].copy_from_slice(b"GRAY");
        let mut endless_tag_table = srgb.clone();
        endless_tag_table[128..132].copy_from_slice(&u32::MAX.to_be_bytes());
        let mut without_red_colorant = srgb.clone();
        let red_colorant = srgb.windows(4).position(|name| name == b"rXYZ").unwrap();
        without_red_colorant[red_colorant..red_colorant + 4].copy_from_slice(b"none");

        for bytes in [
            &grey,
            &endless_tag_table,
            &without_red_colorant,
            &srgb[..srgb.len() / 2],
            b"not a profile",
            &[],
        ] {
            assert!(!icc_profile_is_srgb(bytes), "{} bytes", bytes.len());
        }
    }

    #[test]
    fn the_generated_adobe_rgb_profile_reads_as_published() {
        let profile = parsed_profile(&adobe_rgb_1998_compatible_profile()).unwrap();
        let published = ColorProfile::new_adobe_rgb();

        assert!(is_close(profile.red_colorant, published.red_colorant));
        assert!(is_close(profile.green_colorant, published.green_colorant));
        assert!(is_close(profile.blue_colorant, published.blue_colorant));
        assert!(is_close(
            profile.media_white_point.unwrap(),
            Xyzd::new(0.9505, 1.0, 1.0890)
        ));
        for curve in [profile.red_trc, profile.green_trc, profile.blue_trc] {
            assert_eq!(curve, Some(ToneReprCurve::Lut(vec![563])));
        }
    }

    #[test]
    fn finds_the_adobe_rgb_raw_samples() {
        let Some(samples) = std::env::var_os("PHOTORIG_RAW_SAMPLES") else {
            return;
        };
        let orf = Path::new(&samples).join("orf/E-M1MarkIII__3160531.ORF");
        if !orf.exists() {
            return;
        }

        assert!(
            DisplayColors::of(&Item::File {
                path: orf,
                companion: None,
                voice_memo: None,
            })
            .changes_pixels()
        );
    }

    #[test]
    fn shows_a_pictures_rgb_or_grey_profile_in_srgb() {
        let folder = tempfile::tempdir().unwrap();
        let [red, green, blue] = STORED;
        for (name, pixel, profile, expected) in [
            (
                "adobe.png",
                &[red, green, blue][..],
                Some(adobe_rgb_1998_compatible_profile().to_vec()),
                ADOBE_RGB_STORED_SHOWN_IN_SRGB,
            ),
            ("grey.png", &[32], Some(grey_gamma_2_2_profile()), [26; 3]),
            ("untagged.png", &[32], None, [32; 3]),
        ] {
            let photo = photo_at(folder.path(), name, &png_of((8, 8), pixel, profile, None));

            assert_close_to(&shown(&photo), expected);
        }
    }

    pub(crate) fn grey_gamma_2_2_profile() -> Vec<u8> {
        ColorProfile::new_gray_with_gamma(2.2).encode().unwrap()
    }
}
