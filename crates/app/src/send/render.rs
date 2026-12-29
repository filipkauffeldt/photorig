use std::path::Path;

use photorig_core::{Orientation, is_picture_path};
use photorig_meta::{Crop, PhotoMetadata};
use photorig_preview::{
    RawFile, RgbaImage, decode_jpeg, encode_jpeg, orient, resize_to_fit_lanczos,
};

use super::crop_pixels::cut_out;
use super::error::SendError;
use super::metadata::embed_in_upright_jpeg;
use super::options::LOWEST_JPEG_QUALITY;
use super::reduced_decode::decode_with_detail_to_spare;
use super::source_facts::{
    SourceFacts, convert_to_srgb, facts_in_jpeg, facts_of_raw, has_grey_profile, is_jpeg_preview,
    largest_embedded_preview, read_source_facts,
};
use super::watermark::{Watermark, apply_watermark};
use crate::crop_geometry::crop_rectangle_in_picture;
use crate::facts::is_jpeg;
use crate::picture_file;

const SHRINK_NUMERATOR: u32 = 9;
const SHRINK_DENOMINATOR: u32 = 10;
const SMALLEST_LONG_EDGE: u32 = 64;
const BYTES_PER_MEGABYTE: f64 = 1_000_000.0;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RenderSpec {
    pub(crate) quality: u8,
    pub(crate) size_limit_bytes: Option<u64>,
    pub(crate) crop: Option<Crop>,
    pub(crate) long_edge: Option<u32>,
    pub(crate) convert_to_srgb: bool,
    pub(crate) watermark: Option<Watermark>,
    pub(crate) orientation: Orientation,
}

pub(crate) fn render_jpeg(
    source: &Path,
    spec: &RenderSpec,
    metadata: &PhotoMetadata,
) -> Result<Vec<u8>, SendError> {
    let decoded = decode_stored_pixels(source)?;
    render_decoded(source, decoded, spec, metadata)
}

// As `render_jpeg`, but decoding no more of a JPEG or raw than keeps the resized picture sharp.
pub(crate) fn render_jpeg_from_a_reduced_decode(
    source: &Path,
    spec: &RenderSpec,
    metadata: &PhotoMetadata,
) -> Result<Vec<u8>, SendError> {
    let decoded = match spec.long_edge {
        Some(long_edge) => decode_with_detail_to_spare(source, long_edge, spec.crop)?,
        None => decode_stored_pixels(source)?,
    };
    render_decoded(source, decoded, spec, metadata)
}

fn render_decoded(
    source: &Path,
    (stored, source_facts): (RgbaImage, SourceFacts),
    spec: &RenderSpec,
    metadata: &PhotoMetadata,
) -> Result<Vec<u8>, SendError> {
    let upright = orient(stored, spec.orientation);
    let cropped = crop_if_asked(upright, spec);
    let sized = shrink_to_long_edge(cropped, spec.long_edge, source)?;
    let (colored, source_facts) = convert_to_srgb_if_asked(sized, source_facts, spec, source)?;
    let marked = watermark_if_asked(colored, spec, source)?;
    encode_to_fit(source, marked, spec, metadata, &source_facts)
}

fn decode_stored_pixels(source: &Path) -> Result<(RgbaImage, SourceFacts), SendError> {
    match (is_jpeg(source), is_picture_path(source)) {
        (true, _) => decode_jpeg_file(source),
        (_, true) => decode_picture_file(source),
        (false, false) => decode_largest_embedded_jpeg(source),
    }
}

fn decode_picture_file(source: &Path) -> Result<(RgbaImage, SourceFacts), SendError> {
    let picture = picture_file::decode_while_wanted(source, None, &|| true)
        .map_err(|failure| SendError::undecodable(source, failure))?;
    Ok((picture.pixels, read_source_facts(source)?))
}

fn decode_jpeg_file(source: &Path) -> Result<(RgbaImage, SourceFacts), SendError> {
    let bytes = std::fs::read(source).map_err(|failure| SendError::unreadable(source, failure))?;
    let pixels =
        decode_jpeg(&bytes, None).map_err(|failure| SendError::undecodable(source, failure))?;
    Ok((pixels, facts_in_jpeg(source, &bytes[..])?))
}

