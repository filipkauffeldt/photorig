//! What the browser shows (a synthetic image or a file) and how it turns into RGBA. Everything
//! here runs on loader threads.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cull_core::Orientation;
use fast_image_resize as fir;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::embedded::{self, Jpeg};

/// Longest edge of a grid thumbnail, in pixels.
pub const THUMB_EDGE: u32 = 320;
/// An embedded JPEG at least this long on one side serves as the quick loupe preview.
const PREVIEW_EDGE: u32 = 1600;
/// How much of a NEF is read looking for its small preview before reading it all.
const THUMB_PREFIX: u64 = 1 << 20;

/// Straight-alpha sRGB pixels, rows top first, as `rune::Pixels` takes them.
pub struct Rgba {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// A generated picture, numbered, so the grid can be filled to any size.
    Synthetic(u32),
    File(PathBuf),
}

impl Item {
    pub fn name(&self) -> String {
        match self {
            Item::Synthetic(n) => format!("SYN_{n:05}.NEF"),
            Item::File(path) => path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        }
    }

    pub fn path(&self) -> PathBuf {
        match self {
            Item::Synthetic(_) => PathBuf::from(self.name()),
            Item::File(path) => path.clone(),
        }
    }

    pub fn thumbnail(&self) -> Result<Rgba> {
        match self {
            Item::Synthetic(n) => Ok(synthetic(*n, 320, 213)),
            Item::File(path) => {
                let file = Embedded::read(path, Some(THUMB_PREFIX), THUMB_EDGE)?;
                let decoded = file.decode(file.smallest_at_least(THUMB_EDGE)?)?;
                Ok(fit(decoded, THUMB_EDGE))
            }
        }
    }

    /// A medium-size image that decodes far faster than the full one, when the file has one.
    pub fn preview(&self) -> Result<Option<Rgba>> {
        match self {
            Item::Synthetic(n) => Ok(Some(synthetic(*n, 1620, 1080))),
            Item::File(path) => {
                let file = Embedded::read(path, None, PREVIEW_EDGE)?;
                let jpeg = file.smallest_at_least(PREVIEW_EDGE)?;
                // The full-size image is not a shortcut to itself.
                if jpeg == file.largest()? {
                    return Ok(None);
                }
                file.decode(jpeg).map(Some)
            }
        }
    }

    pub fn full(&self) -> Result<Rgba> {
        match self {
            Item::Synthetic(n) => Ok(synthetic(*n, 6048, 4024)),
            Item::File(path) => {
                let file = Embedded::read(path, None, u32::MAX)?;
                file.decode(file.largest()?)
            }
        }
    }
}

/// The JPEGs in a file: the file itself, or those embedded in a RAW.
struct Embedded {
    data: Vec<u8>,
    jpegs: Vec<Jpeg>,
    /// From the RAW's own header; `None` means each JPEG carries its own.
    orientation: Option<Orientation>,
}

impl Embedded {
    /// Reads `path`. With a `prefix`, stops there if the prefix already holds a JPEG of at least
    /// `edge` pixels.
    fn read(path: &Path, prefix: Option<u64>, edge: u32) -> Result<Self> {
        let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let mut data = Vec::new();
        let is_raw = !is_jpeg(path);
        if is_raw && let Some(prefix) = prefix {
            (&mut file).take(prefix).read_to_end(&mut data)?;
            let jpegs = embedded::jpegs(&data);
            if jpegs.iter().any(|j| j.long_edge() >= edge) {
                let orientation = embedded::tiff_orientation(&data);
                return Ok(Self {
                    data,
                    jpegs,
                    orientation,
                });
            }
        }
        file.read_to_end(&mut data)?;
        let jpegs = embedded::jpegs(&data);
        if jpegs.is_empty() {
            bail!("no JPEG in {}", path.display());
        }
        let orientation = is_raw.then(|| embedded::tiff_orientation(&data)).flatten();
        Ok(Self {
            data,
            jpegs,
            orientation,
        })
    }

    fn largest(&self) -> Result<Jpeg> {
        self.jpegs
            .iter()
            .copied()
            .max_by_key(Jpeg::long_edge)
            .context("no JPEG")
    }

    fn smallest_at_least(&self, edge: u32) -> Result<Jpeg> {
        match self
            .jpegs
            .iter()
            .copied()
            .filter(|j| j.long_edge() >= edge)
            .min_by_key(Jpeg::long_edge)
        {
            Some(jpeg) => Ok(jpeg),
            None => self.largest(),
        }
    }

    fn decode(&self, jpeg: Jpeg) -> Result<Rgba> {
        let bytes = jpeg.bytes(&self.data);
        let orientation = self
            .orientation
            .or_else(|| embedded::jpeg_orientation(bytes))
            .unwrap_or_default();
        Ok(orient(decode_jpeg(bytes)?, orientation))
    }
}

pub fn is_jpeg(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jpg") || e.eq_ignore_ascii_case("jpeg"))
}

