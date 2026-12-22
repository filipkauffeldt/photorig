use std::path::PathBuf;

use photorig_transfer::IfExists;
use rune::TextEdit;
use rune_kit::NumberFieldState;

use super::State;
use super::resize_choice::ResizeChoice;
use super::watermark_choice::WatermarkChoice;
use crate::send::{DEFAULT_SIZE_LIMIT_MEGABYTES, PairedFiles, SendOptions, Transmit};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DraftSlot {
    UploadDialog,
    PresetEditor,
}

impl State {
    pub(crate) fn send_draft_mut(&mut self, slot: DraftSlot) -> Option<&mut SendOptionsDraft> {
        match slot {
            DraftSlot::UploadDialog => self
                .overlay
                .upload_dialog_mut()
                .map(|dialog| &mut dialog.options),
            DraftSlot::PresetEditor => self.preset_draft_mut().map(|draft| &mut draft.options),
        }
    }
}

#[derive(Clone)]
pub(crate) struct SendOptionsDraft {
    pub(crate) if_exists: IfExists,
    pub(crate) transmit: Transmit,
    pub(crate) jpeg_quality: u8,
    pub(crate) limit_size: bool,
    pub(crate) size_limit: NumberFieldState,
    pub(crate) paired_files: PairedFiles,
    pub(crate) voice_memos: bool,
    pub(crate) apply_crop: bool,
    pub(crate) convert_to_srgb: bool,
    pub(crate) resize: ResizeChoice,
    pub(crate) watermark: WatermarkChoice,
    pub(crate) metadata_template: Option<PathBuf>,
    pub(crate) rename: TextEdit,
    pub(crate) next_sequence: NumberFieldState,
    pub(crate) save_copy: bool,
    pub(crate) save_copy_folder: TextEdit,
    pub(crate) upload_log_folder: Option<PathBuf>,
}

impl SendOptionsDraft {
    pub(crate) fn from_options(options: &SendOptions) -> Self {
        Self {
            if_exists: options.if_exists,
            transmit: options.transmit,
            jpeg_quality: options.jpeg_quality,
            limit_size: options.size_limit_megabytes.is_some(),
            size_limit: NumberFieldState::new(Some(
                options
                    .size_limit_megabytes
                    .unwrap_or(DEFAULT_SIZE_LIMIT_MEGABYTES),
            )),
            paired_files: options.paired_files,
            voice_memos: options.voice_memos,
            apply_crop: options.apply_crop,
            convert_to_srgb: options.convert_to_srgb,
            resize: ResizeChoice::remembered(options.resize_long_edge),
            watermark: WatermarkChoice::remembered(options.watermark.as_ref()),
            metadata_template: options.metadata_template.clone(),
            rename: TextEdit::new(&options.rename_template),
            next_sequence: NumberFieldState::new(Some(f64::from(options.next_sequence))),
            save_copy: options.save_copy,
            save_copy_folder: TextEdit::new(&options.save_copy_folder),
            upload_log_folder: options.upload_log_folder.clone(),
        }
    }

    pub(crate) fn to_options(&self) -> SendOptions {
        let defaults = SendOptions::default();
        SendOptions {
            if_exists: self.if_exists,
            transmit: self.transmit,
            jpeg_quality: self.jpeg_quality,
            size_limit_megabytes: self.size_limit_megabytes(),
            paired_files: self.paired_files,
            voice_memos: self.voice_memos,
            apply_crop: self.apply_crop,
            convert_to_srgb: self.convert_to_srgb,
            resize_long_edge: self.resize.pixels(),
            watermark: self.watermark.watermark(),
            metadata_template: self.metadata_template.clone(),
            rename_template: self.rename.text.trim().to_owned(),
            next_sequence: self.first_sequence_number(defaults.next_sequence),
            save_copy: self.save_copy,
            save_copy_folder: self.save_copy_folder.text.trim().to_owned(),
            upload_log_folder: self.upload_log_folder.clone(),
        }
    }

    pub(crate) fn set_quality(&mut self, quality: f32) {
        self.jpeg_quality = quality.round().clamp(0.0, 100.0) as u8;
    }

    pub(crate) fn clear_template(&mut self) {
        self.metadata_template = None;
    }

    pub(crate) fn clear_log_folder(&mut self) {
        self.upload_log_folder = None;
    }

    pub(crate) fn toggle_size_limit(&mut self) {
        self.limit_size = !self.limit_size;
        if self.limit_size && self.size_limit_megabytes().is_none() {
            self.size_limit
                .set_value(Some(DEFAULT_SIZE_LIMIT_MEGABYTES));
        }
    }

    pub(crate) fn size_limit_megabytes(&self) -> Option<f64> {
        let typed = self.size_limit.value().filter(|limit| *limit > 0.0)?;
        self.limit_size.then_some(typed)
    }

    pub(crate) fn names_with_a_sequence(&self) -> bool {
        self.rename.text.contains("{seq")
    }

    fn first_sequence_number(&self, fallback: u32) -> u32 {
        self.next_sequence
            .as_i64()
            .and_then(|typed| u32::try_from(typed).ok())
            .unwrap_or(fallback)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::send::{GridPosition, Watermark, WatermarkMark};

    #[test]
    fn an_untouched_draft_gives_back_the_options_it_came_from() {
        let options = SendOptions {
            if_exists: IfExists::RenameUniquely,
            transmit: Transmit::SavedAsJpeg,
            jpeg_quality: 72,
            size_limit_megabytes: Some(1.5),
            paired_files: PairedFiles::JpegOnly,
            voice_memos: true,
            apply_crop: false,
            convert_to_srgb: true,
            resize_long_edge: Some(1600),
            watermark: Some(Watermark {
                mark: WatermarkMark::Text {
                    text: "Alex Photo".into(),
                },
                position: GridPosition::Bottom,
                size_percent: 30,
                opacity_percent: 45,
            }),
            metadata_template: Some(PathBuf::from("/templates/web.toml")),
            rename_template: "{filenamebase}-{seq:3}".into(),
            next_sequence: 12,
            save_copy: true,
            save_copy_folder: "web".into(),
            upload_log_folder: Some(PathBuf::from("/logs")),
        };

        assert_eq!(
            SendOptionsDraft::from_options(&options).to_options(),
            options
        );
    }

    #[test]
    fn switching_the_size_limit_off_keeps_the_typed_number_but_limits_nothing() {
        let mut draft = SendOptionsDraft::from_options(&SendOptions::default());

        draft.toggle_size_limit();
        assert_eq!(
            draft.size_limit_megabytes(),
            Some(DEFAULT_SIZE_LIMIT_MEGABYTES)
        );

        draft.toggle_size_limit();
        assert_eq!(draft.size_limit_megabytes(), None);
        assert_eq!(draft.size_limit.value(), Some(DEFAULT_SIZE_LIMIT_MEGABYTES));
    }

    #[test]
    fn a_sequence_field_is_only_relevant_when_the_rename_uses_one() {
        let mut draft = SendOptionsDraft::from_options(&SendOptions::default());
        assert!(!draft.names_with_a_sequence());

        draft.rename = TextEdit::new("match-{seq:4}");
        assert!(draft.names_with_a_sequence());
    }
}
