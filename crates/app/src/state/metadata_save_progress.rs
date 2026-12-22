use rune::{Tx, WakeKey};

use super::{BatchJobHandle, JobProgress, State};
use crate::metadata::SaveWave;

const SAVING_METADATA_LABEL: &str = "Saving metadata";
const SECONDS_BEFORE_SAVES_SHOW: f64 = 0.25;
const SAVES_BECOME_SLOW: WakeKey = WakeKey::new(1);

#[derive(Default)]
pub(crate) struct SavingMetadata {
    wave_first_seen_at: Option<f64>,
    shown: Option<ShownSaves>,
}

struct ShownSaves {
    job: BatchJobHandle,
    reported: SaveWave,
}

impl ShownSaves {
    fn report(&mut self, wave: SaveWave) {
        if wave == self.reported {
            return;
        }
        if wave.total != self.reported.total {
            self.job.resize(wave.total);
        }
        self.job.advance(wave.done, None);
        self.reported = wave;
    }
}

impl State {
    pub(crate) fn show_metadata_saves_when_slow(&mut self, now: f64, transaction: &mut Tx) -> bool {
        match self.metadata.save_wave() {
            Some(wave) => self.follow_the_save_wave(wave, now, transaction),
            None => {
                self.saving_metadata
                    .stop_following_the_save_wave(transaction);
                false
            }
        }
    }

    fn follow_the_save_wave(&mut self, wave: SaveWave, now: f64, transaction: &mut Tx) -> bool {
        let first_seen_at = *self.saving_metadata.wave_first_seen_at.get_or_insert(now);
        let slow_from = first_seen_at + SECONDS_BEFORE_SAVES_SHOW;
        if let Some(shown) = &mut self.saving_metadata.shown {
            shown.report(wave);
            return false;
        }
        if now < slow_from {
            transaction.wake_at_key(SAVES_BECOME_SLOW, slow_from);
            return false;
        }
        self.show_the_save_wave(wave);
        true
    }

    fn show_the_save_wave(&mut self, wave: SaveWave) {
        let progress = JobProgress::Determinate {
            done: wave.done,
            total: wave.total,
        };
        let job = self
            .batch_jobs
            .start(SAVING_METADATA_LABEL, progress, false);
        self.saving_metadata.shown = Some(ShownSaves {
            job,
            reported: wave,
        });
    }
}

impl SavingMetadata {
    fn stop_following_the_save_wave(&mut self, transaction: &mut Tx) {
        if self.wave_first_seen_at.is_none() {
            return;
        }
        transaction.cancel_wake(SAVES_BECOME_SLOW);
        *self = SavingMetadata::default();
    }
}
