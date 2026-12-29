use std::fmt::Display;

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

use crate::{Error, Result};

#[derive(Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for RgbaImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "RgbaImage({}x{})", self.width, self.height)
    }
}

/// Brightness alone, one byte per pixel.
#[derive(Clone, PartialEq, Eq)]
pub struct LumaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for LumaImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "LumaImage({}x{})", self.width, self.height)
    }
}

impl LumaImage {
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> LumaImage {
        debug_assert_eq!(rgba.len(), width as usize * height as usize * 4);
        let (pixels, _) = rgba.as_chunks::<4>();
        LumaImage {
            width,
            height,
            // The luma weights of JPEG (JFIF), in 256ths.
            pixels: pixels
                .iter()
                .map(|&[red, green, blue, _]| {
                    let weighted =
                        77 * u16::from(red) + 150 * u16::from(green) + 29 * u16::from(blue);
                    (weighted >> 8) as u8
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Zune,
    Turbo,
}

impl Backend {
    pub fn available() -> &'static [Backend] {
        if cfg!(feature = "turbojpeg") {
            &[Backend::Zune, Backend::Turbo]
        } else {
            &[Backend::Zune]
        }
    }

    pub fn preferred() -> Backend {
        *Self::available().last().expect("zune is always present")
    }

    pub fn name(self) -> &'static str {
        match self {
            Backend::Zune => "zune-jpeg",
            Backend::Turbo => "turbojpeg",
        }
    }
}

const MAX_DECODED_EDGE: usize = 1 << 14;
const MAX_DECODED_PIXELS: usize = 200_000_000;
pub(crate) const MAX_DECODED_BYTES: usize = MAX_DECODED_PIXELS * RGBA_CHANNELS;

pub fn decode_jpeg(jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    decode_jpeg_with(Backend::preferred(), jpeg, max_edge)
}

pub fn decode_jpeg_with(backend: Backend, jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    let decoded_image = decode_covering(backend, jpeg, max_edge)?;
    resize_to_optional_edge(decoded_image, max_edge)
}

/// Decodes at the smallest size the decoder itself can give whose long edge is no shorter than
/// `min_long_edge`, or at full size where the picture is smaller than that.
pub fn decode_jpeg_at_least(jpeg: &[u8], min_long_edge: u32) -> Result<RgbaImage> {
    decode_covering(Backend::preferred(), jpeg, Some(min_long_edge))
}

#[cfg_attr(not(feature = "turbojpeg"), expect(unused_variables))]
fn decode_covering(backend: Backend, jpeg: &[u8], min_long_edge: Option<u32>) -> Result<RgbaImage> {
    match backend {
        Backend::Zune => decode_with_zune(jpeg),
        #[cfg(feature = "turbojpeg")]
        Backend::Turbo => decode_with_turbojpeg(jpeg, min_long_edge),
        #[cfg(not(feature = "turbojpeg"))]
        Backend::Turbo => Err(Error::BackendUnavailable("turbojpeg")),
    }
}

/// Decodes the brightness alone at full size, skipping colour.
pub fn decode_jpeg_luma(jpeg: &[u8]) -> Result<LumaImage> {
    decode_jpeg_luma_with(Backend::preferred(), jpeg)
}

fn decode_jpeg_luma_with(backend: Backend, jpeg: &[u8]) -> Result<LumaImage> {
    match backend {
        Backend::Zune => decode_luma_with_zune(jpeg),
        #[cfg(feature = "turbojpeg")]
        Backend::Turbo => decode_luma_with_turbojpeg(jpeg),
        #[cfg(not(feature = "turbojpeg"))]
        Backend::Turbo => Err(Error::BackendUnavailable("turbojpeg")),
    }
}

pub(crate) fn resize_to_optional_edge(
    image: RgbaImage,
    max_edge: Option<u32>,
) -> Result<RgbaImage> {
    match max_edge {
        Some(edge) => resize_to_fit(image, edge),
        None => Ok(image),
    }
}

const RGBA_CHANNELS: usize = 4;
// Shapes closer than this differ by rounding alone.
const SHAPE_TOLERANCE: f64 = 0.01;

/// The middle of `image` in the shape of `shape`; the whole of it where its shape already is
/// that.
pub(crate) fn crop_to_shape(image: RgbaImage, shape: (u32, u32)) -> RgbaImage {
    let (kept_width, kept_height) = size_cropped_to_shape((image.width, image.height), shape);
    if (kept_width, kept_height) == (image.width, image.height) {
        return image;
    }
    let left = (image.width - kept_width) / 2;
    let top = (image.height - kept_height) / 2;
    let row_bytes = image.width as usize * RGBA_CHANNELS;
    let pixels = image
        .pixels
        .chunks_exact(row_bytes)
        .skip(top as usize)
        .take(kept_height as usize)
        .flat_map(|row| {
            &row[left as usize * RGBA_CHANNELS..(left + kept_width) as usize * RGBA_CHANNELS]
        })
        .copied()
        .collect();
    RgbaImage {
        width: kept_width,
        height: kept_height,
        pixels,
    }
}

pub(crate) fn size_cropped_to_shape(
    (stored_width, stored_height): (u32, u32),
    (width, height): (u32, u32),
) -> (u32, u32) {
    if width == 0 || height == 0 || stored_width == 0 || stored_height == 0 {
        return (stored_width, stored_height);
    }
    let shape = f64::from(width) / f64::from(height);
    let stored_shape = f64::from(stored_width) / f64::from(stored_height);
    if (stored_shape / shape - 1.0).abs() <= SHAPE_TOLERANCE {
        return (stored_width, stored_height);
    }
    let (kept_width, kept_height) = match stored_shape > shape {
        true => (
            (f64::from(stored_height) * shape).round() as u32,
            stored_height,
        ),
        false => (
            stored_width,
            (f64::from(stored_width) / shape).round() as u32,
        ),
    };
    (
        kept_width.clamp(1, stored_width),
        kept_height.clamp(1, stored_height),
    )
}

pub fn resize_to_fit(image: RgbaImage, edge: u32) -> Result<RgbaImage> {
    resize_to_fit_with(FilterType::Bilinear, image, edge)
}

/// As [`resize_to_fit`], slower and keeping more of the fine detail.
pub fn resize_to_fit_lanczos(image: RgbaImage, edge: u32) -> Result<RgbaImage> {
    resize_to_fit_with(FilterType::Lanczos3, image, edge)
}

fn resize_to_fit_with(filter: FilterType, image: RgbaImage, edge: u32) -> Result<RgbaImage> {
    let (width, height) = fitted_size(image.width, image.height, edge.max(1));
    if (width, height) == (image.width, image.height) {
        Ok(image)
    } else {
        resize(filter, &image, width, height)
    }
}

pub fn encode_jpeg(image: &RgbaImage, quality: u8) -> Result<Vec<u8>> {
    let too_large = |_| Error::Encode("image too large for JPEG".into());
    let width = u16::try_from(image.width).map_err(too_large)?;
    let height = u16::try_from(image.height).map_err(too_large)?;
    let mut jpeg = Vec::new();
    jpeg_encoder::Encoder::new(&mut jpeg, quality)
        .encode(&image.pixels, width, height, jpeg_encoder::ColorType::Rgba)
        .map_err(|failure| Error::Encode(failure.to_string()))?;
    Ok(jpeg)
}

fn decode_failure(failure: impl Display) -> Error {
    Error::Decode(failure.to_string())
}

pub(crate) fn reject_oversized_image(width: usize, height: usize) -> Result<()> {
    let too_wide_or_tall = width.max(height) > MAX_DECODED_EDGE;
    let too_many_pixels = width.saturating_mul(height) > MAX_DECODED_PIXELS;
    if too_wide_or_tall || too_many_pixels {
        return Err(Error::ImageTooLarge { width, height });
    }
    Ok(())
}

fn decode_with_zune(jpeg: &[u8]) -> Result<RgbaImage> {
    let (width, height, pixels) = zune_pixels(jpeg, ColorSpace::RGBA)?;
    Ok(RgbaImage {
        width,
        height,
        pixels,
    })
}

fn decode_luma_with_zune(jpeg: &[u8]) -> Result<LumaImage> {
    let (width, height, pixels) = zune_pixels(jpeg, ColorSpace::Luma)?;
    Ok(LumaImage {
        width,
        height,
        pixels,
    })
}

fn zune_pixels(jpeg: &[u8], colors: ColorSpace) -> Result<(u32, u32, Vec<u8>)> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(colors)
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX));
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    decoder.decode_headers().map_err(decode_failure)?;
    let Some((width, height)) = decoder.dimensions() else {
        return Err(decode_failure("no dimensions"));
    };
    reject_oversized_image(width, height)?;
    let pixels = decoder.decode().map_err(decode_failure)?;
    if pixels.len() != width * height * colors.num_components() {
        return Err(decode_failure("unsupported colour format"));
    }
    Ok((width as u32, height as u32, pixels))
}

