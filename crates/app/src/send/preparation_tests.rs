use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_meta::fields::{self, FieldName};
use photorig_meta::{
    CodeReplacementSet, ExpansionContext, FieldMode, MetadataTemplate, PhotoMetadata,
    TemplateEntry, TemplateValue, read_photo_metadata, write_photo_metadata,
};

use super::metadata::TemplateUse;
use super::plan::{Content, PlannedFile};
use super::prepare::{discard, prepare_file};

fn template_setting_the_creator(folder: &Path) -> TemplateUse {
    template_setting(folder, FieldMode::Replace)
}

fn template_setting(folder: &Path, mode: FieldMode) -> TemplateUse {
    let template = MetadataTemplate {
        entries: vec![TemplateEntry {
            field: FieldName::Creator,
            mode,
            value: TemplateValue::Text("Jane Doe".into()),
        }],
        ..MetadataTemplate::default()
    };
    let path = folder.join("template.toml");
    std::fs::write(&path, template.to_toml().unwrap()).unwrap();
    TemplateUse {
        path,
        expansion: ExpansionContext::default(),
        codes: Arc::new(CodeReplacementSet::empty(None)),
    }
}

fn creator_of(path: &Path) -> Option<String> {
    read_photo_metadata(path).unwrap().fields.creator
}

fn jpeg_in(folder: &Path) -> PathBuf {
    let path = folder.join("a.jpg");
    std::fs::write(
        &path,
        crate::facts::tests::jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
    )
    .unwrap();
    path
}

fn planned(source: PathBuf, content: Content, name: &str) -> PlannedFile {
    PlannedFile {
        source,
        content,
        remote_file_name: name.into(),
    }
}

#[test]
fn the_template_is_applied_to_the_copy_and_the_original_stays_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let original = jpeg_in(folder.path());
    let original_bytes = std::fs::read(&original).unwrap();
    let template = template_setting_the_creator(folder.path());

    let prepared = prepare_file(&planned(
        original.clone(),
        Content::TemplatedCopy(template),
        "a.jpg",
    ))
    .unwrap();

    assert_ne!(prepared.local_path, original);
    assert!(prepared.is_temporary);
    assert_eq!(
        creator_of(&prepared.local_path).as_deref(),
        Some("Jane Doe")
    );
    assert_eq!(std::fs::read(&original).unwrap(), original_bytes);
    assert_eq!(creator_of(&original), None);
    discard(&prepared);
    assert!(!prepared.local_path.exists());
}

#[test]
fn a_sent_copy_keeps_what_a_fill_empty_field_of_the_template_finds_filled() {
    let folder = tempfile::tempdir().unwrap();
    let original = jpeg_in(folder.path());
    let mut existing = PhotoMetadata::default();
    existing.fields.creator = Some("Alex Example".into());
    write_photo_metadata(&original, &existing).unwrap();
    let template = template_setting(folder.path(), FieldMode::FillEmpty);

    let prepared = prepare_file(&planned(
        original,
        Content::TemplatedCopy(template),
        "a.jpg",
    ))
    .unwrap();

    assert_eq!(
        creator_of(&prepared.local_path).as_deref(),
        Some("Alex Example")
    );
    discard(&prepared);
}

#[test]
fn a_raw_keeps_its_own_sidecar_and_gets_a_templated_one_to_send() {
    let folder = tempfile::tempdir().unwrap();
    let raw = folder.path().join("a.NEF");
    std::fs::write(&raw, b"not really a raw file").unwrap();
    let mut existing = PhotoMetadata::default();
    fields::set(
        &mut existing.fields,
        FieldName::Headline,
        Some(fields::FieldValue::Text("Final whistle".into())),
    );
    write_photo_metadata(&raw, &existing).unwrap();
    let sidecar = photorig_meta::sidecar_path_for(&raw);
    let sidecar_bytes = std::fs::read(&sidecar).unwrap();
    let template = template_setting_the_creator(folder.path());

    let prepared = prepare_file(&planned(
        raw.clone(),
        Content::TemplatedSidecar(template),
        "a.xmp",
    ))
    .unwrap();

    let sent = read_photo_metadata(&prepared.local_path).unwrap();
    assert_eq!(sent.fields.creator.as_deref(), Some("Jane Doe"));
    assert_eq!(sent.fields.headline.as_deref(), Some("Final whistle"));
    assert_eq!(std::fs::read(&sidecar).unwrap(), sidecar_bytes);
    assert_eq!(std::fs::read(&raw).unwrap(), b"not really a raw file");
    discard(&prepared);
}

#[test]
fn an_unmodified_original_is_sent_from_where_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let original = jpeg_in(folder.path());

    let prepared = prepare_file(&planned(original.clone(), Content::Original, "a.jpg")).unwrap();

    assert_eq!(prepared.local_path, original);
    assert!(!prepared.is_temporary);
    discard(&prepared);
    assert!(original.exists());
}

#[test]
fn a_template_that_cannot_be_read_fails_without_leaving_a_temporary_file() {
    let folder = tempfile::tempdir().unwrap();
    let original = jpeg_in(folder.path());
    let template = TemplateUse {
        path: folder.path().join("missing.toml"),
        ..template_setting_the_creator(folder.path())
    };

    let failure = prepare_file(&planned(
        original,
        Content::TemplatedCopy(template),
        "a.jpg",
    ))
    .unwrap_err();

    assert!(failure.to_string().contains("template"));
}
