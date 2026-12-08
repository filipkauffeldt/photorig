use std::fs::File;
use std::io::BufReader;
use std::path::Path;

use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, point};
use photorig_preview::RgbaImage;

use super::{WatermarkError, WatermarkMark};

const BUNDLED_FONT: &[u8] = include_bytes!("../../../assets/Inter-SemiBold.ttf");
const TEXT_PIXEL_HEIGHT: f32 = 160.0;
const TEXT_PADDING: u32 = 16;
const SHADOW_OFFSET: u32 = 5;
const SHADOW_STRENGTH: u32 = 140;

pub(super) fn rasterize(mark: &WatermarkMark) -> Result<RgbaImage, WatermarkError> {
    match mark {
        WatermarkMark::Logo { file } => decode_png(file),
        WatermarkMark::Text { text } => render_text(text),
    }
}

fn decode_png(file: &Path) -> Result<RgbaImage, WatermarkError> {
    let unreadable = |failure: std::io::Error| WatermarkError::LogoUnreadable {
        path: file.to_owned(),
        message: failure.to_string(),
    };
    let undecodable = |failure: png::DecodingError| WatermarkError::LogoUndecodable {
        path: file.to_owned(),
        message: failure.to_string(),
    };
    let mut decoder = png::Decoder::new(BufReader::new(File::open(file).map_err(unreadable)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(undecodable)?;
    let mut samples = vec![0; reader.output_buffer_size().unwrap_or_default()];
    let frame = reader.next_frame(&mut samples).map_err(undecodable)?;
    let pixels = rgba_from(&samples[..frame.buffer_size()], frame.color_type);
    match frame.width * frame.height {
        0 => Err(WatermarkError::NothingToDraw),
        _ => Ok(RgbaImage {
            width: frame.width,
            height: frame.height,
            pixels,
        }),
    }
}

fn rgba_from(samples: &[u8], color_type: png::ColorType) -> Vec<u8> {
    match color_type {
        png::ColorType::Rgba => samples.to_vec(),
        png::ColorType::Rgb => samples
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[red, green, blue]| [red, green, blue, u8::MAX])
            .collect(),
        png::ColorType::GrayscaleAlpha => samples
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|&[grey, alpha]| [grey, grey, grey, alpha])
            .collect(),
        png::ColorType::Grayscale | png::ColorType::Indexed => samples
            .iter()
            .flat_map(|&grey| [grey, grey, grey, u8::MAX])
            .collect(),
    }
}

fn render_text(text: &str) -> Result<RgbaImage, WatermarkError> {
    let line = text.trim();
    if line.is_empty() {
        return Err(WatermarkError::NothingToDraw);
    }
    let font = FontRef::try_from_slice(BUNDLED_FONT).expect("the bundled font is a valid TTF");
    let scaled = font.as_scaled(PxScale::from(TEXT_PIXEL_HEIGHT));
    let glyph_ids: Vec<GlyphId> = line
        .chars()
        .map(|character| scaled.glyph_id(character))
        .collect();
    let advance = glyph_ids
        .iter()
        .map(|&glyph| scaled.h_advance(glyph))
        .sum::<f32>();
    let width = advance.ceil() as u32 + 2 * TEXT_PADDING + SHADOW_OFFSET;
    let height = scaled.height().ceil() as u32 + 2 * TEXT_PADDING + SHADOW_OFFSET;
    let mut coverage = vec![0u8; (width * height) as usize];
    let mut pen = TEXT_PADDING as f32;
    let baseline = TEXT_PADDING as f32 + scaled.ascent();
    let mut previous: Option<GlyphId> = None;
    for glyph_id in glyph_ids {
        if let Some(before) = previous {
            pen += scaled.kern(before, glyph_id);
        }
        let glyph = glyph_id.with_scale_and_position(scaled.scale(), point(pen, baseline));
        if let Some(outline) = font.outline_glyph(glyph) {
            let bounds = outline.px_bounds();
            outline.draw(|x, y, covered| {
                let column = bounds.min.x as i32 + x as i32;
                let row = bounds.min.y as i32 + y as i32;
                if column >= 0 && row >= 0 && (column as u32) < width && (row as u32) < height {
                    let index = (row as u32 * width + column as u32) as usize;
                    coverage[index] = coverage[index].max((covered * 255.0) as u8);
                }
            });
        }
        pen += scaled.h_advance(glyph_id);
        previous = Some(glyph_id);
    }
    Ok(white_text_with_shadow(&coverage, width, height))
}

fn white_text_with_shadow(coverage: &[u8], width: u32, height: u32) -> RgbaImage {
    let mut pixels = vec![0u8; (width * height) as usize * 4];
    for row in 0..height {
        for column in 0..width {
            let text = u32::from(coverage[(row * width + column) as usize]);
            let shadow = match (
                column.checked_sub(SHADOW_OFFSET),
                row.checked_sub(SHADOW_OFFSET),
            ) {
                (Some(from_column), Some(from_row)) => {
                    u32::from(coverage[(from_row * width + from_column) as usize]) * SHADOW_STRENGTH
                        / 255
                }
                _ => 0,
            };
            let alpha = text + shadow * (255 - text) / 255;
            let brightness = match alpha {
                0 => 0,
                _ => text * 255 / alpha,
            };
            let index = (row * width + column) as usize * 4;
            pixels[index..index + 4].copy_from_slice(&[
                brightness as u8,
                brightness as u8,
                brightness as u8,
                alpha as u8,
            ]);
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}
