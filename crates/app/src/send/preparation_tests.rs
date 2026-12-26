use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::{Orientation, Rating};
use photorig_meta::fields::{self, FieldName};
use photorig_meta::{
    CodeReplacementSet, ExpansionContext, FieldMode, MetadataTemplate, PhotoMetadata,
    TemplateEntry, TemplateValue, read_photo_metadata, write_photo_metadata,
};

use super::metadata::TemplateUse;
use super::plan::{Content, PlannedFile};
use super::prepare::{discard_prepared_file, prepare_file};
use super::render::RenderSpec;
use crate::facts::tests::dng_stating_only_its_orientation;
use crate::picture_file::tests::grey_psd_of;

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
        metadata_source: None,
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
    discard_prepared_file(&prepared);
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
    discard_prepared_file(&prepared);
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
    discard_prepared_file(&prepared);
}

#[test]
fn an_unmodified_original_is_sent_from_where_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let original = jpeg_in(folder.path());

    let prepared = prepare_file(&planned(original.clone(), Content::Original, "a.jpg")).unwrap();

    assert_eq!(prepared.local_path, original);
    assert!(!prepared.is_temporary);
    discard_prepared_file(&prepared);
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

struct RawPair {
    raw: PathBuf,
    companion: PathBuf,
}

fn raw_pair_whose_sidecar_holds_the_edits(folder: &Path) -> RawPair {
    let raw = folder.join("a.NEF");
    std::fs::write(&raw, b"not really a raw file").unwrap();
    let mut edited = PhotoMetadata::default();
    edited.fields.creator = Some("SIDECAR CREATOR".into());
    edited.rating = Rating::new(4).unwrap();
    edited.orientation = Some(Orientation::Rotate270);
    write_photo_metadata(&raw, &edited).unwrap();
    RawPair {
        raw,
        companion: jpeg_in(folder),
    }
}

fn plan_of_the_companion(pair: &RawPair, content: Content) -> PlannedFile {
    PlannedFile {
        metadata_source: Some(pair.raw.clone()),
        ..planned(pair.companion.clone(), content, "a.jpg")
    }
}

fn plain_render() -> Content {
    Content::Rendered {
        spec: RenderSpec {
            quality: 90,
            size_limit_bytes: None,
            crop: None,
            long_edge: None,
            convert_to_srgb: false,
            watermark: None,
            orientation: Orientation::Normal,
        },
        template: None,
    }
}

#[test]
fn a_companion_rendered_as_jpeg_carries_the_metadata_edited_on_its_raw() {
    let folder = tempfile::tempdir().unwrap();
    let pair = raw_pair_whose_sidecar_holds_the_edits(folder.path());

    let prepared = prepare_file(&plan_of_the_companion(&pair, plain_render())).unwrap();

    let sent = read_photo_metadata(&prepared.local_path).unwrap();
    assert_eq!(sent.fields.creator.as_deref(), Some("SIDECAR CREATOR"));
    assert_eq!(sent.rating, Rating::new(4).unwrap());
    discard_prepared_file(&prepared);
}

#[test]
fn a_template_reads_the_byline_from_the_raws_sidecar_when_rendering_the_companion() {
    let folder = tempfile::tempdir().unwrap();
    let pair = raw_pair_whose_sidecar_holds_the_edits(folder.path());
    let template = MetadataTemplate {
        entries: vec![TemplateEntry {
            field: FieldName::Headline,
            mode: FieldMode::Replace,
            value: TemplateValue::Text("Photo: {byline}".into()),
        }],
        ..MetadataTemplate::default()
    };
    let template_path = folder.path().join("headline.toml");
    std::fs::write(&template_path, template.to_toml().unwrap()).unwrap();
    let Content::Rendered { spec, .. } = plain_render() else {
        unreachable!("plain_render builds a rendered file");
    };
    let content = Content::Rendered {
        spec,
        template: Some(TemplateUse {
            path: template_path,
            expansion: ExpansionContext::default(),
            codes: Arc::new(CodeReplacementSet::empty(None)),
        }),
    };

    let prepared = prepare_file(&plan_of_the_companion(&pair, content)).unwrap();

    let sent = read_photo_metadata(&prepared.local_path).unwrap();
    assert_eq!(
        sent.fields.headline.as_deref(),
        Some("Photo: SIDECAR CREATOR")
    );
    discard_prepared_file(&prepared);
}

