//! `cull preview`: show what is inside a RAW file, write its JPEGs out, and time the work.

use std::fs::{self, File};
use std::hint::black_box;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use cull_core::Orientation;
use cull_preview::{
    Backend, CacheLevel, NefFile, NefInfo, Preview, PreviewCache, PreviewFormat, SCREEN_EDGE,
    THUMBNAIL_EDGE, decode_jpeg_with, encode_jpeg, orient, render_from_bytes,
};

#[derive(clap::Args)]
pub struct Args {
    /// NEF files to read. They are never modified.
    #[arg(required = true)]
    files: Vec<PathBuf>,
    /// Where to write the extracted JPEGs and the upright thumbnail and screen previews.
    #[arg(long)]
    out: PathBuf,
    /// Also time every step repeatedly and print a table of medians (use a --release build).
    #[arg(long)]
    bench: bool,
    /// Repetitions per measurement with --bench.
    #[arg(long, default_value_t = 15)]
    iterations: usize,
}

pub fn run(args: Args) -> Result<()> {
    fs::create_dir_all(&args.out).with_context(|| format!("creating {}", args.out.display()))?;
    let mut failed = 0;
    for path in &args.files {
        if let Err(e) = extract(path, &args.out) {
            eprintln!("{}: {e:#}", path.display());
            failed += 1;
        }
    }
    if failed > 0 {
        bail!("{failed} of {} files failed", args.files.len());
    }
    if args.bench {
        bench(&args.files, &args.out, args.iterations.max(1))?;
    }
    Ok(())
}

/// Counts what is actually read from the file.
struct Counting {
    file: File,
    bytes: u64,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.file.read(buf)?;
        self.bytes += n as u64;
        Ok(n)
    }
}

impl Seek for Counting {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.file.seek(to)
    }
}