#[cfg(feature = "turbojpeg")]
fn decode_with_turbojpeg(jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    let mut decompressor = turbojpeg::Decompressor::new().map_err(decode_failure)?;
    let full_size = decompressor.read_header(jpeg).map_err(decode_failure)?;
    let output_size = apply_smallest_covering_scale(&mut decompressor, full_size, max_edge)?;
    reject_oversized_image(output_size.width, output_size.height)?;
    decompress_to_rgba(&mut decompressor, jpeg, output_size)
}

#[cfg(feature = "turbojpeg")]
fn decode_luma_with_turbojpeg(jpeg: &[u8]) -> Result<LumaImage> {
    let mut decompressor = turbojpeg::Decompressor::new().map_err(decode_failure)?;
    let size = decompressor.read_header(jpeg).map_err(decode_failure)?;
    reject_oversized_image(size.width, size.height)?;
    let mut pixels = vec![0; size.width * size.height];
    let output = turbojpeg::Image {
        pixels: &mut pixels[..],
        width: size.width,
        pitch: size.width,
        height: size.height,
        format: turbojpeg::PixelFormat::GRAY,
    };
    decompressor
        .decompress(jpeg, output)
        .map_err(decode_failure)?;
    Ok(LumaImage {
        width: size.width as u32,
        height: size.height as u32,
        pixels,
    })
}

