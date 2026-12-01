use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use rune::{AudioOutput, AudioOutputSpec, AudioOutputState};
use rune::{AudioPushError, SampleFormat};

use super::wav::{PcmClip, parse_wav};
use super::{PlaybackError, Reports, Speaker};

const FEED_INTERVAL: Duration = Duration::from_millis(20);

pub(super) struct Playback {
    stop_requested: Arc<AtomicBool>,
    feeder: JoinHandle<()>,
}

impl Playback {
    pub(super) fn start(
        memo: &Path,
        speaker: Speaker,
        reports: Reports,
    ) -> Result<Self, PlaybackError> {
        let stop_requested = Arc::new(AtomicBool::new(false));
        let stopping = stop_requested.clone();
        let memo = memo.to_owned();
        let feeder = thread::Builder::new()
            .name("voice-memo".into())
            .spawn(move || match play_to_the_end(&memo, speaker, &stopping) {
                Ok(()) => reports.wake(),
                Err(error) => reports.fail(error),
            })
            .map_err(PlaybackError::SpawnThread)?;
        Ok(Self {
            stop_requested,
            feeder,
        })
    }

    pub(super) fn is_finished(&self) -> bool {
        self.feeder.is_finished()
    }

    pub(super) fn stop(self) {
        self.stop_requested.store(true, Ordering::Relaxed);
    }
}

fn play_to_the_end(
    memo: &Path,
    speaker: Speaker,
    stop_requested: &AtomicBool,
) -> Result<(), PlaybackError> {
    let bytes = std::fs::read(memo).map_err(|source| PlaybackError::Read {
        path: memo.to_owned(),
        source,
    })?;
    let clip = parse_wav(&bytes)?;
    let output = open_output(&clip, speaker)?;
    output.play();
    feed(&output, &clip, stop_requested);
    output.finish();
    wait_until_heard(&output, stop_requested);
    Ok(())
}

fn open_output(clip: &PcmClip, speaker: Speaker) -> Result<AudioOutput, PlaybackError> {
    let spec = AudioOutputSpec::new(SampleFormat::I16, clip.sample_rate, clip.channels)
        .app_name("Culling Experiment")
        .stream_name("Voice memo");
    let output = match speaker {
        Speaker::Device => AudioOutput::open(spec)?,
        Speaker::Silent => AudioOutput::open_silent(spec)?,
    };
    Ok(output)
}

fn feed(output: &AudioOutput, clip: &PcmClip, stop_requested: &AtomicBool) {
    let channels = usize::from(clip.channels);
    let mut unsent = &clip.samples[..clip.samples.len() / channels * channels];
    while !unsent.is_empty() && !stop_requested.load(Ordering::Relaxed) {
        match output.push_i16(unsent) {
            Ok(frames) => unsent = &unsent[(frames * channels).min(unsent.len())..],
            Err(AudioPushError::Full) => thread::sleep(FEED_INTERVAL),
            Err(_) => return,
        }
    }
}

fn wait_until_heard(output: &AudioOutput, stop_requested: &AtomicBool) {
    while matches!(
        output.state(),
        AudioOutputState::Playing | AudioOutputState::Draining
    ) && !stop_requested.load(Ordering::Relaxed)
    {
        thread::sleep(FEED_INTERVAL);
    }
}
