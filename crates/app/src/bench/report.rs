use std::time::Duration;

use super::harness::{FRAME, Frames, Harness, Startup};
use crate::app::WINDOW;
use crate::options::Options;

pub(super) fn print_environment(harness: &Harness, options: &Options) {
    let scale = options.bench_scale;
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!("adapter: {}", rune::describe_gpu(&harness.gpu.device));
    println!(
        "window: {}x{} points at {scale}x ({}x{} px), {build} build, {} cores",
        WINDOW.0,
        WINDOW.1,
        (WINDOW.0 * scale) as u32,
        (WINDOW.1 * scale) as u32,
        std::thread::available_parallelism().map_or(0, |count| count.get()),
    );
}

pub(super) fn print_startup(startup: &Startup, harness: &Harness) {
    let columns = harness.state().grid_layout().columns;
    let image_count = harness.state().photos.image_count();
    println!(
        "images: {image_count}, {columns} columns, {} rows",
        image_count.div_ceil(columns)
    );
    println!("\n## Startup\n");
    println!(
        "RSS with only the GPU set up: {}",
        startup.memory_before_app
    );
    println!(
        "state + first frame: {:.0} ms (first frame cpu {:.1} ms, gpu {:.1} ms)",
        startup.to_first_frame, startup.first_frame.cpu, startup.first_frame.gpu
    );
    println!(
        "visible and overscan thumbnails decoded: +{:.0} ms",
        startup.to_thumbnails
    );
}

pub(super) fn print_memory_header(title: &str) {
    println!("\n## {title}\n");
    println!("| when | RSS | peak RSS | thumbnails held | image atlas |");
    println!("|---|---|---|---|---|");
}

pub(super) fn print_memory_row(harness: &Harness, when: &str) {
    let thumbnails = harness.state().thumbnails.usage();
    let pages = &harness.runtime.images.pages;
    let atlas_bytes: usize = pages.iter().map(|page| page.pixel_bytes()).sum();
    let active_pages = pages.iter().filter(|page| page.is_active()).count();
    println!(
        "| {when} | {} | {} | {} / {:.0} MB | {active_pages} / {:.0} MB |",
        resident_memory("VmRSS:"),
        resident_memory("VmHWM:"),
        thumbnails.textures,
        megabytes(thumbnails.bytes),
        megabytes(atlas_bytes),
    );
}

pub(super) fn print_scroll_header() {
    println!(
        "\n## Scrolling the grid ({} ms a frame at 60 Hz)\n",
        FRAME.as_millis()
    );
    println!(
        "| scenario (per frame) | cpu p50 | cpu p95 | cpu max | gpu p50 | gpu p95 | gpu max | total >16.7 ms | blank cells (mean) |"
    );
    println!("|---|---|---|---|---|---|---|---|---|");
}

pub(super) fn print_scroll_row(scenario: &str, frames: &Frames) {
    let cpu: Vec<f64> = frames.times.iter().map(|time| time.cpu).collect();
    let gpu: Vec<f64> = frames.times.iter().map(|time| time.gpu).collect();
    let over_budget = frames
        .times
        .iter()
        .filter(|time| time.cpu + time.gpu > milliseconds(FRAME))
        .count();
    let mean_blank =
        frames.blank_shares.iter().sum::<f64>() / frames.blank_shares.len().max(1) as f64;
    println!(
        "| {scenario} | {} | {} | {over_budget}/{} | {:.0}% |",
        three_percentiles(&cpu),
        three_percentiles(&gpu),
        frames.times.len(),
        mean_blank * 100.0
    );
}

fn three_percentiles(values: &[f64]) -> String {
    format!(
        "{:.1} | {:.1} | {:.1}",
        percentile(values, 0.5),
        percentile(values, 0.95),
        percentile(values, 1.0)
    )
}

pub(super) fn median_and_worst(values: &[f64]) -> String {
    format!(
        "median {:.0}, max {:.0}",
        percentile(values, 0.5),
        percentile(values, 1.0)
    )
}

pub(super) fn percentile(values: &[f64], fraction: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let position = (sorted.len().saturating_sub(1) as f64 * fraction).round() as usize;
    sorted.get(position).copied().unwrap_or(0.0)
}

pub(super) fn milliseconds(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.0
}

pub(super) fn megabytes(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

pub(super) fn reset_peak_memory() {
    const RESET_PEAK_RSS: &str = "5";
    std::fs::write("/proc/self/clear_refs", RESET_PEAK_RSS).ok();
}

pub(super) fn resident_memory(field: &str) -> String {
    match kilobytes_resident(field) {
        0 => "n/a".into(),
        kilobytes => format!("{} MB", kilobytes / 1024),
    }
}

pub(super) fn kilobytes_resident(field: &str) -> u64 {
    let reading = || {
        let status = std::fs::read_to_string("/proc/self/status").ok()?;
        let line = status.lines().find_map(|line| line.strip_prefix(field))?;
        line.split_whitespace().next()?.parse().ok()
    };
    reading().unwrap_or(0)
}
