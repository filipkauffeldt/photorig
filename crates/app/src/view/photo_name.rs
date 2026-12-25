use photorig_core::{ColorLabel, ImageRecord};

use crate::library::file_name;
use crate::state::{UploadMark, UploadMarks};

pub(super) fn photo_accessible_name(
    record: &ImageRecord,
    upload_marks: &UploadMarks,
    state: Option<&str>,
    is_cropped: bool,
) -> String {
    let mut parts = vec![file_name(&record.path)];
    if let Some(state) = state {
        parts.push(state.to_owned());
    }
    if record.rating.is_rejected() {
        parts.push("rejected".to_owned());
    } else if record.rating.stars() > 0 {
        parts.push(stars_in_words(record.rating.stars()));
    }
    if let Some(label) = record.label {
        parts.push(color_label_name(label).to_owned());
    }
    if record.tagged {
        parts.push("tagged".to_owned());
    }
    if let Some(mark) = upload_marks.mark_of(&record.path) {
        parts.push(
            match mark {
                UploadMark::Sending => "uploading",
                UploadMark::Waiting => "waiting to upload",
                UploadMark::Sent => "uploaded",
                UploadMark::Failed => "upload failed",
            }
            .to_owned(),
        );
    }
    if record.voice_memo.is_some() {
        parts.push("voice memo".to_owned());
    }
    if is_cropped {
        parts.push("cropped".to_owned());
    }
    parts.join(", ")
}

pub(super) fn stars_in_words(stars: u8) -> String {
    match stars {
        0 => "No rating".to_owned(),
        1 => "1 star".to_owned(),
        _ => format!("{stars} stars"),
    }
}

pub(super) fn color_label_name(label: ColorLabel) -> &'static str {
    match label {
        ColorLabel::Red => "red",
        ColorLabel::Yellow => "yellow",
        ColorLabel::Green => "green",
        ColorLabel::Blue => "blue",
        ColorLabel::Purple => "purple",
    }
}
