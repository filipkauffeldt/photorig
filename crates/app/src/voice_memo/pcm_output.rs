use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use rune::{AudioClip, AudioClipPlayer, AudioOutputSpec, AudioOutputState, SampleFormat};

use super::wav::{PcmClip, parse_wav};
use super::{PlaybackError, Reports, Speaker};

enum PlaybackState {
    Opening,
    Playing(AudioClipPlayer),
    Stopped,
}

pub(super) struct Playback {
    state: Arc<Mutex<PlaybackState>>,
}

impl Playback {
    pub(super) fn start(
        memo: &Path,
        speaker: Speaker,
        reports: Reports,
    ) -> Result<Self, PlaybackError> {
        let state = Arc::new(Mutex::new(PlaybackState::Opening));
        let state_after_opening = state.clone();
        let memo = memo.to_owned();
        // Rune blocks the thread that opens an output until the sound server answers, up to 3 s.
        thread::Builder::new()
            .name("voice-memo".into())
            .spawn(move || match open_player(&memo, speaker, reports.clone()) {
                Ok(player) => play_unless_stopped(player, &state_after_opening),
                Err(error) => report_unless_stopped(error, &state_after_opening, &reports),
            })
            .map_err(PlaybackError::SpawnThread)?;
        Ok(Self { state })
    }

    pub(super) fn is_finished(&self) -> bool {
        match &*lock_state(&self.state) {
            PlaybackState::Opening => false,
            PlaybackState::Playing(player) => has_come_to_an_end(player),
            PlaybackState::Stopped => true,
        }
    }

    pub(super) fn stop(self) {
        let previous = std::mem::replace(&mut *lock_state(&self.state), PlaybackState::Stopped);
        if let PlaybackState::Playing(player) = previous {
            player.stop();
        }
    }
}

fn lock_state(state: &Mutex<PlaybackState>) -> MutexGuard<'_, PlaybackState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

fn open_player(
    memo: &Path,
    speaker: Speaker,
    reports: Reports,
) -> Result<AudioClipPlayer, PlaybackError> {
    let bytes = std::fs::read(memo).map_err(|source| PlaybackError::Read {
        path: memo.to_owned(),
        source,
    })?;
    let clip = to_audio_clip(&parse_wav(&bytes)?)?;
    let spec = AudioOutputSpec::new(SampleFormat::F32, clip.sample_rate(), clip.channels())
        .app_name("PhotoRig")
        .stream_name("Voice memo")
        .waker(Arc::new(move || reports.wake()));
    let player = match speaker {
        Speaker::Device => AudioClipPlayer::open_with_spec(clip, spec)?,
        Speaker::Silent => AudioClipPlayer::open_silent_with_spec(clip, spec)?,
    };
    Ok(player)
}

fn to_audio_clip(clip: &PcmClip) -> Result<AudioClip, PlaybackError> {
    let channels = usize::from(clip.channels).max(1);
    let whole_frames = &clip.samples[..clip.samples.len() / channels * channels];
    let audio_clip = AudioClip::from_pcm_i16(clip.sample_rate, clip.channels, whole_frames)?;
    Ok(audio_clip)
}

fn play_unless_stopped(player: AudioClipPlayer, state: &Mutex<PlaybackState>) {
    let mut state = lock_state(state);
    if matches!(*state, PlaybackState::Opening) {
        player.play();
        *state = PlaybackState::Playing(player);
    }
}

fn report_unless_stopped(error: PlaybackError, state: &Mutex<PlaybackState>, reports: &Reports) {
    let mut state = lock_state(state);
    if matches!(*state, PlaybackState::Opening) {
        *state = PlaybackState::Stopped;
        reports.fail(error);
    }
}

fn has_come_to_an_end(player: &AudioClipPlayer) -> bool {
    matches!(
        player.state(),
        AudioOutputState::Ended | AudioOutputState::DeviceLost(_)
    )
}
