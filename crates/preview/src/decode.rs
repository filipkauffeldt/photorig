//! JPEG to RGBA at a reduced size, and back to JPEG for the cache.

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

use crate::{Error, Result};

/// Tightly packed 8-bit RGBA, row by row; alpha is always 255.
#[derive(Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl std::fmt::Debug for RgbaImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "RgbaImage({}x{})", self.width, self.height)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    /// Pure Rust. Decodes at full size, then resizes.
    Zune,
    /// libjpeg-turbo, which can skip work by decoding straight to a fraction of the size.
    /// Only with the `turbojpeg` cargo feature.
    Turbo,
}

impl Backend {
    /// The backends compiled into this build.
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

/// Decode a JPEG so its longest edge is at most `max_edge` (never upscaling).
/// `None` keeps the full size.
pub fn decode_jpeg(jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    decode_jpeg_with(Backend::preferred(), jpeg, max_edge)
}

pub fn decode_jpeg_with(backend: Backend, jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    let img = match backend {
        Backend::Zune => decode_zune(jpeg)?,
        #[cfg(feature = "turbojpeg")]
        Backend::Turbo => decode_turbo(jpeg, max_edge)?,
        #[cfg(not(feature = "turbojpeg"))]
        Backend::Turbo => return Err(Error::BackendUnavailable("turbojpeg")),
    };
    match max_edge {
        Some(edge) => resize_to_fit(img, edge),
        None => Ok(img),
    }
}

fn decode_zune(jpeg: &[u8]) -> Result<RgbaImage> {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode().map_err(|e| Error::Decode(e.to_string()))?;
    let (width, height) = decoder
        .dimensions()
        .ok_or_else(|| Error::Decode("no dimensions".into()))?;
    if pixels.len() != width * height * 4 {
        return Err(Error::Decode("unsupported colour format".into()));
    }
    Ok(RgbaImage {
        width: width as u32,
        height: height as u32,
        pixels,
    })
}

#[cfg(feature = "turbojpeg")]
fn decode_turbo(jpeg: &[u8], max_edge: Option<u32>) -> Result<RgbaImage> {
    use turbojpeg::{Decompressor, Image, PixelFormat};

    let failed = |e: turbojpeg::Error| Error::Decode(e.to_string());
    let mut decoder = Decompressor::new().map_err(failed)?;
    let header = decoder.read_header(jpeg).map_err(failed)?;
    let long = header.width.max(header.height);
    let mut size = header;
    if let Some(edge) = max_edge {
        // The smallest DCT scale that still covers the target; the resize does the rest.
        let wanted = (edge as usize).min(long);
        let scale = Decompressor::supported_scaling_factors()
            .into_iter()
            .filter(|s| s.num() <= s.denom() && s.scale(long) >= wanted)
            .min_by_key(|s| s.scale(long));
        if let Some(scale) = scale {
            decoder.set_scaling_factor(scale).map_err(failed)?;
            size = header.scaled(scale);
        }
    }
    // Match zune's limit so a bogus header cannot ask for gigabytes.
    if size.width.max(size.height) > 1 << 14 {
        return Err(Error::Decode("image too large".into()));
    }
    let mut pixels = vec![0; size.width * size.height * 4];
    decoder
        .decompress(
            jpeg,
            Image {
                pixels: &mut pixels[..],
                width: size.width,
                pitch: size.width * 4,
                height: size.height,
                format: PixelFormat::RGBA,
            },
        )
        .map_err(failed)?;
    Ok(RgbaImage {
        width: size.width as u32,
        height: size.height as u32,
        pixels,
    })
}

/// Dimensions that fit within `edge`, keeping the aspect ratio.
fn fit(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= edge {
        return (width, height);
    }
    let scale = |v: u32| {
        let v = (u64::from(v) * u64::from(edge) + u64::from(long) / 2) / u64::from(long);
        (v as u32).max(1)
    };
    (scale(width), scale(height))
}

/// Shrink so the longest edge is at most `edge`; smaller images are returned unchanged.
pub fn resize_to_fit(img: RgbaImage, edge: u32) -> Result<RgbaImage> {
    let edge = edge.max(1);
    let (width, height) = fit(img.width, img.height, edge);
    if (width, height) == (img.width, img.height) {
        return Ok(img);
    }
    let failed = |e: &dyn std::fmt::Display| Error::Decode(format!("resize: {e}"));
    let src = ImageRef::new(img.width, img.height, &img.pixels, PixelType::U8x4)
        .map_err(|e| failed(&e))?;
    let mut dst = Image::new(width, height, PixelType::U8x4);
    let options = ResizeOptions::new()
        .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
        .use_alpha(false);
    Resizer::new()
        .resize(&src, &mut dst, &options)
        .map_err(|e| failed(&e))?;
    Ok(RgbaImage {
        width,
        height,
        pixels: dst.into_vec(),
    })
}

pub fn encode_jpeg(img: &RgbaImage, quality: u8) -> Result<Vec<u8>> {
    let too_big = || Error::Encode("image too large for JPEG".into());
    let width = u16::try_from(img.width).map_err(|_| too_big())?;
    let height = u16::try_from(img.height).map_err(|_| too_big())?;
    let mut out = Vec::new();
    jpeg_encoder::Encoder::new(&mut out, quality)
        .encode(&img.pixels, width, height, jpeg_encoder::ColorType::Rgba)
        .map_err(|e| Error::Encode(e.to_string()))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(width: u32, height: u32) -> RgbaImage {
        let pixels = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| [(x * 255 / width) as u8, (y * 255 / height) as u8, 128, 255])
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
            let full = decode_jpeg_with(backend, &jpeg, None).unwrap();
            assert_eq!((full.width, full.height), (640, 424));
            let small = decode_jpeg_with(backend, &jpeg, Some(320)).unwrap();
            assert_eq!((small.width, small.height), (320, 212));
            assert_eq!(small.pixels.len(), 320 * 212 * 4);
            let bigger = decode_jpeg_with(backend, &jpeg, Some(4000)).unwrap();
            assert_eq!(bigger.width, 640, "never upscales");
            // The middle pixel survives the round trip, so channels are not swapped.
            let mid = (106 * 320 + 160) * 4;
            for (got, want) in small.pixels[mid..mid + 4].iter().zip([127, 127, 128, 255]) {
                assert!(got.abs_diff(want) < 6, "{backend:?}: {got} vs {want}");
            }
        }
    }

    #[test]
    fn garbage_is_an_error() {
        for &backend in Backend::available() {
            assert!(decode_jpeg_with(backend, b"not a jpeg", None).is_err());
            assert!(decode_jpeg_with(backend, &[0xFF, 0xD8, 0xFF], Some(10)).is_err());
        }
    }
}
