use std::path::PathBuf;

use rune::TextEdit;

use crate::send::{
    DEFAULT_OPACITY_PERCENT, DEFAULT_SIZE_PERCENT, GridPosition, Watermark, WatermarkMark,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MarkKind {
    Logo,
    Text,
}

#[derive(Clone)]
pub(crate) struct WatermarkChoice {
    pub(crate) enabled: bool,
    pub(crate) kind: MarkKind,
    pub(crate) logo: Option<PathBuf>,
    pub(crate) text: TextEdit,
    pub(crate) position: GridPosition,
    pub(crate) size_percent: u8,
    pub(crate) opacity_percent: u8,
}

impl WatermarkChoice {
    pub(crate) fn off() -> Self {
        Self {
            enabled: false,
            kind: MarkKind::Logo,
            logo: None,
            text: TextEdit::new(""),
            position: GridPosition::default(),
            size_percent: DEFAULT_SIZE_PERCENT,
            opacity_percent: DEFAULT_OPACITY_PERCENT,
        }
    }

    pub(crate) fn remembered(saved: Option<&Watermark>) -> Self {
        let Some(saved) = saved else {
            return Self::off();
        };
        let (kind, logo, text) = match &saved.mark {
            WatermarkMark::Logo { file } => (MarkKind::Logo, Some(file.clone()), String::new()),
            WatermarkMark::Text { text } => (MarkKind::Text, None, text.clone()),
        };
        Self {
            enabled: true,
            kind,
            logo,
            text: TextEdit::new(&text),
            position: saved.position,
            size_percent: saved.size_percent,
            opacity_percent: saved.opacity_percent,
        }
    }

    pub(crate) fn toggle(&mut self) {
        self.enabled = !self.enabled;
    }

    pub(crate) fn watermark(&self) -> Option<Watermark> {
        let mark = self.chosen_mark().filter(|_| self.enabled)?;
        Some(Watermark {
            mark,
            position: self.position,
            size_percent: self.size_percent,
            opacity_percent: self.opacity_percent,
        })
    }

    pub(crate) fn set_size(&mut self, percent: f32) {
        self.size_percent = percent_in_range(percent);
    }

    pub(crate) fn set_opacity(&mut self, percent: f32) {
        self.opacity_percent = percent_in_range(percent);
    }

    fn chosen_mark(&self) -> Option<WatermarkMark> {
        match self.kind {
            MarkKind::Logo => self.logo.clone().map(|file| WatermarkMark::Logo { file }),
            MarkKind::Text => {
                let text = self.text.text.trim();
                (!text.is_empty()).then(|| WatermarkMark::Text {
                    text: text.to_owned(),
                })
            }
        }
    }
}

fn percent_in_range(percent: f32) -> u8 {
    percent.round().clamp(1.0, 100.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn logo_watermark() -> Watermark {
        Watermark {
            mark: WatermarkMark::Logo {
                file: PathBuf::from("/logos/agency.png"),
            },
            position: GridPosition::TopLeft,
            size_percent: 35,
            opacity_percent: 80,
        }
    }

    #[test]
    fn a_new_choice_marks_nothing() {
        assert_eq!(WatermarkChoice::off().watermark(), None);
    }

    #[test]
    fn a_remembered_watermark_comes_back_unchanged() {
        let saved = logo_watermark();

        assert_eq!(
            WatermarkChoice::remembered(Some(&saved)).watermark(),
            Some(saved)
        );
    }

    #[test]
    fn switching_it_off_keeps_the_settings_but_marks_nothing() {
        let saved = logo_watermark();
        let mut choice = WatermarkChoice::remembered(Some(&saved));

        choice.toggle();
        assert_eq!(choice.watermark(), None);
        choice.toggle();

        assert_eq!(choice.watermark(), Some(saved));
    }

    #[test]
    fn nothing_is_drawn_until_a_logo_or_some_text_is_chosen() {
        let mut choice = WatermarkChoice::off();
        choice.toggle();
        assert_eq!(choice.watermark(), None);

        choice.kind = MarkKind::Text;
        choice.text = TextEdit::new("  Alex Photo ");

        assert_eq!(
            choice.watermark().map(|watermark| watermark.mark),
            Some(WatermarkMark::Text {
                text: "Alex Photo".into()
            })
        );
    }

    #[test]
    fn size_and_opacity_stay_between_one_and_a_hundred_percent() {
        let mut choice = WatermarkChoice::off();

        choice.set_size(0.0);
        choice.set_opacity(250.0);

        assert_eq!((choice.size_percent, choice.opacity_percent), (1, 100));
    }
}
