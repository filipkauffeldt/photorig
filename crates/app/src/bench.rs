//! `--bench`: drives the real app headless and renders every frame offscreen, then prints
//! frame times, memory and loupe latency.
//!
//! "cpu" is Rune's share of a frame (handlers, view, layout, paint). "gpu" is encoding,
//! submitting and waiting for the adapter to finish, so on a software adapter it is far slower
//! than on real hardware. Frames are paced at 60 Hz so the decode threads compete as they would
//! in a window. There is no display, so presentation and vsync are not measured.

use std::thread::sleep;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};
use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Key, KeyEvent, Mods, Pixels, Runtime};

use crate::app::{self, Options, WINDOW};
use crate::decode;
use crate::loader::SCREEN_EDGE;
use crate::state::State;

const FRAME: Duration = Duration::from_micros(16_667);

struct Harness {
    rt: Runtime<State>,
    gpu: Gpu,
    renderer: Renderer,
    target: Offscreen,
}

#[derive(Default)]
struct Frames {
    cpu: Vec<f64>,
    gpu: Vec<f64>,
    /// Share of visible cells without a picture, per frame.
    blank: Vec<f64>,
}

impl Harness {
    /// One frame, rendered: `(cpu ms, gpu ms)`.
    fn frame(&mut self) -> (f64, f64) {
        self.frame_sampled(&mut Vec::new())
    }

    /// `frame`, noting how much of what was just painted had no picture.
    fn frame_sampled(&mut self, blank: &mut Vec<f64>) -> (f64, f64) {
        let started = Instant::now();
        self.rt.frame(FRAME.as_secs_f64());
        let cpu = ms(started.elapsed());
        blank.push(self.blank_share());
        let started = Instant::now();
        self.renderer.render_runtime_to_offscreen(
            &self.gpu.device,
            &self.gpu.queue,
            &self.target,
            &mut self.rt,
        );
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the GPU finishes");
        (cpu, ms(started.elapsed()))
    }

    /// Waits for `done`, running the app but not drawing, as an idle window would: the decode
    /// threads get the machine. Then draws one frame. Returns ms from the call to the end of it.
    fn until(&mut self, mut done: impl FnMut(&State) -> bool) -> Result<f64> {
        let started = Instant::now();
        while !done(&self.rt.state) {
            ensure!(started.elapsed() < Duration::from_secs(60), "timed out");
            sleep(Duration::from_millis(1));
            self.rt.frame(0.001);
        }
        self.frame();
        Ok(ms(started.elapsed()))
    }

    /// Redraws without any input: what the adapter alone costs for this screen.
    fn idle(&mut self) -> f64 {
        let frames = self.run(20, |_, _| {});
        percentile(&frames.gpu, 0.5)
    }

    fn key(&mut self, key: Key) {
        self.rt.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
    }

    fn blank_share(&self) -> f64 {
        let s = &self.rt.state;
        let blank = s
            .visible
            .clone()
            .filter(|&i| !s.copying.contains(&i))
            .filter(|&i| s.thumbs.peek(i).is_none_or(|p| p.size() == (0, 0)))
            .count();
        blank as f64 / s.visible.len().max(1) as f64
    }

    /// `count` paced frames, each preceded by `input`.
    fn run(&mut self, count: usize, mut input: impl FnMut(&mut Self, usize)) -> Frames {
        let mut frames = Frames::default();
        for n in 0..count {
            let started = Instant::now();
            input(self, n);
            let (cpu, gpu) = self.frame_sampled(&mut frames.blank);
            frames.cpu.push(cpu);
            frames.gpu.push(gpu);
            sleep(FRAME.saturating_sub(started.elapsed()));
        }
        frames
    }

    /// A wheel scroll over the middle of the grid, `points` down.
    fn scroll(&mut self, points: f32) {
        self.rt
            .wheel_xy(WINDOW.0 / 2.0, WINDOW.1 / 2.0, 0.0, -points);
    }