fn decode_largest_embedded_jpeg(source: &Path) -> Result<(RgbaImage, SourceFacts), SendError> {
    let mut file =
        RawFile::open(source).map_err(|failure| SendError::undecodable(source, failure))?;
    let preview = largest_embedded_preview(&file.info)
        .ok_or_else(|| SendError::undecodable(source, file.info.missing_preview()))?;
    let bytes = file
        .read(&preview)
        .map_err(|failure| SendError::unreadable(source, failure))?;
    let pixels = preview
        .decode(&bytes, None)
        .map_err(|failure| SendError::undecodable(source, failure))?;
    let jpeg_bytes = is_jpeg_preview(&preview).then_some(&bytes[..]);
    Ok((pixels, facts_of_raw(source, file.info, jpeg_bytes)?))
}

fn crop_if_asked(upright: RgbaImage, spec: &RenderSpec) -> RgbaImage {
    let Some(crop) = spec.crop else {
        return upright;
    };
    let rectangle = crop_rectangle_in_picture(
        crop,
        spec.orientation,
        upright.width as f32,
        upright.height as f32,
    );
    match rectangle.and_then(|rectangle| cut_out(&upright, rectangle)) {
        Some(cut) => cut,
        None => upright,
    }
}

fn shrink_to_long_edge(
    image: RgbaImage,
    long_edge: Option<u32>,
    source: &Path,
) -> Result<RgbaImage, SendError> {
    match long_edge {
        Some(long_edge) => resize_to_fit_lanczos(image, long_edge)
            .map_err(|failure| SendError::undecodable(source, failure)),
        None => Ok(image),
    }
}

fn convert_to_srgb_if_asked(
    mut image: RgbaImage,
    source_facts: SourceFacts,
    spec: &RenderSpec,
    source: &Path,
) -> Result<(RgbaImage, SourceFacts), SendError> {
    if !spec.convert_to_srgb && !has_grey_profile(&source_facts) {
        return Ok((image, source_facts));
    }
    let converted_facts = convert_to_srgb(source, source_facts, &mut image.pixels)?;
    Ok((image, converted_facts))
}

fn watermark_if_asked(
    image: RgbaImage,
    spec: &RenderSpec,
    source: &Path,
) -> Result<RgbaImage, SendError> {
    let Some(watermark) = &spec.watermark else {
        return Ok(image);
    };
    apply_watermark(image, watermark).map_err(|failure| SendError::Unwatermarkable {
        path: source.to_owned(),
        failure,
    })
}

fn encode_to_fit(
    source: &Path,
    image: RgbaImage,
    spec: &RenderSpec,
    metadata: &PhotoMetadata,
    source_facts: &SourceFacts,
) -> Result<Vec<u8>, SendError> {
    let encode = |image: &RgbaImage, quality: u8| {
        encode_with_metadata(source, image, quality, metadata, source_facts)
    };
    let Some(limit) = spec.size_limit_bytes else {
        return encode(&image, spec.quality);
    };
    let mut image = image;
    loop {
        if let Some(fitting) = best_quality_that_fits(&image, spec.quality, limit, &encode)? {
            return Ok(fitting);
        }
        image = one_step_smaller(image, source, limit)?;
    }
}

fn best_quality_that_fits(
    image: &RgbaImage,
    wanted_quality: u8,
    limit: u64,
    encode: &impl Fn(&RgbaImage, u8) -> Result<Vec<u8>, SendError>,
) -> Result<Option<Vec<u8>>, SendError> {
    let wanted_quality = wanted_quality.max(LOWEST_JPEG_QUALITY);
    let wanted = encode(image, wanted_quality)?;
    if fits(&wanted, limit) {
        return Ok(Some(wanted));
    }
    let lowest = encode(image, LOWEST_JPEG_QUALITY)?;
    if !fits(&lowest, limit) {
        return Ok(None);
    }
    let (mut fitting_quality, mut best) = (LOWEST_JPEG_QUALITY, lowest);
    let mut too_big_quality = wanted_quality;
    while too_big_quality - fitting_quality > 1 {
        let middle = fitting_quality + (too_big_quality - fitting_quality) / 2;
        let candidate = encode(image, middle)?;
        match fits(&candidate, limit) {
            true => (fitting_quality, best) = (middle, candidate),
            false => too_big_quality = middle,
        }
    }
    Ok(Some(best))
}

