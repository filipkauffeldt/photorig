use std::path::Path;

use chrono::{DateTime, Local, NaiveDateTime};
use cull_core::{ImageRecord, MetadataFields};
use cull_meta::ExpansionContext;

pub(crate) fn expansion_context(record: &ImageRecord, fields: &MetadataFields) -> ExpansionContext {
    let path = record.path.as_path();
    let text =
        |part: Option<&std::ffi::OsStr>| part.map(|part| part.to_string_lossy().into_owned());
    ExpansionContext {
        file_path: Some(path.display().to_string()),
        photo_folder: path.parent().and_then(|folder| text(folder.file_name())),
        file_name: text(path.file_name()),
        file_name_base: text(path.file_stem()),
        capture_time: record.capture_time.map(iso_8601),
        file_modified_time: modification_time(path).map(iso_8601),
        now: Some(Local::now().naive_local()),
        camera_make: None,
        camera_model: record.camera.model.clone(),
        camera_serial: record.camera.serial.clone(),
        fields: Some(fields.clone()),
        sequence: None,
    }
}

fn iso_8601(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%dT%H:%M:%S%.f").to_string()
}

fn modification_time(path: &Path) -> Option<NaiveDateTime> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(DateTime::<Local>::from(modified).naive_local())
}
