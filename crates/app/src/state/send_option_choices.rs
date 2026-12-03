use std::path::PathBuf;

use rune::{FileDialogOptions, Tx};

use super::State;
use super::send_options_draft::{DraftSlot, SendOptionsDraft};

impl State {
    pub(crate) fn choose_send_template(&mut self, slot: DraftSlot, transaction: &mut Tx) {
        let options = FileDialogOptions {
            title: "Template".into(),
            ..FileDialogOptions::default()
        };
        transaction.open_file(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(path)) => state.send_draft_mut(slot).metadata_template = Some(path),
                Ok(None) => {}
                Err(error) => state.report_problem("File dialog failed", &error),
            }
        });
    }

    pub(crate) fn choose_watermark_logo(&mut self, slot: DraftSlot, transaction: &mut Tx) {
        let options = FileDialogOptions {
            title: "Logo".into(),
            ..FileDialogOptions::default()
        }
        .filter("PNG", &["png"]);
        transaction.open_file(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(path)) => state.send_draft_mut(slot).watermark.logo = Some(path),
                Ok(None) => {}
                Err(error) => state.report_problem("File dialog failed", &error),
            }
        });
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
        let options = FileDialogOptions {
            title: title.into(),
            ..FileDialogOptions::default()
        };
        transaction.open_folder(options, move |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(Some(folder)) => apply(state.send_draft_mut(slot), folder),
                Ok(None) => {}
                Err(error) => state.report_problem("Folder dialog failed", &error),
            }
        });
    }
}
