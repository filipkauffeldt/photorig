mod camera_folders;
mod capture;
mod card;
mod card_job;
mod card_reader;
mod card_slots;
mod claim;
mod copy;
mod delete_pending;
mod destination;
mod detect;
mod error;
mod filters;
mod first_file;
mod folder_watch;
mod free_space;
#[cfg_attr(not(test), expect(dead_code))]
mod identity;
mod ledger;
mod left_on_card;
mod listing;
mod metadata;
mod name_probe;
mod naming;
mod no_replace_rename;
mod overlap;
mod presence;
mod rating;
mod read_back;
mod session;
mod source;
mod stream;
mod survey;
#[cfg(any(windows, test))]
mod verbatim_path;
mod video;
mod whole_file;

pub use card::Card;
pub use card_job::{CardOutcome, CardSummary};
pub use detect::{CardWatcher, VolumeFacts, detect_cards, volume_facts_at, watch_cards};
pub use error::IngestError;
pub use filters::{
    CardFileCount, FileTypes, IngestFilters, LockFilter, ShotKind, count_files_on_card,
};
pub use first_file::FirstFile;
pub use folder_watch::{
    FileBatch, FolderEvent, FolderPoll, FolderWatcher, WatchPace, watch_folder,
};
pub use free_space::available_space_for;
pub use ledger::default_ledger_path;
pub use left_on_card::{MediaLeftOnCard, media_left_on_card};
pub use metadata::{FileForMetadata, MetadataOutput, MetadataWriter};
pub use naming::{Layout, NameCodes, NamedFile, TemplateError};
pub use no_replace_rename::rename_without_replacing;
pub use overlap::folders_overlap;
pub use presence::Standing;
pub use session::{IngestPlan, IngestSession, MAX_CONCURRENT_CARDS, RejectedCard};
pub use survey::{
    CardSurvey, CopySelection, IngestHistory, SurveyedFile, SurveyedShot, survey_card,
};
