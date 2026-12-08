use std::fs::{self, File};
use std::hint::black_box;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use photorig_core::Orientation;
use photorig_preview::{
    Backend, CacheKey, CacheLevel, Preview, PreviewCache, PreviewFormat, RawFile, RawInfo,
    SCREEN_EDGE, THUMBNAIL_EDGE, decode_jpeg_with, encode_jpeg, orient, render_from_bytes,
};

const QUICK_LOUPE_EDGE: u32 = 1600;
const OUTPUT_JPEG_QUALITY: u8 = 90;
const THUMBNAIL_BITMAP_JPEG_QUALITY: u8 = 95;

#[derive(clap::Args)]
pub struct Args {
    #[arg(required = true, help = "Raw files to read. They are never modified")]
    files: Vec<PathBuf>,
    #[arg(
        long = "out",
        value_name = "OUT",
        help = "Where to write the extracted JPEGs and the upright thumbnail and screen previews"
    )]
    output_directory: PathBuf,
    #[arg(
        long = "bench",
        help = "Also time every step repeatedly and print a table of medians (use a --release build)"
    )]
    benchmark: bool,
    #[arg(
        long,
        default_value_t = 15,
        help = "Repetitions per measurement with --bench"
    )]
    iterations: usize,
}

pub fn run(arguments: Args) -> Result<()> {
    create_output_directory(&arguments.output_directory)?;
    extract_every_file(&arguments.files, &arguments.output_directory)?;
    if arguments.benchmark {
        benchmark_every_file(
            &arguments.files,
            &arguments.output_directory,
            arguments.iterations.max(1),
        )?;
    }
    Ok(())
}

fn create_output_directory(output_directory: &Path) -> Result<()> {
    fs::create_dir_all(output_directory)
        .with_context(|| format!("creating {}", output_directory.display()))
}

fn extract_every_file(raw_paths: &[PathBuf], output_directory: &Path) -> Result<()> {
    let mut failed_count = 0;
    for raw_path in raw_paths {
        if let Err(failure) = extract_file(raw_path, output_directory) {
            eprintln!("{}: {failure:#}", raw_path.display());
            failed_count += 1;
        }
    }
    if failed_count > 0 {
        bail!("{failed_count} of {} files failed", raw_paths.len());
    }
    Ok(())
}

fn extract_file(raw_path: &Path, output_directory: &Path) -> Result<()> {
    let mut header = read_header_timed(raw_path)?;
    print_header_summary(raw_path, &header)?;
    for preview in &header.info.previews {
        write_embedded_preview(&mut header.reader, preview, raw_path, output_directory)?;
    }
    write_upright_renders(raw_path, output_directory)
}

struct CountingReader {
    file: File,
    bytes_read: u64,
}

impl Read for CountingReader {
    fn read(&mut self, destination: &mut [u8]) -> io::Result<usize> {
        let read_length = self.file.read(destination)?;
        self.bytes_read += read_length as u64;
        Ok(read_length)
    }
}

impl Seek for CountingReader {
    fn seek(&mut self, target: SeekFrom) -> io::Result<u64> {
        self.file.seek(target)
    }
}

struct TimedHeader {
    reader: CountingReader,
    info: RawInfo,
    milliseconds: f64,
}

fn read_header_timed(raw_path: &Path) -> Result<TimedHeader> {
    let started = Instant::now();
    let mut reader = CountingReader {
        file: File::open(raw_path)?,
        bytes_read: 0,
    };
    let info = RawInfo::from_reader(&mut reader)?;
    let milliseconds = elapsed_milliseconds(started);
    Ok(TimedHeader {
        reader,
        info,
        milliseconds,
    })
}

fn print_header_summary(raw_path: &Path, header: &TimedHeader) -> Result<()> {
    let camera = &header.info.camera;
    let capture_time = header.info.capture_time.map_or_else(
        || "unknown".to_owned(),
        |capture_time| capture_time.format("%Y-%m-%d %H:%M:%S%.3f").to_string(),
    );
    println!("{}", raw_path.display());
    println!(
        "  {} (serial {}), captured {capture_time}, orientation {:?}",
        camera.model.as_deref().unwrap_or("unknown camera"),
        camera.serial.as_deref().unwrap_or("unknown"),
        header.info.orientation,
    );
    println!(
        "  header: {:.2} ms, {} of {} bytes read",
        header.milliseconds,
        header.reader.bytes_read,
        header.reader.file.metadata()?.len()
    );
    Ok(())
}

