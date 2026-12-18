use super::State;
use super::folder_list::ALL_FOLDERS;
use crate::library;
use crate::settings::NameKind;

const PLACEHOLDER_FILE_NAME: &str = "DSC_0001_2026-11-29.NEF";
const PLACEHOLDER_FOLDER_NAME: &str = "2026-11-29 Match day";

impl State {
    pub(crate) fn name_sample(&self, names: NameKind) -> String {
        match names {
            NameKind::File => self.file_name_sample(),
            NameKind::Folder => self.folder_name_sample(),
        }
    }

    fn file_name_sample(&self) -> String {
        match self.photos.record(self.browsing.cursor()) {
            Some(record) => library::file_name(&record.path),
            None => PLACEHOLDER_FILE_NAME.to_owned(),
        }
    }

    fn folder_name_sample(&self) -> String {
        match (self.folder.shows_all, self.folder.members.first()) {
            (true, _) => ALL_FOLDERS.to_owned(),
            (false, Some(first)) => library::file_name(first),
            (false, None) => PLACEHOLDER_FOLDER_NAME.to_owned(),
        }
    }
}