fn fits(jpeg: &[u8], limit: u64) -> bool {
    jpeg.len() as u64 <= limit
}

fn one_step_smaller(image: RgbaImage, source: &Path, limit: u64) -> Result<RgbaImage, SendError> {
    let long_edge = image.width.max(image.height);
    let smaller_edge = long_edge * SHRINK_NUMERATOR / SHRINK_DENOMINATOR;
    if smaller_edge < SMALLEST_LONG_EDGE {
        return Err(SendError::CannotFitSizeLimit {
            path: source.to_owned(),
            megabytes: limit as f64 / BYTES_PER_MEGABYTE,
        });
    }
    resize_to_fit_lanczos(image, smaller_edge)
        .map_err(|failure| SendError::undecodable(source, failure))
}

fn encode_with_metadata(
    source: &Path,
    image: &RgbaImage,
    quality: u8,
    metadata: &PhotoMetadata,
    source_facts: &SourceFacts,
) -> Result<Vec<u8>, SendError> {
    let unencodable = |failure: String| SendError::Unencodable {
        path: source.to_owned(),
        message: failure,
    };
    let encoded =
        encode_jpeg(image, quality).map_err(|failure| unencodable(failure.to_string()))?;
    embed_in_upright_jpeg(&encoded, metadata, source_facts)
        .map_err(|failure| unencodable(failure.to_string()))
}

#[cfg(test)]
mod tests {
    use photorig_meta::{
        ExifColorSpace, adobe_rgb_1998_compatible_profile, srgb_compatible_profile,
    };

    use super::*;
    use crate::display_color::UnusableProfile;
    use crate::display_color::tests::grey_gamma_2_2_profile;
    use crate::display_color::tests::{
        ADOBE_RGB_STORED_SHOWN_IN_SRGB, STORED, assert_color_at, assert_says_srgb, solid_jpeg,
        with_app_segment,
    };
    use crate::picture_file::tests::png_of;
    use crate::send::source_facts::UnknownColors;

    fn noisy_picture(width: u32, height: u32) -> RgbaImage {
        let mut pixels = Vec::new();
        let mut value = 0x2Du32;
        for row in 0..height {
            for column in 0..width {
                value = value.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let noise = (value >> 16) as u8 / 4;
                pixels.extend_from_slice(&[
                    (column * 255 / width) as u8 / 2 + noise,
                    (row * 255 / height) as u8 / 2 + noise,
                    noise,
                    255,
                ]);
            }
        }
        RgbaImage {
            width,
            height,
            pixels,
        }
    }

    fn source_jpeg(folder: &Path) -> std::path::PathBuf {
        let source = folder.join("source.jpg");
        let encoded = encode_jpeg(&noisy_picture(640, 480), 95).unwrap();
        std::fs::write(&source, encoded).unwrap();
        source
    }

    fn spec() -> RenderSpec {
        RenderSpec {
            quality: 90,
            size_limit_bytes: None,
            crop: None,
            long_edge: None,
            convert_to_srgb: false,
            watermark: None,
            orientation: Orientation::Normal,
        }
    }

    fn rendered(source: &Path, spec: &RenderSpec) -> Vec<u8> {
        render_jpeg(source, spec, &PhotoMetadata::default()).unwrap()
    }

    fn decoded_size(jpeg: &[u8]) -> (u32, u32) {
        let image = decode_jpeg(jpeg, None).unwrap();
        (image.width, image.height)
    }

    #[test]
    fn sending_a_heif_as_a_jpeg_says_that_its_picture_is_hevc() {
        let folder = tempfile::tempdir().unwrap();
        let source = folder.path().join("a.HIF");
        std::fs::write(&source, crate::facts::tests::BARE_HEIF).unwrap();

        let failure = render_jpeg(&source, &spec(), &PhotoMetadata::default()).unwrap_err();

        assert_eq!(
            failure.to_string(),
            format!(
                "cannot decode {}: its picture is HEVC (HEIF), which PhotoRig can't open",
                photorig_core::path::display_path(&source)
            )
        );
    }