fn millis(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1e3
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn extract(path: &Path, out: &Path) -> Result<()> {
    // The first timings are the interesting ones when the file is not in the page cache.
    let start = Instant::now();
    let mut reader = Counting {
        file: File::open(path)?,
        bytes: 0,
    };
    let info = NefInfo::from_reader(&mut reader)?;
    let parsed = millis(start);

    println!("{}", path.display());
    println!(
        "  {} (serial {}), captured {}, orientation {:?}",
        info.camera.model.as_deref().unwrap_or("unknown camera"),
        info.camera.serial.as_deref().unwrap_or("unknown"),
        info.capture_time.map_or("unknown".into(), |t| t
            .format("%Y-%m-%d %H:%M:%S%.3f")
            .to_string()),
        info.orientation,
    );
    println!(
        "  header: {parsed:.2} ms, {} of {} bytes read",
        reader.bytes,
        reader.file.metadata()?.len()
    );

    for preview in &info.previews {
        let start = Instant::now();
        let data = preview.read(&mut reader)?;
        let read = millis(start);
        let name = format!("{}_{}x{}.jpg", stem(path), preview.width, preview.height);
        let jpeg = match preview.format {
            PreviewFormat::Jpeg => data,
            PreviewFormat::Rgb8 => encode_jpeg(&preview.decode(&data, None)?, 95)?,
        };
        fs::write(out.join(&name), &jpeg)?;
        println!(
            "  {:>9} {:>9?} {:?}: {:>9} bytes at {:>9}, read {read:.2} ms -> {name}",
            format!("{}x{}", preview.width, preview.height),
            preview.kind,
            preview.format,
            preview.len,
            preview.offset,
        );
    }

    let mut nef = NefFile::open(path)?;
    for (suffix, edge) in [("thumb", THUMBNAIL_EDGE), ("screen", SCREEN_EDGE)] {
        let start = Instant::now();
        let img = nef.render(edge)?;
        let took = millis(start);
        let name = format!("{}_{suffix}.jpg", stem(path));
        fs::write(out.join(&name), encode_jpeg(&img, 90)?)?;
        println!(
            "  {suffix}: {}x{} upright, read+decode {took:.2} ms -> {name}",
            img.width, img.height
        );
    }
    Ok(())
}

/// Median wall time in milliseconds, after one unmeasured warm-up.
fn time<T>(iterations: usize, mut f: impl FnMut() -> Result<T>) -> Result<f64> {
    black_box(f()?);
    let mut samples = Vec::with_capacity(iterations);
    for _ in 0..iterations {
        let start = Instant::now();
        black_box(f()?);
        samples.push(millis(start));
    }
    samples.sort_by(f64::total_cmp);
    Ok(samples[samples.len() / 2])
}

#[derive(Default)]
struct Table {
    rows: Vec<(String, Vec<f64>)>,
}

impl Table {
    fn add(&mut self, label: impl Into<String>, ms: f64) {
        let label = label.into();
        match self.rows.iter_mut().find(|(l, _)| *l == label) {
            Some((_, values)) => values.push(ms),
            None => self.rows.push((label, vec![ms])),
        }
    }

    fn print(&self, files: &[PathBuf]) {
        let names: Vec<String> = files.iter().map(|f| stem(f)).collect();
        println!("\n| step (median ms) | {} |", names.join(" | "));
        println!("|---|{}", "--:|".repeat(names.len()));
        for (label, values) in &self.rows {
            let cells: Vec<String> = values
                .iter()
                .map(|&v| {
                    let digits = if v < 1.0 { 3 } else { 1 };
                    format!("{v:.digits$}")
                })
                .collect();
            println!("| {label} | {} |", cells.join(" | "));
        }
    }
}

fn bench(files: &[PathBuf], out: &Path, n: usize) -> Result<()> {
    let mut table = Table::default();
    let cache_dir = out.join("bench-cache");
    let cache = PreviewCache::new(&cache_dir);

    for path in files {
        let data = fs::read(path)?;
        let info = NefInfo::from_bytes(&data)?;
        let preview =
            |edge| -> Result<Preview> { Ok(*info.preview_for(edge).context("no preview")?) };
        // Roughly: grid cell, quick loupe, sharp loupe, 100% view.
        let thumb = preview(THUMBNAIL_EDGE)?;
        let quick = preview(1600)?;
        let screen = preview(SCREEN_EDGE)?;
        let full = preview(u32::MAX)?;

        table.add(
            "header parse, slice",
            time(n, || Ok(NefInfo::from_bytes(&data)?))?,
        );
        table.add(
            "header parse, file (open + parse)",
            time(n, || Ok(NefFile::open(path)?))?,
        );
        for (name, p) in [("thumbnail", thumb), ("full", full)] {
            let size = format!("{}x{}", p.width, p.height);
            table.add(
                format!("extract {name} JPEG {size}, slice (parse + copy)"),
                time(n, || {
                    let info = NefInfo::from_bytes(&data)?;
                    let found = info.previews.iter().find(|x| x.offset == p.offset);
                    Ok(found.context("no preview")?.slice(&data)?.to_vec())
                })?,
            );
            table.add(
                format!("extract {name} JPEG {size}, file (open + parse + read)"),
                time(n, || Ok(NefFile::open(path)?.read(&p)?))?,
            );
        }

        let cases = [
            ("thumbnail", thumb, Some(THUMBNAIL_EDGE)),
            ("quick loupe", quick, None),
            ("screen", screen, Some(SCREEN_EDGE)),
            ("100%", full, None),
        ];
        for (name, p, edge) in cases {
            let jpeg = p.slice(&data)?;
            for &backend in Backend::available() {
                let img = decode_jpeg_with(backend, jpeg, edge)?;
                table.add(
                    format!(
                        "decode {name}: {}x{} -> {}x{}, {}",
                        p.width,
                        p.height,
                        img.width,
                        img.height,
                        backend.name()
                    ),
                    time(n, || Ok(decode_jpeg_with(backend, jpeg, edge)?))?,
                );
            }
        }

        for (name, edge) in [("thumbnail", THUMBNAIL_EDGE), ("screen", SCREEN_EDGE)] {
            let img = render_from_bytes(&info, &data, edge)?;
            table.add(
                format!("rotate 90°, {name} (portrait shots only)"),
                time(n, || Ok(orient(img.clone(), Orientation::Rotate90)))?,
            );
        }

        for (name, level) in [
            ("thumbnail", CacheLevel::Thumbnail),
            ("screen", CacheLevel::Screen),
        ] {
            let key = cull_preview::CacheKey::for_file(path)?;
            let img = render_from_bytes(&info, &data, level.long_edge())?;
            table.add(
                format!("cache store {name} (encode + write)"),
                time(n, || Ok(cache.put(&key, level, &img)?))?,
            );
            table.add(
                format!("cache hit {name} (stat + read + decode)"),
                time(n, || Ok(cache.load_or_render(path, level)?))?,
            );
        }
    }

    fs::remove_dir_all(&cache_dir)?;
    table.print(files);
    Ok(())
}
