use std::path::PathBuf;

use super::State;

impl State {
    pub(crate) fn voice_memo_of_focused_photo(&self) -> Option<PathBuf> {
        self.photos
            .records
            .get(self.focused_index()?)?
            .voice_memo
            .clone()
    }

    pub(crate) fn play_voice_memo(&mut self) -> bool {
        let Some(memo) = self.voice_memo_of_focused_photo() else {
            return false;
        };
        self.voice_memos.play_or_stop(&memo);
        true
    }

    pub(crate) fn report_playback_failures(&mut self) -> bool {
        let failures = self.voice_memos.take_failures();
        let failed = !failures.is_empty();
        for failure in failures {
            self.report_problem("Cannot play memo", &failure);
        }
        failed
    }
}
