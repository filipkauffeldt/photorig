use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use moxcms::{
    ColorProfile, DataColorSpace, Layout, RenderingIntent, Transform8BitExecutor, TransformOptions,
};
use photorig_meta::{
    JpegSegments, adobe_rgb_1998_compatible_profile, icc_profile_is_srgb, read_jpeg_segments,
};
use photorig_preview::{CameraColorSpace, Preview, PreviewFormat, RawInfo, RgbaImage};
use rune::Pixels;

use crate::facts::is_jpeg;
use crate::library::Item;

const CONVERTED_AT_ONCE: usize = 16 * 1024;
const MOST_CACHED_PROFILES: usize = 32;
const FNV_128_OFFSET_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_128_PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

type SharedTransform = Option<Arc<Transform8BitExecutor>>;

#[derive(Clone, Default)]
pub(crate) struct DisplayColors {
    to_srgb: Option<Arc<Transform8BitExecutor>>,
}

impl DisplayColors {
    pub(crate) fn of(item: &Item) -> Self {
        let to_srgb = match item {
            Item::File { path, .. } => {
                profile_of_file(path).and_then(|profile| transform_to_srgb(&profile))
            }
            Item::Synthetic(_) => None,
        };
        Self { to_srgb }
    }

    pub(crate) fn of_jpeg_header(
        header: &JpegSegments,
        camera_color_space: Option<CameraColorSpace>,
    ) -> Self {
        let embedded_profile = header.icc_profile();
        let profile = source_profile(embedded_profile.as_deref(), camera_color_space);
        Self {
            to_srgb: profile.and_then(|profile| transform_to_srgb(&profile)),
        }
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

fn profile_of_file(path: &Path) -> Option<Vec<u8>> {
    match is_jpeg(path) {
        true => profile_of_jpeg(path),
        false => profile_of_raw(path),
    }
}

fn profile_of_jpeg(path: &Path) -> Option<Vec<u8>> {
    let header = read_jpeg_segments(BufReader::new(File::open(path).ok()?)).ok()?;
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

fn build_transform_to_srgb(profile: &[u8]) -> SharedTransform {
    if icc_profile_is_srgb(profile) {
        return None;
    }
    let source = ColorProfile::new_from_slice(profile).ok()?;
    if source.color_space != DataColorSpace::Rgb {
        return None;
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
        .ok()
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
    use photorig_meta::{
        ExifByteOrder, ExifColorSpace, ExifFacts, encode_exif_tiff, srgb_compatible_profile,
    };

    use super::*;

    const STORED: [u8; 3] = [128, 64, 64];
    const ADOBE_RGB_STORED_SHOWN_IN_SRGB: [u8; 3] = [146, 62, 62];

    fn solid_jpeg(color_space: ExifColorSpace) -> Vec<u8> {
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

    fn with_app_segment(jpeg: &[u8], marker: u8, payload: &[u8]) -> Vec<u8> {
        let length = u16::try_from(payload.len() + 2).unwrap();
        let mut with_segment = jpeg[..2].to_vec();
        with_segment.extend([0xff, marker]);
        with_segment.extend(length.to_be_bytes());
        with_segment.extend(payload);
        with_segment.extend(&jpeg[2..]);
        with_segment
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

        let first = cache.transform_to_srgb(&profile).unwrap();
        let second = cache.transform_to_srgb(&profile).unwrap();

        assert!(Arc::ptr_eq(&first, &second));
    }

    #[test]
    fn a_reused_transform_converts_like_a_fresh_one() {
        let mut cache = TransformCache::default();
        let profile = adobe_rgb_1998_compatible_profile();
        let fresh = build_transform_to_srgb(&profile).unwrap();
        cache.transform_to_srgb(&profile);
        let reused = cache.transform_to_srgb(&profile).unwrap();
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

        assert!(cache.transform_to_srgb(&profile).is_none());
        assert!(cache.transform_to_srgb(&profile).is_none());
    }

    #[test]
    fn keeps_working_after_more_profiles_than_it_remembers() {
        let mut cache = TransformCache::default();
        let adobe = adobe_rgb_1998_compatible_profile();
        for variation in 0..=MOST_CACHED_PROFILES {
            cache.transform_to_srgb(&[adobe.as_slice(), &[variation as u8]].concat());
        }

        assert!(cache.transform_to_srgb(&adobe).is_some());
    }

    #[test]
    fn leaves_the_values_of_an_srgb_photo_alone() {
        let folder = tempfile::tempdir().unwrap();
        let photo = photo_at(folder.path(), "a.jpg", &solid_jpeg(ExifColorSpace::Srgb));

        assert!(!DisplayColors::of(&photo).changes_pixels());
        assert_close_to(&shown(&photo), STORED);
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
}
