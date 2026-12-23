use rune::El;

use super::file_ops::{Confirmation, confirmation_sheet};
use crate::state::FolderList;

pub(super) fn close_all_dialog(folder_list: &FolderList) -> El {
    let subject = match folder_list.listed_folder_count() {
        1 => "1 folder".to_owned(),
        count => format!("{count} folders"),
    };
    confirmation_sheet(Confirmation {
        sheet_key: "close-all-sheet",
        title: "Close all",
        close_key: "close-close-all",
        subject,
        cancel_key: "cancel-close-all",
        confirm_label: "Close all",
        confirm_key: "confirm-close-all",
        confirm: |state, transaction| state.close_all_folders(transaction),
        cancel_is_default: false,
    })
}