#[cfg(feature = "turbojpeg")]
fn apply_smallest_covering_scale(
    decompressor: &mut turbojpeg::Decompressor,
    full_size: turbojpeg::DecompressHeader,
    max_edge: Option<u32>,
) -> Result<turbojpeg::DecompressHeader> {
    match max_edge.and_then(|max_edge| smallest_covering_scale(full_size, max_edge)) {
        Some(scale) => {
            decompressor
                .set_scaling_factor(scale)
                .map_err(decode_failure)?;
            Ok(full_size.scaled(scale))
        }
        None => Ok(full_size),
    }
}

#[cfg(feature = "turbojpeg")]
fn smallest_covering_scale(
    full_size: turbojpeg::DecompressHeader,
    max_edge: u32,
) -> Option<turbojpeg::ScalingFactor> {
    let full_long_edge = full_size.width.max(full_size.height);
    let wanted_long_edge = (max_edge as usize).min(full_long_edge);
    turbojpeg::Decompressor::supported_scaling_factors()
        .into_iter()
        .filter(|scale| {
            scale.num() <= scale.denom() && scale.scale(full_long_edge) >= wanted_long_edge
        })
        .min_by_key(|scale| scale.scale(full_long_edge))
}

#[cfg(feature = "turbojpeg")]
fn decompress_to_rgba(
    decompressor: &mut turbojpeg::Decompressor,
    jpeg: &[u8],
    size: turbojpeg::DecompressHeader,
) -> Result<RgbaImage> {
    let mut pixels = vec![0; size.width * size.height * 4];
    let output = turbojpeg::Image {
        pixels: &mut pixels[..],
        width: size.width,
        pitch: size.width * 4,
        height: size.height,
        format: turbojpeg::PixelFormat::RGBA,
    };
    decompressor
        .decompress(jpeg, output)
        .map_err(decode_failure)?;
    Ok(RgbaImage {
        width: size.width as u32,
        height: size.height as u32,
        pixels,
    })
}

fn fitted_size(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let long_edge = width.max(height);
    let scaled = |side: u32| {
        let rounded =
            (u64::from(side) * u64::from(edge) + u64::from(long_edge) / 2) / u64::from(long_edge);
        (rounded as u32).max(1)
    };
    if long_edge <= edge {
        (width, height)
    } else {
        (scaled(width), scaled(height))
    }
}