#[test]
fn a_templated_copy_of_the_companion_carries_the_raws_edits_and_its_own_orientation() {
    let folder = tempfile::tempdir().unwrap();
    let pair = raw_pair_whose_sidecar_holds_the_edits(folder.path());
    let own = PhotoMetadata {
        orientation: Some(Orientation::Rotate90),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&pair.companion, &own).unwrap();
    let template = template_setting(folder.path(), FieldMode::FillEmpty);

    let prepared = prepare_file(&plan_of_the_companion(
        &pair,
        Content::TemplatedCopy(template),
    ))
    .unwrap();

    let sent = read_photo_metadata(&prepared.local_path).unwrap();
    assert_eq!(sent.fields.creator.as_deref(), Some("SIDECAR CREATOR"));
    assert_eq!(sent.rating, Rating::new(4).unwrap());
    assert_eq!(sent.orientation, Some(Orientation::Rotate90));
    discard_prepared_file(&prepared);
}

#[test]
fn a_jpeg_without_a_raw_keeps_sending_the_metadata_embedded_in_it() {
    let folder = tempfile::tempdir().unwrap();
    let original = jpeg_in(folder.path());
    let mut existing = PhotoMetadata::default();
    existing.fields.creator = Some("Embedded Creator".into());
    write_photo_metadata(&original, &existing).unwrap();

    let prepared = prepare_file(&planned(original, plain_render(), "a.jpg")).unwrap();

    assert_eq!(
        creator_of(&prepared.local_path).as_deref(),
        Some("Embedded Creator")
    );
    discard_prepared_file(&prepared);
}

#[test]
fn the_template_goes_into_a_copy_of_a_dng_tiff_or_psd_turned_as_its_sidecar_says() {
    let dng = dng_stating_only_its_orientation(1);
    let psd = grey_psd_of(4, 4, 0, Some(&dng));
    for (name, original) in [("a.DNG", &dng), ("a.tif", &dng), ("a.psd", &psd)] {
        the_template_goes_into_a_turned_copy_of(name, original);
    }
}

fn the_template_goes_into_a_turned_copy_of(name: &str, bytes: &[u8]) {
    let folder = tempfile::tempdir().unwrap();
    let original = folder.path().join(name);
    std::fs::write(&original, bytes).unwrap();
    std::fs::write(
        folder.path().join("a.xmp"),
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:tiff="http://ns.adobe.com/tiff/1.0/"><tiff:Orientation>6</tiff:Orientation></x:xmpmeta>"#,
    )
    .unwrap();
    let mut read_only = std::fs::metadata(&original).unwrap().permissions();
    read_only.set_readonly(true);
    std::fs::set_permissions(&original, read_only).unwrap();
    let template = template_setting_the_creator(folder.path());

    let prepared = prepare_file(&planned(
        original.clone(),
        Content::TemplatedCopy(template),
        name,
    ))
    .unwrap();

    let sent = read_photo_metadata(&prepared.local_path).unwrap();
    assert_eq!(sent.fields.creator.as_deref(), Some("Jane Doe"));
    assert_eq!(sent.orientation, Some(Orientation::Rotate90));
    assert_eq!(std::fs::read(&original).unwrap(), bytes);
    discard_prepared_file(&prepared);
}

#[test]
fn the_sidecar_sent_along_with_a_heif_says_what_its_dng_holds() {
    let folder = tempfile::tempdir().unwrap();
    let dng = folder.path().join("a.DNG");
    std::fs::write(&dng, dng_stating_only_its_orientation(1)).unwrap();
    let mut captioned = PhotoMetadata::default();
    captioned.fields.headline = Some("Final whistle".into());
    write_photo_metadata(&dng, &captioned).unwrap();

    let prepared = prepare_file(&planned(dng, Content::SidecarOfDng, "a.xmp")).unwrap();

    let sent = read_photo_metadata(&prepared.local_path).unwrap();
    assert_eq!(sent.fields.headline.as_deref(), Some("Final whistle"));
    discard_prepared_file(&prepared);
}
