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

pub fn decode_jpeg(jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    decode_jpeg_with(Backend::preferred(), jpeg, max_edge)
}

pub fn decode_jpeg_with(backend: Backend, jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    let decoded_image = match backend {
        Backend::Zune => decode_with_zune(jpeg)?,
        #[cfg(feature = "turbojpeg")]
        Backend::Turbo => decode_with_turbojpeg(jpeg, max_edge)?,
        #[cfg(not(feature = "turbojpeg"))]
        Backend::Turbo => return Err(Error::BackendUnavailable("turbojpeg")),
    };
    resize_to_optional_edge(decoded_image, max_edge)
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

pub fn resize_to_fit(image: RgbaImage, edge: u32) -> Result<RgbaImage> {
    let (width, height) = fitted_size(image.width, image.height, edge.max(1));
    if (width, height) == (image.width, image.height) {
        Ok(image)
    } else {
        resize_bilinear(&image, width, height)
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

fn decode_with_zune(jpeg: &[u8]) -> Result<RgbaImage> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().map_err(decode_failure)?;
    let Some((width, height)) = decoder.dimensions() else {
        return Err(decode_failure("no dimensions"));
    };
    if pixels.len() != width * height * 4 {
        return Err(decode_failure("unsupported colour format"));
    }
    Ok(RgbaImage {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}

#[cfg(feature = "turbojpeg")]
const MAX_TURBOJPEG_OUTPUT_EDGE: usize = 1 << 14;

#[cfg(feature = "turbojpeg")]
fn decode_with_turbojpeg(jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    let mut decompressor = turbojpeg::Decompressor::new().map_err(decode_failure)?;
    let full_size = decompressor.read_header(jpeg).map_err(decode_failure)?;
    let output_size = apply_smallest_covering_scale(&mut decompressor, full_size, max_edge)?;
    if output_size.width.max(output_size.height) > MAX_TURBOJPEG_OUTPUT_EDGE {
        return Err(decode_failure("image too large"));
    }
    decompress_to_rgba(&mut decompressor, jpeg, output_size)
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

fn resize_bilinear(image: &RgbaImage, width: u32, height: u32) -> Result<RgbaImage> {
    let resize_failure = |failure: &dyn Display| Error::Decode(format!("resize: {failure}"));
    let source = ImageRef::new(image.width, image.height, &image.pixels, PixelType::U8x4)
        .map_err(|failure| resize_failure(&failure))?;
    let mut destination = Image::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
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
    fn reports_an_error_for_bytes_that_are_not_a_jpeg() {
        for &backend in Backend::available() {
            assert!(decode_jpeg_with(backend, b"not a jpeg", None).is_err());
            assert!(decode_jpeg_with(backend, &[0xFF, 0xD8, 0xFF], Some(10)).is_err());
        }
    }
}