    fn atlas(&self) -> (usize, f64) {
        let pages = &self.rt.images.pages;
        let bytes: usize = pages.iter().map(|p| p.pixel_bytes()).sum();
        (pages.iter().filter(|p| p.is_active()).count(), mb(bytes))
    }

    fn memory_line(&self, when: &str) {
        let (thumbs, bytes) = self.rt.state.thumbs.usage();
        let (pages, atlas) = self.atlas();
        println!(
            "| {when} | {} | {} | {thumbs} / {:.0} MB | {pages} / {atlas:.0} MB |",
            status_mb("VmRSS:"),
            status_mb("VmHWM:"),
            mb(bytes),
        );
    }
}

pub fn run(options: &Options) -> Result<()> {
    let scale = options.bench_scale;
    let (width, height) = ((WINDOW.0 * scale) as u32, (WINDOW.1 * scale) as u32);
    let gpu = Gpu::headless();
    let renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
    let target = Offscreen::new(&gpu.device, width, height);
    println!("adapter: {}", rune::describe_gpu(&gpu.device));
    println!(
        "window: {}x{} points at {scale}x ({width}x{height} px), {} build, {} cores",
        WINDOW.0,
        WINDOW.1,
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        std::thread::available_parallelism().map_or(0, |n| n.get()),
    );

    println!("RSS with only the GPU set up: {}", status_mb("VmRSS:"));
    let started = Instant::now();
    let rt = app::build(options)?.headless_runtime(WINDOW, Env::new(true, scale));
    let mut h = Harness {
        rt,
        gpu,
        renderer,
        target,
    };
    let (first_cpu, first_gpu) = h.frame();
    let built = ms(started.elapsed());
    ensure!(!h.rt.state.records.is_empty(), "no images");
    h.frame();
    let filled = h.until(|s| s.loader.thumbs_outstanding() == 0)?;
    let columns = h.rt.state.layout().columns;
    println!(
        "images: {}, {columns} columns, {} rows",
        h.rt.state.len(),
        h.rt.state.len().div_ceil(columns)
    );
    println!(
        "\n## Startup\n\nstate + first frame: {built:.0} ms (first frame cpu {first_cpu:.1} ms, gpu {first_gpu:.1} ms)\n\
         visible and overscan thumbnails decoded: +{filled:.0} ms"
    );

    println!(
        "\n## Memory\n\n| when | RSS | peak RSS | thumbnails held | image atlas |\n|---|---|---|---|---|"
    );
    h.memory_line("grid at rest");
    println!(
        "\nredrawing the unchanged grid: gpu {:.1} ms (the adapter's floor)",
        h.idle()
    );

    println!(
        "\n## Scrolling the grid (240 frames each, ms)\n\n\
         | scenario (per frame) | cpu p50 | cpu p95 | cpu max | gpu p50 | gpu p95 | gpu max | total >16.7 ms | blank cells (mean) |\n\
         |---|---|---|---|---|---|---|---|---|"
    );
    let row_height = h.rt.state.layout().row_height;
    let slow = h.run(240, |h, _| h.scroll(8.0));
    report("slow, 8 pt", &slow);
    let fast = h.run(240, |h, _| h.scroll(60.0));
    report("fast, 60 pt", &fast);
    let before = h.rt.state.visible.start;
    let fling = h.run(240, |h, _| h.scroll(row_height * 2.0));
    report("fling, 2 rows", &fling);
    ensure!(
        h.rt.state.visible.start > before || h.rt.state.visible.end == h.rt.state.len(),
        "the wheel did not move the grid"
    );
    let count = h.rt.state.len();
    let jumps = h.run(240, |h, n| {
        if n % 12 == 0 {
            // Spread jumps over the whole list, as dragging a scroll bar does.
            let index = (n / 12 * 7919) % count;
            h.rt.update(move |s, tx| {
                tx.instant();
                s.select(index);
                tx.scroll_into_view(format!("r{}", index / s.layout().columns));
            });
        }
    });
    report("jump anywhere every 12th", &jumps);
    let settle = h.until(|s| s.loader.thumbs_outstanding() == 0)?;
    let arrows = h.run(240, |h, n| {
        if n % 2 == 0 {
            h.key(Key::Down);
        }
    });
    report("arrow down every 2nd", &arrows);
    println!("\nthumbnails caught up {settle:.0} ms after the last jump");
    println!(
        "\n## Memory after scrolling\n\n| when | RSS | peak RSS | thumbnails held | image atlas |\n|---|---|---|---|---|"
    );
    h.memory_line("after the runs above");

    // The whole list end to end, to see that memory stays bounded.
    h.key(Key::Home);
    h.frame();
    let mut sweep_frames = 0;
    while h.rt.state.visible.end < count && sweep_frames < 20_000 {
        h.scroll(row_height * 3.0);
        h.frame();
        sweep_frames += 1;
    }
    h.until(|s| s.loader.thumbs_outstanding() == 0)?;
    h.memory_line(&format!("swept all rows ({sweep_frames} unpaced frames)"));
    let (decoded, failed, mean) = h.rt.state.loader.thumb_stats();
    println!(
        "\nthumbnails decoded: {decoded} ({failed} failed), mean {:.2} ms each on a worker",
        ms(mean)
    );

    loupe(&mut h)?;
    decode_costs(options)?;
    Ok(())
}

