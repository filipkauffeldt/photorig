use std::thread::sleep;
use std::time::{Duration, Instant};

use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::report::{milliseconds, percentile, resident_memory};
use crate::app::{self, WINDOW};
use crate::error::AppError;
use crate::options::Options;
use crate::state::State;

pub(super) const FRAME: Duration = Duration::from_micros(16_667);
const LONGEST_WAIT: Duration = Duration::from_secs(60);

pub(super) struct FrameTime {
    pub(super) cpu: f64,
    pub(super) gpu: f64,
}

#[derive(Default)]
pub(super) struct Frames {
    pub(super) times: Vec<FrameTime>,
    pub(super) blank_shares: Vec<f64>,
}

pub(super) struct Startup {
    pub(super) memory_before_app: String,
    pub(super) to_first_frame: f64,
    pub(super) first_frame: FrameTime,
    pub(super) to_thumbnails: f64,
}

pub(super) struct Harness {
    pub(super) runtime: Runtime<State>,
    pub(super) gpu: Gpu,
    renderer: Renderer,
    target: Offscreen,
}

impl Harness {
    pub(super) fn start(options: &Options) -> Result<(Self, Startup), AppError> {
        let memory_before_app = resident_memory("VmRSS:");
        let started = Instant::now();
        let (mut harness, first_frame) = Self::open(options)?;
        let to_first_frame = milliseconds(started.elapsed());
        if harness.state().photos.records().is_empty() {
            return Err(AppError::NothingToBenchmark);
        }
        harness.render_frame()?;
        let to_thumbnails = harness.wait_until("first thumbnails", |state| {
            state.loader.thumbnails_outstanding() == 0
        })?;
        let startup = Startup {
            memory_before_app,
            to_first_frame,
            first_frame,
            to_thumbnails,
        };
        Ok((harness, startup))
    }

    pub(super) fn open(options: &Options) -> Result<(Self, FrameTime), AppError> {
        let scale = options.bench_scale;
        let gpu = Gpu::headless();
        let renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
        let target = Offscreen::new(
            &gpu.device,
            (WINDOW.0 * scale) as u32,
            (WINDOW.1 * scale) as u32,
        );
        let runtime = app::build(options)?.headless_runtime(WINDOW, Env::new(true, scale));
        let mut harness = Self {
            runtime,
            gpu,
            renderer,
            target,
        };
        let first_frame = harness.render_frame()?;
        Ok((harness, first_frame))
    }

    pub(super) fn state(&self) -> &State {
        &self.runtime.state
    }

    pub(super) fn render_frame(&mut self) -> Result<FrameTime, AppError> {
        self.render_sampled_frame(&mut Vec::new())
    }

    fn render_sampled_frame(&mut self, blank_shares: &mut Vec<f64>) -> Result<FrameTime, AppError> {
        let started = Instant::now();
        self.runtime.frame(FRAME.as_secs_f64());
        let cpu = milliseconds(started.elapsed());
        blank_shares.push(self.share_of_visible_cells_without_picture());
        let started = Instant::now();
        self.renderer.render_runtime_to_offscreen(
            &self.gpu.device,
            &self.gpu.queue,
            &self.target,
            &mut self.runtime,
        );
        self.gpu
            .device
            .poll(rune::wgpu::PollType::wait_indefinitely())
            .map_err(|error| AppError::GpuWait {
                reason: error.to_string(),
            })?;
        Ok(FrameTime {
            cpu,
            gpu: milliseconds(started.elapsed()),
        })
    }

    fn share_of_visible_cells_without_picture(&self) -> f64 {
        let state = self.state();
        let visible = state.browsing.grid().visible_positions().clone();
        let visible_count = visible.len().max(1);
        let blank = visible
            .filter_map(|position| state.browsing.order().grid().get(position).copied())
            .filter(|&index| !state.photos.placeholders().contains(index))
            .filter(|&index| {
                state
                    .thumbnails
                    .peek(index)
                    .is_none_or(|texture| texture.size() == (0, 0))
            })
            .count();
        blank as f64 / visible_count as f64
    }

    pub(super) fn run_paced(
        &mut self,
        frame_count: usize,
        mut input: impl FnMut(&mut Self, usize),
    ) -> Result<Frames, AppError> {
        let mut frames = Frames::default();
        for frame in 0..frame_count {
            let started = Instant::now();
            input(self, frame);
            let time = self.render_sampled_frame(&mut frames.blank_shares)?;
            frames.times.push(time);
            sleep(FRAME.saturating_sub(started.elapsed()));
        }
        Ok(frames)
    }

    // Does not draw while waiting: a software GPU would take the CPU from the decoders.
    pub(super) fn wait_until(
        &mut self,
        awaited: &'static str,
        done: impl Fn(&State) -> bool,
    ) -> Result<f64, AppError> {
        self.wait_at_most(LONGEST_WAIT, awaited, done)
    }

    pub(super) fn wait_at_most(
        &mut self,
        longest_wait: Duration,
        awaited: &'static str,
        done: impl Fn(&State) -> bool,
    ) -> Result<f64, AppError> {
        let started = Instant::now();
        while !done(self.state()) {
            if started.elapsed() > longest_wait {
                return Err(AppError::BenchmarkTimedOut { awaited });
            }
            sleep(Duration::from_millis(1));
            self.runtime.frame(0.001);
        }
        self.render_frame()?;
        Ok(milliseconds(started.elapsed()))
    }

    pub(super) fn median_idle_gpu_time(&mut self) -> Result<f64, AppError> {
        let frames = self.run_paced(20, |_, _| {})?;
        let gpu_times: Vec<f64> = frames.times.iter().map(|time| time.gpu).collect();
        Ok(percentile(&gpu_times, 0.5))
    }

    pub(super) fn press(&mut self, key: Key) {
        self.runtime.key(KeyEvent {
            key,
            mods: Mods::default(),
        });
    }

    pub(super) fn scroll_grid(&mut self, points_down: f32) {
        self.runtime
            .wheel_xy(WINDOW.0 / 2.0, WINDOW.1 / 2.0, 0.0, -points_down);
    }

    pub(super) fn jump_to(&mut self, index: usize) {
        self.runtime.update(move |state, transaction| {
            transaction.instant();
            state.select(index);
            state.reveal_cursor_in_grid(transaction);
        });
    }
}
