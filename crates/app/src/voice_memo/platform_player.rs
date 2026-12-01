use std::path::Path;

use rune::{Player, PlayerState};

use super::{PlaybackError, Reports, Speaker};

pub(super) struct Playback {
    player: Player,
}

impl Playback {
    pub(super) fn start(
        memo: &Path,
        speaker: Speaker,
        reports: Reports,
    ) -> Result<Self, PlaybackError> {
        let player = Player::audio(memo);
        player.set_muted(speaker == Speaker::Silent);
        player.set_waker(std::sync::Arc::new(move || reports.wake()));
        player.play();
        Ok(Self { player })
    }

    pub(super) fn is_finished(&self) -> bool {
        matches!(
            self.player.state(),
            PlayerState::Ended | PlayerState::Failed(_)
        )
    }

    pub(super) fn stop(self) {
        self.player.pause();
    }
}