pub fn decode_jpeg(bytes: &[u8]) -> Result<Rgba> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_max_width(20_000)
        .set_max_height(20_000);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    let data = decoder.decode().map_err(|e| anyhow::anyhow!("jpeg: {e}"))?;
    let (width, height) = decoder.dimensions().context("jpeg without a size")?;
    Ok(Rgba {
        width: width as u32,
        height: height as u32,
        data,
    })
}

/// Downscales to a longest edge of `edge`; smaller images are returned as they are.
pub fn fit(image: Rgba, edge: u32) -> Rgba {
    if image.width.max(image.height) <= edge {
        image
    } else {
        downscale(&image, edge)
    }
}

/// A copy of `image` with a longest edge of `edge` (or its own, if that is shorter).
pub fn downscale(image: &Rgba, edge: u32) -> Rgba {
    let long = image.width.max(image.height);
    let edge = edge.min(long);
    let scale = |side: u32| ((side * edge + long / 2) / long).max(1);
    let (width, height) = (scale(image.width), scale(image.height));
    let source =
        fir::images::ImageRef::new(image.width, image.height, &image.data, fir::PixelType::U8x4)
            .expect("decoder returns width * height * 4 bytes");
    let mut target = fir::images::Image::new(width, height, fir::PixelType::U8x4);
    let options = fir::ResizeOptions::new()
        .resize_alg(fir::ResizeAlg::Convolution(fir::FilterType::CatmullRom))
        .use_alpha(false);
    fir::Resizer::new()
        .resize(&source, &mut target, &options)
        .expect("same pixel type on both sides");
    Rgba {
        width,
        height,
        data: target.into_vec(),
    }
}

/// Applies an EXIF orientation, so the result displays upright.
pub fn orient(image: Rgba, orientation: Orientation) -> Rgba {
    if orientation == Orientation::Normal {
        return image;
    }
    let (w, h) = (image.width as usize, image.height as usize);
    let (out_w, out_h) = if orientation.swaps_dimensions() {
        (h, w)
    } else {
        (w, h)
    };
    let mut data = vec![0; image.data.len()];
    for (y, row) in data.chunks_exact_mut(out_w * 4).enumerate() {
        for (x, pixel) in row.chunks_exact_mut(4).enumerate() {
            let (sx, sy) = match orientation {
                Orientation::Normal => (x, y),
                Orientation::FlipH => (w - 1 - x, y),
                Orientation::Rotate180 => (w - 1 - x, h - 1 - y),
                Orientation::FlipV => (x, h - 1 - y),
                Orientation::Transpose => (y, x),
                Orientation::Rotate90 => (y, h - 1 - x),
                Orientation::Transverse => (w - 1 - y, h - 1 - x),
                Orientation::Rotate270 => (w - 1 - y, x),
            };
            let at = (sy * w + sx) * 4;
            pixel.copy_from_slice(&image.data[at..at + 4]);
        }
    }
    Rgba {
        width: out_w as u32,
        height: out_h as u32,
        data,
    }
}

/// A generated landscape: muted sky, sun and two ridges, varied by `n`, with `n` in a corner.
/// Every seventh image is upright, so the grid shows both shapes.
fn synthetic(n: u32, long: u32, short: u32) -> Rgba {
    let (width, height) = if n % 7 == 3 {
        (short, long)
    } else {
        (long, short)
    };
    // A cheap deterministic spread of values in 0..1.
    let random = |salt: u32| {
        let x = n
            .wrapping_mul(2_654_435_761)
            .wrapping_add(salt.wrapping_mul(40_503));
        ((x ^ (x >> 15)).wrapping_mul(2_246_822_519) >> 24) as f32 / 255.0
    };
    type Rgb = [f32; 3];
    let mix = |a: Rgb, b: Rgb, t: f32| -> Rgb { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) };
    const SKIES: [(Rgb, Rgb); 5] = [
        ([92.0, 120.0, 156.0], [196.0, 204.0, 210.0]),
        ([70.0, 82.0, 122.0], [222.0, 168.0, 132.0]),
        ([120.0, 136.0, 148.0], [200.0, 200.0, 196.0]),
        ([38.0, 52.0, 82.0], [128.0, 130.0, 156.0]),
        ([104.0, 150.0, 172.0], [224.0, 214.0, 188.0]),
    ];
    const LANDS: [Rgb; 4] = [
        [82.0, 96.0, 70.0],
        [112.0, 94.0, 70.0],
        [66.0, 84.0, 92.0],
        [90.0, 78.0, 88.0],
    ];
    let (top, horizon) = SKIES[(random(1) * 4.99) as usize];
    let land = LANDS[(random(2) * 3.99) as usize];
    let far = mix(land, horizon, 0.45);
    let near = mix(land, [20.0, 22.0, 24.0], 0.45);

    // The height of each ridge, per column, as a fraction from the top.
    let ridge = |base: f32, swing: f32, salt: u32| -> Vec<u32> {
        let (phase, waves) = (random(salt) * 6.3, 3.0 + random(salt + 1) * 5.0);
        (0..width)
            .map(|x| {
                let u = x as f32 / width as f32;
                let y = base
                    + swing * (u * waves + phase).sin()
                    + swing * 0.4 * (u * waves * 2.7 + phase).sin();
                (y * height as f32) as u32
            })
            .collect()
    };
    let far_ridge = ridge(0.58 + random(3) * 0.1, 0.07, 4);
    let near_ridge = ridge(0.76 + random(6) * 0.08, 0.05, 7);

    let sun = [
        (0.15 + random(9) * 0.7) * width as f32,
        (0.2 + random(10) * 0.28) * height as f32,
    ];
    let radius = short as f32 * 0.075;

    let mut data = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        let v = y as f32 / height as f32;
        let sky = mix(top, horizon, (v / 0.68).min(1.0));
        let shade = |c: Rgb| mix(c, [16.0, 18.0, 20.0], (v - 0.55).max(0.0));
        let (far, near) = (shade(far), shade(near));
        let dy = y as f32 - sun[1];
        for x in 0..width {
            let column = x as usize;
            let color = if y >= near_ridge[column] {
                near
            } else if y >= far_ridge[column] {
                far
            } else {
                let dx = x as f32 - sun[0];
                if dx.abs() < radius && dx * dx + dy * dy < radius * radius {
                    [244.0, 232.0, 208.0]
                } else {
                    sky
                }
            };
            data.extend_from_slice(&[color[0] as u8, color[1] as u8, color[2] as u8, 255]);
        }
    }
    let mut image = Rgba {
        width,
        height,
        data,
    };
    draw_number(&mut image, n, short / 70);
    image
}

