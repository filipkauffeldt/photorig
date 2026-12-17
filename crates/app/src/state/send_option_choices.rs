use std::path::PathBuf;

use rune::Tx;

use super::send_options_draft::{DraftSlot, SendOptionsDraft};
use super::{DialogPlace, State, titled};

impl State {
    pub(crate) fn choose_send_template(&mut self, slot: DraftSlot, transaction: &mut Tx) {
        self.ask_for_file(
            DialogPlace::SetupFiles,
            titled("Template"),
            transaction,
            move |state, path, _| {
                if let Some(draft) = state.send_draft_mut(slot) {
                    draft.metadata_template = Some(path);
                }
            },
        );
    }

    pub(crate) fn choose_watermark_logo(&mut self, slot: DraftSlot, transaction: &mut Tx) {
        self.ask_for_file(
            DialogPlace::SetupFiles,
            titled("Logo").filter("PNG", &["png"]),
            transaction,
            move |state, path, _| {
                if let Some(draft) = state.send_draft_mut(slot) {
                    draft.watermark.logo = Some(path);
                }
            },
        );
    }

    pub(crate) fn choose_send_copy_folder(&mut self, slot: DraftSlot, transaction: &mut Tx) {
        self.choose_send_folder("Copy folder", slot, transaction, |draft, folder| {
            draft.save_copy_folder = rune::TextEdit::new(folder.display().to_string());
        });
    }

    pub(crate) fn choose_send_log_folder(&mut self, slot: DraftSlot, transaction: &mut Tx) {
        self.choose_send_folder("Log folder", slot, transaction, |draft, folder| {
            draft.upload_log_folder = Some(folder);
        });
    }

    fn choose_send_folder(
        &mut self,
        title: &str,
        slot: DraftSlot,
        transaction: &mut Tx,
        apply: fn(&mut SendOptionsDraft, PathBuf),
    ) {
        self.ask_for_folder(
            DialogPlace::Folders,
            title,
            transaction,
            move |state, folder, _| {
                if let Some(draft) = state.send_draft_mut(slot) {
                    apply(draft, folder);
                }
            },
        );
    }
}