fn write_embedded_preview(
    reader: &mut CountingReader,
    preview: &Preview,
    raw_path: &Path,
    output_directory: &Path,
) -> Result<()> {
    let started = Instant::now();
    let preview_bytes = preview.read(reader)?;
    let read_milliseconds = elapsed_milliseconds(started);
    let size = format!("{}x{}", preview.width, preview.height);
    let file_name = format!("{}_{size}.jpg", file_stem_of(raw_path));
    let jpeg = as_jpeg(preview, preview_bytes)?;
    fs::write(output_directory.join(&file_name), jpeg)?;
    println!(
        "  {size:>9} {:>19} {:?}: {:>9} bytes at {:>9}, read {read_milliseconds:.2} ms -> {file_name}",
        format!("{:?}", preview.kind),
        preview.format,
        preview.byte_length,
        preview.file_offset,
    );
    Ok(())
}

fn as_jpeg(preview: &Preview, preview_bytes: Vec<u8>) -> Result<Vec<u8>> {
    match preview.format {
        PreviewFormat::Jpeg => Ok(preview_bytes),
        PreviewFormat::UncompressedRgb => {
            let decoded_image = preview.decode(&preview_bytes, None)?;
            Ok(encode_jpeg(&decoded_image, THUMBNAIL_BITMAP_JPEG_QUALITY)?)
        }
    }
}

fn write_upright_renders(raw_path: &Path, output_directory: &Path) -> Result<()> {
    let mut raw_file = RawFile::open(raw_path)?;
    for (render_name, long_edge) in [("thumb", THUMBNAIL_EDGE), ("screen", SCREEN_EDGE)] {
        let started = Instant::now();
        let rendered_image = raw_file.render(long_edge)?;
        let render_milliseconds = elapsed_milliseconds(started);
        let file_name = format!("{}_{render_name}.jpg", file_stem_of(raw_path));
        let jpeg = encode_jpeg(&rendered_image, OUTPUT_JPEG_QUALITY)?;
        fs::write(output_directory.join(&file_name), jpeg)?;
        println!(
            "  {render_name}: {}x{} upright, read+decode {render_milliseconds:.2} ms -> {file_name}",
            rendered_image.width, rendered_image.height
        );
    }
    Ok(())
}

fn elapsed_milliseconds(started: Instant) -> f64 {
    started.elapsed().as_secs_f64() * 1e3
}

fn file_stem_of(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

struct LoadedRaw<'a> {
    path: &'a Path,
    file_bytes: Vec<u8>,
    info: RawInfo,
}

impl LoadedRaw<'_> {
    fn preview_for(&self, long_edge: u32) -> Result<Preview> {
        let preview = self.info.preview_for(long_edge).context("no preview")?;
        Ok(*preview)
    }
}

fn benchmark_every_file(
    raw_paths: &[PathBuf],
    output_directory: &Path,
    iterations: usize,
) -> Result<()> {
    let cache_directory = output_directory.join("bench-cache");
    let cache = PreviewCache::new(&cache_directory);
    let mut table = Table::default();
    for raw_path in raw_paths {
        let raw = load_raw(raw_path)?;
        time_header_parsing(&raw, iterations, &mut table)?;
        time_jpeg_extraction(&raw, iterations, &mut table)?;
        time_decoding(&raw, iterations, &mut table)?;
        time_rotation(&raw, iterations, &mut table)?;
        time_cache(&raw, &cache, iterations, &mut table)?;
    }
    fs::remove_dir_all(&cache_directory)?;
    table.print_markdown(raw_paths);
    Ok(())
}

fn load_raw(path: &Path) -> Result<LoadedRaw<'_>> {
    let file_bytes = fs::read(path)?;
    let info = RawInfo::from_bytes(&file_bytes)?;
    Ok(LoadedRaw {
        path,
        file_bytes,
        info,
    })
}

fn time_header_parsing(raw: &LoadedRaw, iterations: usize, table: &mut Table) -> Result<()> {
    table.record(
        "header parse, slice",
        median_milliseconds(iterations, || Ok(RawInfo::from_bytes(&raw.file_bytes)?))?,
    );
    table.record(
        "header parse, file (open + parse)",
        median_milliseconds(iterations, || Ok(RawFile::open(raw.path)?))?,
    );
    Ok(())
}

fn time_jpeg_extraction(raw: &LoadedRaw, iterations: usize, table: &mut Table) -> Result<()> {
    for (preview_name, long_edge) in [("thumbnail", THUMBNAIL_EDGE), ("full", u32::MAX)] {
        let preview = raw.preview_for(long_edge)?;
        table.record(
            format!("extract {preview_name} JPEG, slice (parse + copy)"),
            median_milliseconds(iterations, || copy_preview_out_of_slice(raw, &preview))?,
        );
        table.record(
            format!("extract {preview_name} JPEG, file (open + parse + read)"),
            median_milliseconds(iterations, || Ok(RawFile::open(raw.path)?.read(&preview)?))?,
        );
    }
    Ok(())
}

