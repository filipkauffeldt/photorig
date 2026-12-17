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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};
    use std::time::{Duration, Instant};

    use tempfile::TempDir;

    use super::super::VoiceMemos;
    use super::super::wav::WavError;
    use super::super::wav::tests::wav_of;
    use super::*;

    const DEADLINE: Duration = Duration::from_secs(10);
    const ONE_SAMPLE: usize = 2;
    const TENTH_OF_A_SECOND: usize = 800 * ONE_SAMPLE;
    const ONE_MINUTE: usize = 600 * TENTH_OF_A_SECOND;

    fn memo_file(bytes: &[u8]) -> (TempDir, PathBuf) {
        let folder = tempfile::tempdir().unwrap();
        let memo = folder.path().join("memo.WAV");
        std::fs::write(&memo, bytes).unwrap();
        (folder, memo)
    }

    fn silent_voice_memos() -> (VoiceMemos, Receiver<()>) {
        let (sender, wakes) = mpsc::channel();
        let voice_memos = VoiceMemos {
            speaker: Speaker::Silent,
            ..VoiceMemos::default()
        };
        voice_memos.wake_through(Arc::new(move || {
            sender.send(()).ok();
        }));
        (voice_memos, wakes)
    }

    fn wait_for_a_wake_that_finds_it_over(
        voice_memos: &VoiceMemos,
        memo: &Path,
        wakes: &Receiver<()>,
    ) {
        while voice_memos.is_playing(memo) {
            wakes
                .recv_timeout(DEADLINE)
                .expect("the app is woken when a memo ends");
        }
    }

    fn silent_player(memo: &Path, voice_memos: &VoiceMemos) -> AudioClipPlayer {
        open_player(memo, Speaker::Silent, voice_memos.reports.clone()).unwrap()
    }

    fn playback_still_opening() -> (Playback, Arc<Mutex<PlaybackState>>) {
        let state = Arc::new(Mutex::new(PlaybackState::Opening));
        let playback = Playback {
            state: state.clone(),
        };
        (playback, state)
    }

    #[test]
    fn a_memo_plays_until_its_end_and_then_wakes_the_app() {
        let (_folder, memo) = memo_file(&wav_of(16, &[0; TENTH_OF_A_SECOND]));
        let (mut voice_memos, wakes) = silent_voice_memos();
        let started = Instant::now();

        voice_memos.play_or_stop(&memo);

        assert!(voice_memos.is_playing(&memo));
        wait_for_a_wake_that_finds_it_over(&voice_memos, &memo, &wakes);
        assert!(started.elapsed() >= Duration::from_millis(50));
        assert!(voice_memos.take_failures().is_empty());
    }

    #[test]
    fn stopping_a_memo_early_silences_it() {
        let (_folder, memo) = memo_file(&wav_of(16, &vec![0; ONE_MINUTE]));
        let (voice_memos, _wakes) = silent_voice_memos();
        let player = silent_player(&memo, &voice_memos);
        let (playback, state) = playback_still_opening();
        play_unless_stopped(player.clone(), &state);
        assert!(player.is_playing());

        playback.stop();

        assert!(!player.is_playing());
    }

    #[test]
    fn a_memo_stopped_while_opening_never_plays() {
        let (_folder, memo) = memo_file(&wav_of(16, &vec![0; ONE_MINUTE]));
        let (voice_memos, _wakes) = silent_voice_memos();
        let player = silent_player(&memo, &voice_memos);
        let (playback, state) = playback_still_opening();

        playback.stop();
        play_unless_stopped(player.clone(), &state);

        assert!(!player.is_playing());
    }

    #[test]
    fn a_memo_stopped_while_opening_reports_no_failure() {
        let (voice_memos, _wakes) = silent_voice_memos();
        let (playback, state) = playback_still_opening();

        playback.stop();
        report_unless_stopped(
            PlaybackError::Format(WavError::NotAWavFile),
            &state,
            &voice_memos.reports,
        );

        assert!(voice_memos.take_failures().is_empty());
    }

    #[test]
    fn a_truncated_stereo_recording_plays_what_is_whole() {
        const CHANNEL_COUNT_AT: usize = 22;
        let mut stereo = wav_of(16, &[0; TENTH_OF_A_SECOND]);
        stereo[CHANNEL_COUNT_AT] = 2;
        stereo.truncate(stereo.len() - ONE_SAMPLE);
        let (_folder, memo) = memo_file(&stereo);
        let (mut voice_memos, wakes) = silent_voice_memos();

        voice_memos.play_or_stop(&memo);

        wait_for_a_wake_that_finds_it_over(&voice_memos, &memo, &wakes);
        assert!(voice_memos.take_failures().is_empty());
    }

    #[test]
    fn an_unreadable_memo_is_reported_and_not_left_playing() {
        let (_folder, memo) = memo_file(b"memo");
        let (mut voice_memos, wakes) = silent_voice_memos();

        voice_memos.play_or_stop(&memo);

        wait_for_a_wake_that_finds_it_over(&voice_memos, &memo, &wakes);
        assert!(matches!(
            voice_memos.take_failures().as_slice(),
            [PlaybackError::Format(WavError::NotAWavFile)]
        ));
    }
}
