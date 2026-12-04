use std::path::Path;

use chrono::{DateTime, Local, NaiveDateTime, TimeDelta};
use cull_core::{ImageRecord, MetadataFields, Rating};
use cull_meta::fields::{self, FieldName};
use cull_meta::{
    CodeReplacementSet, ExpansionContext, MetadataTemplate, PhotoMetadata, TemplateApplication,
    apply_template,
};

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
        shooting: record.shooting.clone(),
        fields: Some(fields.clone()),
        sequence: None,
    }
}

pub(crate) fn template_fields_that_do_not_depend_on_the_ingest(
    template: &MetadataTemplate,
    codes: &CodeReplacementSet,
    record: &ImageRecord,
    current: &MetadataFields,
) -> MetadataFields {
    let expanded_as_if = |sequence_number: u64, days_later: i64| {
        let mut context = expansion_context(record, current);
        context.sequence = Some(sequence_number);
        context.now = context.now.map(|now| now + TimeDelta::days(days_later));
        apply_template(template, &MetadataFields::default(), &context, Some(codes)).fields
    };
    let first = expanded_as_if(1, 0);
    let second = expanded_as_if(2, 1);
    let mut stable = MetadataFields::default();
    for field in FieldName::ALL {
        let value = fields::value(&first, field);
        if value == fields::value(&second, field) {
            fields::set(&mut stable, field, value);
        }
    }
    stable
}

fn iso_8601(time: NaiveDateTime) -> String {
    time.format("%Y-%m-%dT%H:%M:%S%.f").to_string()
}

fn modification_time(path: &Path) -> Option<NaiveDateTime> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(DateTime::<Local>::from(modified).naive_local())
}

pub(crate) fn metadata_after_template(
    existing: PhotoMetadata,
    applied: TemplateApplication,
) -> PhotoMetadata {
    let mut metadata = PhotoMetadata {
        fields: applied.fields,
        ..existing
    };
    if let Some(rating) = applied.rating {
        metadata.set_rating(Rating(rating));
    }
    if let Some(label) = applied.label {
        metadata.set_label(label.color());
    }
    if let Some(tagged) = applied.tagged {
        metadata.tagged = tagged;
    }
    if let Some(contact_info) = applied.preserved_xmp {
        metadata.creator_contact_info = Some(contact_info);
    }
    metadata
}

#[cfg(test)]
mod tests {
    use cull_meta::FieldMode;

    use super::*;
    use crate::state::tests::record_named;

    fn expanded(description: &str) -> MetadataFields {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some(description.into()),
                city: Some("Leipzig".into()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let mut record = record_named("/shoot/_DSC0001.NEF");
        record.camera.model = Some("NIKON D5".into());
        template_fields_that_do_not_depend_on_the_ingest(
            &template,
            &CodeReplacementSet::empty(None),
            &record,
            &MetadataFields::default(),
        )
    }

    #[test]
    fn keeps_fields_a_photo_alone_decides() {
        let fields = expanded("{camera} {filenamebase}");

        assert_eq!(fields.description.as_deref(), Some("NIKON D5 _DSC0001"));
        assert_eq!(fields.city.as_deref(), Some("Leipzig"));
    }

    #[test]
    fn leaves_out_fields_that_hold_the_sequence_number_or_the_clock() {
        for description in ["frame {seq}", "{seq:3} {camera}", "{now}", "{today}"] {
            let fields = expanded(description);

            assert_eq!(fields.description, None, "{description}");
            assert_eq!(fields.city.as_deref(), Some("Leipzig"));
        }
    }
}
