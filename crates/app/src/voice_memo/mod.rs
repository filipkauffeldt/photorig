#[cfg(target_os = "linux")]
mod pcm_output;
#[cfg(not(target_os = "linux"))]
mod platform_player;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};

use rune::Waker;

#[cfg(target_os = "linux")]
use pcm_output as backend;
#[cfg(not(target_os = "linux"))]
use platform_player as backend;

#[derive(Debug, thiserror::Error)]
pub(crate) enum PlaybackError {
    #[cfg(target_os = "linux")]
    #[error("cannot read {}", photorig_core::path::display_path(path))]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[cfg(target_os = "linux")]
    #[error(transparent)]
    Clip(#[from] rune::AudioClipError),
    #[cfg(target_os = "linux")]
    #[error(transparent)]
    Output(#[from] rune::AudioOutputError),
    #[cfg(target_os = "linux")]
    #[error("cannot start a worker thread")]
    SpawnThread(#[source] std::io::Error),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Speaker {
    #[default]
    Device,
    Silent,
}

#[derive(Clone)]
pub(crate) struct Reports {
    failures: Sender<PlaybackError>,
    waker: Arc<OnceLock<Waker>>,
}

impl Reports {
    pub(crate) fn fail(&self, error: PlaybackError) {
        self.failures.send(error).ok();
        self.wake();
    }

    pub(crate) fn wake(&self) {
        if let Some(wake) = self.waker.get() {
            wake();
        }
    }
}

pub(crate) struct VoiceMemos {
    pub(crate) speaker: Speaker,
    playing: Option<(PathBuf, backend::Playback)>,
    reports: Reports,
    failures: Receiver<PlaybackError>,
}

impl Default for VoiceMemos {
    fn default() -> Self {
        let (sender, failures) = mpsc::channel();
        Self {
            speaker: Speaker::default(),
            playing: None,
            reports: Reports {
                failures: sender,
                waker: Arc::default(),
            },
            failures,
        }
    }
}

impl VoiceMemos {
    pub(crate) fn wake_through(&self, waker: Waker) {
        self.reports.waker.set(waker).ok();
    }

    pub(crate) fn is_playing(&self, memo: &Path) -> bool {
        self.playing
            .as_ref()
            .is_some_and(|(playing, playback)| playing == memo && !playback.is_finished())
    }

    pub(crate) fn play_or_stop(&mut self, memo: &Path) {
        let was_playing_this_one = self.is_playing(memo);
        self.stop();
        if was_playing_this_one {
            return;
        }
        match backend::Playback::start(memo, self.speaker, self.reports.clone()) {
            Ok(playback) => self.playing = Some((memo.to_owned(), playback)),
            Err(error) => self.reports.fail(error),
        }
    }

    pub(crate) fn stop(&mut self) {
        if let Some((_, playback)) = self.playing.take() {
            playback.stop();
        }
    }

    pub(crate) fn take_failures(&self) -> Vec<PlaybackError> {
        self.failures.try_iter().collect()
    }
}

#[cfg(test)]
pub(crate) fn wav_of(bits: u16, data: &[u8]) -> Vec<u8> {
    const PCM: u16 = 1;
    let mut wav = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
    wav.extend(PCM.to_le_bytes());
    wav.extend(1_u16.to_le_bytes());
    wav.extend(8_000_u32.to_le_bytes());
    wav.extend((8_000 * u32::from(bits) / 8).to_le_bytes());
    wav.extend((bits / 8).to_le_bytes());
    wav.extend(bits.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    let riff_size = (wav.len() - 8) as u32;
    wav[4..8].copy_from_slice(&riff_size.to_le_bytes());
    wav
}
