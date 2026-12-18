use std::path::PathBuf;

use super::{Browsing, Photos, State};

pub(crate) fn voice_memo_of_focused_photo(photos: &Photos, browsing: &Browsing) -> Option<PathBuf> {
    photos.record(browsing.focused_index()?)?.voice_memo.clone()
}

impl State {
    pub(crate) fn voice_memo_of_focused_photo(&self) -> Option<PathBuf> {
        voice_memo_of_focused_photo(&self.photos, &self.browsing)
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
            self.notices.report_problem("Cannot play memo", &failure);
        }
        failed
    }
}
