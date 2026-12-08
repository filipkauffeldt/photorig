use std::sync::Arc;
use std::thread::sleep;
use std::time::{Duration, Instant};

use photorig_preview::RgbaImage;
use rune::{ImageCache, Pixels};

use super::report::{milliseconds, percentile};
use crate::app;
use crate::decode;
use crate::error::AppError;
use crate::loader::SCREEN_EDGE;
use crate::options::Options;

pub(super) fn report(options: &Options) -> Result<(), AppError> {
    let items = app::load_items(options)?;
    let item = items.first().ok_or(AppError::NothingToBenchmark)?;
    println!("\n## Decode cost without Rune (median of 5, one thread, file already cached)\n");
    println!(
        "thumbnail: {:.1} ms",
        median_time(|| item.thumbnail(320).map(drop))?
    );
    println!(
        "loupe preview: {:.1} ms",
        median_time(|| item.preview().map(drop))?
    );
    println!(
        "full image: {:.1} ms",
        median_time(|| item.full().map(drop))?
    );
    let full = item.full()?;
    println!(
        "screen-size copy of the full image ({}x{} to {SCREEN_EDGE}): {:.1} ms",
        full.width,
        full.height,
        median_time(|| decode::scaled_copy(&full, SCREEN_EDGE).map(drop))?
    );
    println!(
        "for comparison, mipmaps with Rune's `rgba_into`: {:.1} ms",
        median_mipmap_time(&full)?
    );
    Ok(())
}

fn median_time(mut work: impl FnMut() -> Result<(), AppError>) -> Result<f64, AppError> {
    let mut times = Vec::new();
    for _ in 0..5 {
        let started = Instant::now();
        work()?;
        times.push(milliseconds(started.elapsed()));
    }
    Ok(percentile(&times, 0.5))
}

fn median_mipmap_time(full: &RgbaImage) -> Result<f64, AppError> {
    let cache = ImageCache::new(Arc::new(|| {}));
    let texture = Pixels::new();
    median_time(|| {
        texture.set(0, 0, Vec::new());
        cache.rgba_into(&texture, full.width, full.height, full.pixels.clone());
        while texture.size() != (full.width, full.height) {
            sleep(Duration::from_micros(500));
        }
        Ok(())
    })
}