/// The loupe holds the full picture of the cursor.
fn full_shown(s: &State) -> bool {
    s.loupe
        .get(&s.cursor)
        .is_some_and(|image| image.size.is_some())
}

/// The loupe holds anything of the cursor's picture (preview or full).
fn picture_shown(s: &State) -> bool {
    s.loupe
        .get(&s.cursor)
        .is_some_and(|image| image.slot.fit.size() != (0, 0))
}

fn loupe(h: &mut Harness) -> Result<()> {
    let neighbours_ready = |s: &State| s.loupe.values().all(|i| i.size.is_some());
    h.key(Key::Home);
    h.frame();
    h.until(|s| s.loader.thumbs_outstanding() == 0)?;
    h.key(Key::Enter);
    h.frame();
    let open = h.until(full_shown)?;

    println!("\n## Loupe (ms from key press to a finished frame)\n");
    println!("first open, nothing cached, until full resolution: {open:.0}");
    h.until(neighbours_ready)?;
    println!(
        "redrawing the unchanged loupe: {:.0} (the adapter's floor)",
        h.idle()
    );

    // Stepping at a reading pace: neighbours have time to decode ahead.
    let (mut steps, mut ready) = (Vec::new(), 0);
    for _ in 0..8 {
        h.until(neighbours_ready)?;
        let started = Instant::now();
        h.key(Key::Right);
        h.frame();
        steps.push(ms(started.elapsed()));
        ready += usize::from(full_shown(&h.rt.state));
    }
    println!(
        "next image, prefetched: {} ({ready}/8 showed full resolution in that first frame)",
        spread(&steps)
    );

    // Jumping somewhere not prefetched.
    let (mut shown, mut preview, mut full) = (Vec::new(), Vec::new(), Vec::new());
    let count = h.rt.state.len();
    for n in 1..=5 {
        h.until(neighbours_ready)?;
        // At least two images from anything already held.
        let index = (h.rt.state.cursor + 3 + n * 97) % count;
        let started = Instant::now();
        h.rt.update(move |s, tx| {
            tx.instant();
            s.select(index);
        });
        h.frame();
        shown.push(ms(started.elapsed()));
        h.until(picture_shown)?;
        preview.push(ms(started.elapsed()));
        h.until(full_shown)?;
        full.push(ms(started.elapsed()));
    }
    println!(
        "jump, cold: first frame (preview if ready, else empty): {}",
        spread(&shown)
    );
    println!("jump, cold: preview on screen: {}", spread(&preview));
    println!("jump, cold: full resolution on screen: {}", spread(&full));

    // 100%: the first zoomed frame uploads the full-size texture.
    let (mut zoom_in, mut pan) = (Vec::new(), Vec::new());
    for _ in 0..4 {
        h.key(Key::Right);
        h.frame();
        h.until(neighbours_ready)?;
        let started = Instant::now();
        h.key(Key::Text("z".into()));
        h.frame();
        zoom_in.push(ms(started.elapsed()));
        h.frame();
        let frames = h.run(30, |h, _| h.scroll(20.0));
        pan.extend(frames.cpu.iter().zip(&frames.gpu).map(|(c, g)| c + g));
        h.key(Key::Text("z".into()));
        h.frame();
    }
    println!("zoom to 100%: {}", spread(&zoom_in));
    println!("panning at 100%, per frame: {}", spread(&pan));
    println!(
        "\n## Memory in the loupe\n\n| when | RSS | peak RSS | thumbnails held | image atlas |\n|---|---|---|---|---|"
    );
    let held: usize =
        h.rt.state
            .loupe
            .values()
            .flat_map(|i| [i.slot.fit.size(), i.slot.full.size()])
            .map(|(w, ht)| w as usize * ht as usize * 4)
            .sum();
    h.memory_line("loupe open");
    println!(
        "\nloupe images held: {} ({:.0} MB of decoded pixels)",
        h.rt.state.loupe.len(),
        mb(held)
    );
    Ok(())
}