    #[test]
    fn the_crop_is_cut_out_of_the_upright_picture() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());
        let spec = RenderSpec {
            crop: Some(Crop {
                left: 0.25,
                top: 0.25,
                right: 0.75,
                bottom: 0.75,
                angle_degrees: 0.0,
            }),
            ..spec()
        };

        assert_eq!(decoded_size(&rendered(&source, &spec)), (320, 240));
    }

    #[test]
    fn a_crop_follows_the_orientation_the_picture_is_shown_in() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());
        let spec = RenderSpec {
            orientation: Orientation::Rotate90,
            crop: Some(Crop {
                left: 0.0,
                top: 0.0,
                right: 0.5,
                bottom: 1.0,
                angle_degrees: 0.0,
            }),
            ..spec()
        };

        assert_eq!(decoded_size(&rendered(&source, &spec)), (480, 320));
    }

    const WHITE: [u8; 4] = [255; 4];

    fn logo_file(folder: &Path, color: [u8; 4]) -> std::path::PathBuf {
        let file = folder.join("logo.png");
        let writer = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
        let mut encoder = png::Encoder::new(writer, 20, 10);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&color.repeat(200)).unwrap();
        writer.finish().unwrap();
        file
    }

    fn bottom_right_watermark(file: std::path::PathBuf, size_percent: u8) -> Watermark {
        Watermark {
            mark: super::super::watermark::WatermarkMark::Logo { file },
            position: super::super::watermark::GridPosition::BottomRight,
            size_percent,
            opacity_percent: 100,
        }
    }

    fn brightness_at(jpeg: &[u8], column: u32, row: u32) -> u8 {
        let image = decode_jpeg(jpeg, None).unwrap();
        image.pixels[((row * image.width + column) * 4) as usize]
    }

    #[test]
    fn a_watermark_is_drawn_after_the_resize_so_its_size_follows_the_sent_picture() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());
        let watermark = bottom_right_watermark(logo_file(folder.path(), WHITE), 50);
        let spec = RenderSpec {
            long_edge: Some(320),
            watermark: Some(watermark),
            ..spec()
        };

        let marked = rendered(&source, &spec);

        assert_eq!(decoded_size(&marked), (320, 240));
        assert!(brightness_at(&marked, 300, 225) > 230);
        assert!(brightness_at(&marked, 150, 120) < 200);
        let unmarked = rendered(
            &source,
            &RenderSpec {
                watermark: None,
                ..spec
            },
        );
        assert!(brightness_at(&unmarked, 300, 225) < 230);
    }

    #[test]
    fn a_broken_logo_fails_the_render_instead_of_sending_an_unmarked_photo() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());
        let missing = folder.path().join("missing.png");
        let spec = RenderSpec {
            watermark: Some(bottom_right_watermark(missing, 20)),
            ..spec()
        };

        let failure = render_jpeg(&source, &spec, &PhotoMetadata::default()).unwrap_err();

        assert!(matches!(failure, SendError::Unwatermarkable { .. }));
    }

    #[test]
    fn a_lower_quality_makes_a_smaller_file() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());

        let high = rendered(
            &source,
            &RenderSpec {
                quality: 95,
                ..spec()
            },
        );
        let low = rendered(
            &source,
            &RenderSpec {
                quality: 50,
                ..spec()
            },
        );

        assert!(low.len() < high.len());
    }

    #[test]
    fn a_resize_never_enlarges() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());

        let smaller = rendered(
            &source,
            &RenderSpec {
                long_edge: Some(320),
                ..spec()
            },
        );
        let same = rendered(
            &source,
            &RenderSpec {
                long_edge: Some(4000),
                ..spec()
            },
        );

        assert_eq!(decoded_size(&smaller), (320, 240));
        assert_eq!(decoded_size(&same), (640, 480));
    }

    #[test]
    fn the_size_limit_is_met_by_lowering_the_quality_first() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());
        let unlimited = rendered(&source, &spec());
        let limit = unlimited.len() as u64 * 6 / 10;

        let limited = rendered(
            &source,
            &RenderSpec {
                size_limit_bytes: Some(limit),
                ..spec()
            },
        );

        assert!(limited.len() as u64 <= limit);
        assert_eq!(decoded_size(&limited), (640, 480));
    }

    #[test]
    fn a_limit_lower_quality_cannot_meet_shrinks_the_picture() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());
        let lowest_quality = rendered(
            &source,
            &RenderSpec {
                quality: LOWEST_JPEG_QUALITY,
                ..spec()
            },
        );
        let limit = lowest_quality.len() as u64 / 3;

        let limited = rendered(
            &source,
            &RenderSpec {
                size_limit_bytes: Some(limit),
                ..spec()
            },
        );

        let (width, _) = decoded_size(&limited);
        assert!(limited.len() as u64 <= limit);
        assert!(width < 640);
    }

    #[test]
    fn an_impossible_limit_fails_instead_of_looping() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_jpeg(folder.path());

        let failure = render_jpeg(
            &source,
            &RenderSpec {
                size_limit_bytes: Some(10),
                ..spec()
            },
            &PhotoMetadata::default(),
        )
        .unwrap_err();

        assert!(matches!(failure, SendError::CannotFitSizeLimit { .. }));
    }

    fn metadata_written_in(jpeg: &[u8]) -> PhotoMetadata {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("rendered.jpg");
        std::fs::write(&file, jpeg).unwrap();
        photorig_meta::read_photo_metadata(&file).unwrap()
    }

    fn rotated_metadata() -> PhotoMetadata {
        PhotoMetadata {
            orientation: Some(Orientation::Rotate90),
            ..PhotoMetadata::default()
        }
    }

    fn rotated_landscape_source(folder: &Path) -> std::path::PathBuf {
        let source = folder.join("landscape.jpg");
        let encoded = encode_jpeg(&noisy_picture(100, 50), 95).unwrap();
        std::fs::write(&source, encoded).unwrap();
        source
    }

    #[test]
    fn a_rotated_photo_is_rendered_upright_without_asking_viewers_to_rotate_it_again() {
        let folder = tempfile::tempdir().unwrap();
        let source = rotated_landscape_source(folder.path());
        let spec = RenderSpec {
            orientation: Orientation::Rotate90,
            ..spec()
        };

        let jpeg = render_jpeg(&source, &spec, &rotated_metadata()).unwrap();

        assert_eq!(decoded_size(&jpeg), (50, 100));
        assert_eq!(
            metadata_written_in(&jpeg).orientation,
            Some(Orientation::Normal)
        );
    }

    #[test]
    fn a_mirrored_photo_is_rendered_without_a_mirroring_orientation() {
        let folder = tempfile::tempdir().unwrap();
        let source = rotated_landscape_source(folder.path());
        let spec = RenderSpec {
            orientation: Orientation::FlipH,
            ..spec()
        };
        let metadata = PhotoMetadata {
            orientation: Some(Orientation::FlipH),
            ..PhotoMetadata::default()
        };

        let jpeg = render_jpeg(&source, &spec, &metadata).unwrap();

        assert_eq!(
            metadata_written_in(&jpeg).orientation,
            Some(Orientation::Normal)
        );
    }

    #[test]
    fn rendering_keeps_the_rest_of_the_metadata() {
        let folder = tempfile::tempdir().unwrap();
        let source = rotated_landscape_source(folder.path());
        let metadata = PhotoMetadata {
            rating: photorig_core::Rating::new(4).unwrap(),
            ..rotated_metadata()
        };

        let jpeg = render_jpeg(&source, &spec(), &metadata).unwrap();

        assert_eq!(metadata_written_in(&jpeg).rating, metadata.rating);
    }

    fn srgb_spec() -> RenderSpec {
        RenderSpec {
            convert_to_srgb: true,
            quality: 100,
            ..spec()
        }
    }

    fn source_file(folder: &Path, jpeg: &[u8]) -> std::path::PathBuf {
        let source = folder.join("source.jpg");
        std::fs::write(&source, jpeg).unwrap();
        source
    }

    #[test]
    fn an_adobe_rgb_photo_is_written_as_srgb_in_pixels_profile_and_exif() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_file(folder.path(), &solid_jpeg(ExifColorSpace::AdobeRgb));

        let converted = rendered(&source, &srgb_spec());

        assert_color_at(&converted, 32, 24, ADOBE_RGB_STORED_SHOWN_IN_SRGB);
        assert_says_srgb(&converted);
    }

    #[test]
    fn an_srgb_photo_without_a_profile_keeps_its_values_and_gets_the_srgb_profile() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_file(folder.path(), &solid_jpeg(ExifColorSpace::Srgb));

        let sent = rendered(&source, &srgb_spec());

        assert_color_at(&sent, 32, 24, STORED);
        assert_says_srgb(&sent);
    }

    #[test]
    fn a_watermark_keeps_its_own_colors_on_a_converted_photo() {
        let folder = tempfile::tempdir().unwrap();
        let source = source_file(folder.path(), &solid_jpeg(ExifColorSpace::AdobeRgb));
        let logo_color = [40, 180, 60, 255];
        let spec = RenderSpec {
            watermark: Some(bottom_right_watermark(
                logo_file(folder.path(), logo_color),
                50,
            )),
            ..srgb_spec()
        };

        let marked = rendered(&source, &spec);

        assert_color_at(&marked, 48, 40, [40, 180, 60]);
    }

    #[test]
    fn a_photo_whose_colors_cannot_be_known_fails_instead_of_being_labelled_srgb() {
        let folder = tempfile::tempdir().unwrap();
        let untagged = solid_jpeg(ExifColorSpace::Uncalibrated);
        let with_profile = |profile: &[u8]| {
            let payload = [b"ICC_PROFILE\0\x01\x01".as_slice(), profile].concat();
            with_app_segment(&untagged, 0xe2, &payload)
        };
        let mut gray = srgb_compatible_profile();
        gray[16..20].copy_from_slice(b"GRAY");
        let cases = [
            (untagged.clone(), UnknownColors::Uncalibrated),
            (
                with_profile(b"not a profile"),
                UnusableProfile::Damaged.into(),
            ),
            (with_profile(&gray), UnusableProfile::NotRgb.into()),
        ];

        for (jpeg, expected) in cases {
            let source = source_file(folder.path(), &jpeg);

            let failure =
                render_jpeg(&source, &srgb_spec(), &PhotoMetadata::default()).unwrap_err();

            assert!(
                matches!(failure, SendError::Unconvertible { reason, .. } if reason == expected),
                "{failure}, expected {expected}"
            );
        }
    }

    #[test]
    fn a_pictures_profile_reaches_the_jpeg_only_while_it_describes_its_pixels() {
        let folder = tempfile::tempdir().unwrap();
        let grey = folder.path().join("grey.png");
        let profile = Some(grey_gamma_2_2_profile());
        std::fs::write(&grey, png_of((16, 16), &[32], profile, None)).unwrap();
        let adobe = folder.path().join("adobe.png");
        let adobe_profile = adobe_rgb_1998_compatible_profile();
        let profile = Some(adobe_profile.to_vec());
        std::fs::write(&adobe, png_of((16, 16), &STORED, profile, None)).unwrap();
        let converting = RenderSpec {
            convert_to_srgb: true,
            ..spec()
        };

        let grey_sent = rendered(&grey, &spec());
        assert_color_at(&grey_sent, 0, 0, [26; 3]);
        assert_says_srgb(&grey_sent);

        let adobe_sent = rendered(&adobe, &spec());
        assert_color_at(&adobe_sent, 0, 0, STORED);
        let header = photorig_meta::read_jpeg_segments(&adobe_sent[..]).unwrap();
        assert_eq!(header.icc_profile(), Some(adobe_profile));

        let adobe_converted = rendered(&adobe, &converting);
        assert_color_at(&adobe_converted, 0, 0, ADOBE_RGB_STORED_SHOWN_IN_SRGB);
        assert_says_srgb(&adobe_converted);
    }
}