/// Writes `n` near the lower left in a 3×5 pixel font of `unit`-sized dots.
fn draw_number(image: &mut Rgba, n: u32, unit: u32) {
    const DIGITS: [u16; 10] = [
        0o75557, 0o26227, 0o71747, 0o71717, 0o55711, 0o74717, 0o74757, 0o71111, 0o75757, 0o75717,
    ];
    let (left, top) = (unit * 5, image.height.saturating_sub(unit * 10));
    for (i, c) in format!("{n:05}").bytes().enumerate() {
        let glyph = DIGITS[(c - b'0') as usize];
        for row in 0..5 {
            for col in 0..3 {
                if glyph >> ((4 - row) * 3 + (2 - col)) & 1 == 0 {
                    continue;
                }
                let x0 = left + (i as u32 * 4 + col) * unit;
                let y0 = top + row * unit;
                for y in y0..y0 + unit {
                    let at = ((y * image.width + x0) * 4) as usize;
                    image.data[at..at + unit as usize * 4].fill(200);
                }
            }
        }
    }
}

/// The images in `dir` (NEF and JPEG, not recursive), sorted by name. A JPEG next to a NEF of
/// the same basename belongs to it and is not listed twice.
pub fn scan_folder(dir: &Path) -> Result<Vec<Item>> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .with_context(|| format!("read {}", dir.display()))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            is_jpeg(path)
                || path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("nef"))
        })
        .collect();
    paths.sort();
    let raws: std::collections::HashSet<PathBuf> = paths
        .iter()
        .filter(|p| !is_jpeg(p))
        .map(|p| p.with_extension(""))
        .collect();
    paths.retain(|p| !is_jpeg(p) || !raws.contains(&p.with_extension("")));
    Ok(paths.into_iter().map(Item::File).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedded::tests::fake_jpeg;

    /// 2×1: red then green.
    fn two_pixels() -> Rgba {
        Rgba {
            width: 2,
            height: 1,
            data: vec![255, 0, 0, 255, 0, 255, 0, 255],
        }
    }

    #[test]
    fn rotate_90_turns_a_row_into_a_column_clockwise() {
        let turned = orient(two_pixels(), Orientation::Rotate90);

        assert_eq!((turned.width, turned.height), (1, 2));
        assert_eq!(turned.data, two_pixels().data);
    }

    #[test]
    fn rotate_270_turns_a_row_into_a_column_counter_clockwise() {
        let turned = orient(two_pixels(), Orientation::Rotate270);

        assert_eq!((turned.width, turned.height), (1, 2));
        assert_eq!(turned.data, vec![0, 255, 0, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn fit_keeps_the_aspect_ratio_and_never_upscales() {
        let big = fit(synthetic(1, 640, 424), 320);
        let small = fit(two_pixels(), 320);

        assert_eq!((big.width, big.height), (320, 212));
        assert_eq!(big.data.len(), 320 * 212 * 4);
        assert_eq!((small.width, small.height), (2, 1));
    }

    #[test]
    fn a_folder_lists_nefs_and_lone_jpegs_by_name() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["b.NEF", "b.jpg", "a.JPG", "notes.txt"] {
            std::fs::write(dir.path().join(name), fake_jpeg(8, 8)).unwrap();
        }

        let names: Vec<String> = scan_folder(dir.path())
            .unwrap()
            .iter()
            .map(Item::name)
            .collect();

        assert_eq!(names, ["a.JPG", "b.NEF"]);
    }
}