fn resize(filter: FilterType, image: &RgbaImage, width: u32, height: u32) -> Result<RgbaImage> {
    let resize_failure = |failure: &dyn Display| Error::Decode(format!("resize: {failure}"));
    let source = ImageRef::new(image.width, image.height, &image.pixels, PixelType::U8x4)
        .map_err(|failure| resize_failure(&failure))?;
    let mut destination = Image::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(filter))
        .use_alpha(false);
    Resizer::new()
        .resize(&source, &mut destination, &options)
        .map_err(|failure| resize_failure(&failure))?;
    Ok(RgbaImage {
        width,
        height,
        pixels: destination.into_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(width: u32, height: u32) -> RgbaImage {
        let pixels = (0..height)
            .flat_map(|row| (0..width).map(move |column| (column, row)))
            .flat_map(|(column, row)| {
                let red = (column * 255 / width) as u8;
                let green = (row * 255 / height) as u8;
                [red, green, 128, 255]
            })
            .collect();
        RgbaImage {
            width,
            height,
            pixels,
        }
    }

    #[test]
    fn decodes_to_the_requested_size_on_every_backend() {
        let jpeg = encode_jpeg(&gradient(640, 424), 95).unwrap();
        for &backend in Backend::available() {
            let full_size = decode_jpeg_with(backend, &jpeg, None).unwrap();
            assert_eq!((full_size.width, full_size.height), (640, 424));
            let shrunk = decode_jpeg_with(backend, &jpeg, Some(320)).unwrap();
            assert_eq!((shrunk.width, shrunk.height), (320, 212));
            assert_eq!(shrunk.pixels.len(), 320 * 212 * 4);
            let larger_limit = decode_jpeg_with(backend, &jpeg, Some(4000)).unwrap();
            assert_eq!(larger_limit.width, 640, "never upscales");
            let middle = (106 * 320 + 160) * 4;
            let expected = [127, 127, 128, 255];
            for (actual, wanted) in shrunk.pixels[middle..middle + 4].iter().zip(expected) {
                assert!(
                    actual.abs_diff(wanted) < 6,
                    "{backend:?}: {actual} vs {wanted}"
                );
            }
        }
    }

    #[test]
    fn a_decode_of_at_least_a_size_is_never_smaller_nor_enlarged_on_any_backend() {
        let jpeg = encode_jpeg(&gradient(640, 424), 95).unwrap();
        for &backend in Backend::available() {
            for (min_long_edge, reduced_long_edge) in [(200, 240), (320, 320), (4000, 640)] {
                let decoded = decode_covering(backend, &jpeg, Some(min_long_edge)).unwrap();

                let expected = match backend {
                    Backend::Zune => 640,
                    Backend::Turbo => reduced_long_edge,
                };
                assert_eq!(decoded.width, expected, "{backend:?} {min_long_edge}");
            }
        }
    }

    fn vertical_stripes(width: u32, height: u32, stripe_width: u32) -> RgbaImage {
        let pixels = (0..height)
            .flat_map(|_| 0..width)
            .flat_map(|column| match (column / stripe_width) % 2 {
                0 => [40, 40, 40, 255],
                _ => [210, 210, 210, 255],
            })
            .collect();
        RgbaImage {
            width,
            height,
            pixels,
        }
    }

    fn contrast(image: &RgbaImage) -> f64 {
        let luma = LumaImage::from_rgba(image.width, image.height, &image.pixels);
        let steps = luma
            .pixels
            .chunks_exact(luma.width as usize)
            .flat_map(|row| row.windows(2))
            .map(|pair| f64::from(pair[0].abs_diff(pair[1])));
        steps.sum::<f64>() / luma.pixels.len() as f64
    }

    #[test]
    fn a_lanczos_resize_keeps_more_contrast_in_fine_stripes_than_a_bilinear_one() {
        let stripes = vertical_stripes(640, 64, 3);

        let bilinear = resize_to_fit(stripes.clone(), 320).unwrap();
        let lanczos = resize_to_fit_lanczos(stripes, 320).unwrap();

        assert_eq!((lanczos.width, lanczos.height), (320, 32));
        assert!(contrast(&lanczos) > contrast(&bilinear) * 1.1);
    }

    fn with_claimed_frame_size(jpeg: &[u8], width: u16, height: u16) -> Vec<u8> {
        const START_OF_FRAME_BASELINE: [u8; 2] = [0xFF, 0xC0];
        let marker_start = jpeg
            .windows(2)
            .position(|bytes| bytes == START_OF_FRAME_BASELINE)
            .expect("the encoder writes a baseline frame header");
        let height_start = marker_start + 5;
        let mut patched = jpeg.to_vec();
        patched[height_start..height_start + 2].copy_from_slice(&height.to_be_bytes());
        patched[height_start + 2..height_start + 4].copy_from_slice(&width.to_be_bytes());
        patched
    }

    fn sample_raw_paths() -> Vec<std::path::PathBuf> {
        let mut paths = Vec::new();
        for variable in ["PHOTORIG_SAMPLES", "PHOTORIG_RAW_SAMPLES"] {
            if let Some(directory) = std::env::var_os(variable) {
                collect_readable_raw_files(std::path::Path::new(&directory), &mut paths);
            }
        }
        paths.sort();
        paths
    }

    fn collect_readable_raw_files(
        directory: &std::path::Path,
        found: &mut Vec<std::path::PathBuf>,
    ) {
        let Ok(entries) = std::fs::read_dir(directory) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_readable_raw_files(&path, found);
            } else if crate::is_readable_raw(&path) {
                found.push(path);
            }
        }
    }

    #[test]
    fn decodes_the_brightness_alone_on_every_backend() {
        let colour_picture = gradient(640, 424);
        let jpeg = encode_jpeg(&colour_picture, 95).unwrap();
        let expected = LumaImage::from_rgba(640, 424, &colour_picture.pixels);
        for &backend in Backend::available() {
            let luma = decode_jpeg_luma_with(backend, &jpeg).unwrap();

            assert_eq!((luma.width, luma.height), (640, 424));
            let furthest_off = (luma.pixels.iter().zip(&expected.pixels))
                .map(|(actual, wanted)| actual.abs_diff(*wanted))
                .max();
            assert!(furthest_off <= Some(6), "{backend:?}: {furthest_off:?}");
        }
    }

    #[test]
    fn rejects_a_header_claiming_more_pixels_than_any_camera_makes() {
        let jpeg = encode_jpeg(&gradient(64, 48), 90).unwrap();
        for (claimed_width, claimed_height) in [(60000, 60000), (16384, 16384), (16000, 16000)] {
            let oversized = with_claimed_frame_size(&jpeg, claimed_width, claimed_height);
            for &backend in Backend::available() {
                let failure = decode_jpeg_with(backend, &oversized, None).unwrap_err();
                assert!(
                    matches!(failure, Error::ImageTooLarge { width, height }
                        if (width, height) == (usize::from(claimed_width), usize::from(claimed_height))),
                    "{backend:?} {claimed_width}x{claimed_height}: {failure}"
                );
            }
        }
    }

    #[test]
    fn rejects_a_header_claiming_an_extreme_edge_even_with_few_pixels() {
        let jpeg = encode_jpeg(&gradient(64, 48), 90).unwrap();
        let oversized = with_claimed_frame_size(&jpeg, 40000, 4);
        for &backend in Backend::available() {
            let failure = decode_jpeg_with(backend, &oversized, None).unwrap_err();
            assert!(matches!(failure, Error::ImageTooLarge { .. }), "{failure}");
        }
    }

    #[test]
    fn still_decodes_a_header_at_the_edge_of_the_allowed_size() {
        assert!(reject_oversized_image(14204, 10652).is_ok());
        assert!(reject_oversized_image(11648, 8736).is_ok());
        assert!(reject_oversized_image(MAX_DECODED_EDGE, 1).is_ok());
        assert!(reject_oversized_image(MAX_DECODED_EDGE + 1, 1).is_err());
    }

    #[test]
    fn decodes_the_previews_of_every_sample_raw_file() {
        for path in sample_raw_paths() {
            let mut raw_file = crate::RawFile::open(&path).unwrap();
            let rendered = raw_file.render(100_000);
            assert!(rendered.is_ok(), "{}: {:?}", path.display(), rendered.err());
        }
    }

    #[test]
    fn reports_an_error_for_bytes_that_are_not_a_jpeg() {
        for &backend in Backend::available() {
            assert!(decode_jpeg_with(backend, b"not a jpeg", None).is_err());
            assert!(decode_jpeg_with(backend, &[0xFF, 0xD8, 0xFF], Some(10)).is_err());
        }
    }
}
