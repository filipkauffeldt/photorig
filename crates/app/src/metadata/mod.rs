mod background_open;
#[cfg(test)]
mod background_open_tests;
mod background_read;
mod caption_start;
mod code_sheet;
mod code_tables;
mod context;
mod edited_photos;
mod editor;
mod expansion;
mod field;
mod find_text;
mod groups;
mod halves;
mod history;
mod in_camera_rating;
mod keywords;
mod known_words;
#[cfg(test)]
mod pair_tests;
mod photo_scan;
#[cfg(test)]
mod save_tests;
mod store;
mod summary;
mod unsaved;

pub(crate) use background_open::{OpenWanted, OpeningSeveral};
#[cfg(test)]
pub(crate) use background_read::ReadMetadata;
pub(crate) use caption_start::{CaptionPreview, CaptionStartRule, CaptionStartRules, RuleKind};
pub(crate) use code_sheet::{
    CodeLine, CodeRow, CodeSection, SectionKind, ShownCodes, hot_code_rows,
};
pub(crate) use code_tables::{CodeFile, CodeTables};
pub(crate) use context::{expansion_context, metadata_after_template};
pub(crate) use edited_photos::{
    EditedPhotos, MarkEdit, Marks, MetadataError, TemplatedWrite, Written,
};
pub(crate) use editor::FieldEditor;
pub(crate) use field::comma_separated;
pub(crate) use field::{
    Field, field_label, field_slug, field_text, full_field_label, is_multiline,
    set_field_from_text, shown_value, urgency_box,
};
pub(crate) use find_text::{
    Excerpt, FindIn, Needle, Occurrence, excerpt_around, field_rank, item_text, occurrences_in,
    ranges_ignoring_case, replacing_every_match, replacing_one,
};
pub(crate) use groups::{ALWAYS_SHOWN, FoldedGroup};
pub(crate) use halves::{HalvesRead, JoinReader};
pub(crate) use history::{KEPT_UNDO_STEPS, NextStep, OutsideStep, Step, StepId};
pub(crate) use in_camera_rating::in_camera_rating_for_a_new_sidecar;
pub(crate) use keywords::{add_keyword, count_keywords, suggest_keywords};
pub(crate) use photo_scan::{PhotoScan, ReadPhoto, ScannedPhoto, scan_sidecar};
#[cfg(test)]
pub(crate) use store::MetadataStore;
pub(crate) use store::{MemoryStore, SaveFence, TurnedFile};
#[cfg(test)]
pub(crate) use store::{SaveWave, SidecarStore};
pub(crate) use summary::{Shared, shared, shared_keywords};
pub(crate) use unsaved::{SaveCheck, UnsavedChanges, one_file_per_photo};