/// What decoding costs apart from Rune, on the first image.
fn decode_costs(options: &Options) -> Result<()> {
    let item = options.items()?.swap_remove(0);
    let time = |work: &mut dyn FnMut() -> Result<()>| -> Result<f64> {
        let mut all = Vec::new();
        for _ in 0..5 {
            let started = Instant::now();
            work()?;
            all.push(ms(started.elapsed()));
        }
        Ok(percentile(&all, 0.5))
    };
    println!("\n## Decode cost without Rune (median of 5, one thread, file already cached)\n");
    println!(
        "thumbnail: {:.1} ms",
        time(&mut || item.thumbnail().map(drop))?
    );
    println!(
        "loupe preview: {:.1} ms",
        time(&mut || item.preview().map(drop))?
    );
    println!("full image: {:.1} ms", time(&mut || item.full().map(drop))?);
    let full = item.full()?;
    println!(
        "screen-size copy of the full image ({}x{} to {SCREEN_EDGE}): {:.1} ms",
        full.width,
        full.height,
        time(&mut || {
            decode::downscale(&full, SCREEN_EDGE);
            Ok(())
        })?
    );
    // The alternative Rune offers: one texture with mipmaps.
    let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
    let pixels = Pixels::new();
    let mips = time(&mut || {
        pixels.set(0, 0, Vec::new());
        cache.rgba_into(&pixels, full.width, full.height, full.data.clone());
        while pixels.size() != (full.width, full.height) {
            sleep(Duration::from_micros(500));
        }
        Ok(())
    })?;
    println!("for comparison, mipmaps with Rune's `rgba_into`: {mips:.1} ms");
    Ok(())
}

fn report(name: &str, frames: &Frames) {
    let over = frames
        .cpu
        .iter()
        .zip(&frames.gpu)
        .filter(|(c, g)| *c + *g > ms(FRAME))
        .count();
    let blank = frames.blank.iter().sum::<f64>() / frames.blank.len() as f64;
    let stats = |v: &[f64]| {
        format!(
            "{:.1} | {:.1} | {:.1}",
            percentile(v, 0.5),
            percentile(v, 0.95),
            percentile(v, 1.0)
        )
    };
    println!(
        "| {name} | {} | {} | {over}/{} | {:.0}% |",
        stats(&frames.cpu),
        stats(&frames.gpu),
        frames.cpu.len(),
        blank * 100.0
    );
}

fn spread(values: &[f64]) -> String {
    format!(
        "median {:.0}, max {:.0}",
        percentile(values, 0.5),
        percentile(values, 1.0)
    )
}

fn percentile(values: &[f64], p: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn mb(bytes: usize) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// A memory figure from `/proc/self/status`, where there is one.
fn status_mb(field: &str) -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find_map(|l| l.strip_prefix(field))?;
            let kb: usize = line.split_whitespace().next()?.parse().ok()?;
            Some(format!("{} MB", kb / 1024))
        })
        .unwrap_or_else(|| "n/a".into())
}