fn copy_preview_out_of_slice(raw: &LoadedRaw, wanted: &Preview) -> Result<Vec<u8>> {
    let info = RawInfo::from_bytes(&raw.file_bytes)?;
    let found = info
        .previews
        .iter()
        .find(|preview| preview.file_offset == wanted.file_offset)
        .context("no preview")?;
    Ok(found.slice(&raw.file_bytes)?.to_vec())
}

fn time_decoding(raw: &LoadedRaw, iterations: usize, table: &mut Table) -> Result<()> {
    let decode_cases = [
        ("thumbnail", THUMBNAIL_EDGE, Some(THUMBNAIL_EDGE)),
        ("quick loupe", QUICK_LOUPE_EDGE, None),
        ("screen", SCREEN_EDGE, Some(SCREEN_EDGE)),
        ("100%", u32::MAX, None),
    ];
    for (case_name, source_long_edge, max_edge) in decode_cases {
        let jpeg = raw.preview_for(source_long_edge)?.slice(&raw.file_bytes)?;
        for &backend in Backend::available() {
            table.record(
                format!("decode {case_name}, {}", backend.name()),
                median_milliseconds(iterations, || {
                    Ok(decode_jpeg_with(backend, jpeg, max_edge)?)
                })?,
            );
        }
    }
    Ok(())
}

fn time_rotation(raw: &LoadedRaw, iterations: usize, table: &mut Table) -> Result<()> {
    for (size_name, long_edge) in [("thumbnail", THUMBNAIL_EDGE), ("screen", SCREEN_EDGE)] {
        let image = render_from_bytes(&raw.info, &raw.file_bytes, long_edge)?;
        table.record(
            format!("rotate 90°, {size_name} (portrait shots only)"),
            median_milliseconds(iterations, || {
                Ok(orient(image.clone(), Orientation::Rotate90))
            })?,
        );
    }
    Ok(())
}

fn time_cache(
    raw: &LoadedRaw,
    cache: &PreviewCache,
    iterations: usize,
    table: &mut Table,
) -> Result<()> {
    let levels = [
        ("thumbnail", CacheLevel::Thumbnail),
        ("screen", CacheLevel::Screen),
    ];
    for (level_name, level) in levels {
        let key = CacheKey::for_file(raw.path)?;
        let image = render_from_bytes(&raw.info, &raw.file_bytes, level.long_edge())?;
        table.record(
            format!("cache store {level_name} (encode + write)"),
            median_milliseconds(iterations, || Ok(cache.put(&key, level, &image)?))?,
        );
        table.record(
            format!("cache hit {level_name} (stat + read + decode)"),
            median_milliseconds(iterations, || Ok(cache.load_or_render(raw.path, level)?))?,
        );
    }
    Ok(())
}

fn median_milliseconds<T>(iterations: usize, mut step: impl FnMut() -> Result<T>) -> Result<f64> {
    black_box(step()?);
    let mut timings = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let started = Instant::now();
        black_box(step()?);
        timings.push(elapsed_milliseconds(started));
    }
    timings.sort_by(f64::total_cmp);
    Ok(timings[timings.len() / 2])
}

#[derive(Default)]
struct Table {
    rows: Vec<(String, Vec<f64>)>,
}

impl Table {
    fn record(&mut self, file_independent_label: impl Into<String>, milliseconds: f64) {
        let label = file_independent_label.into();
        match self
            .rows
            .iter_mut()
            .find(|(existing, _)| *existing == label)
        {
            Some((_, timings)) => timings.push(milliseconds),
            None => self.rows.push((label, vec![milliseconds])),
        }
    }

    fn print_markdown(&self, raw_paths: &[PathBuf]) {
        let column_names: Vec<String> = raw_paths.iter().map(|path| file_stem_of(path)).collect();
        println!("\n| step (median ms) | {} |", column_names.join(" | "));
        println!("|---|{}", "--:|".repeat(column_names.len()));
        for (label, timings) in &self.rows {
            let cells: Vec<String> = timings.iter().map(|&timing| table_cell(timing)).collect();
            println!("| {label} | {} |", cells.join(" | "));
        }
    }
}

fn table_cell(milliseconds: f64) -> String {
    let decimals = if milliseconds < 1.0 { 3 } else { 1 };
    format!("{milliseconds:.decimals$}")
}
