use std::path::{Path, PathBuf};

use photorig_core::{ColorLabel, MetadataFields, Rating};
use photorig_meta::{
    FieldMode, FieldName, MetadataTemplate, TemplateLabel, TemplateValue,
    import_photomechanic_template, load_template, photomechanic_template_packet,
    read_photo_metadata, write_photo_metadata_with_preserved_xmp,
};

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pm-template-sanitized.xmp")
}

fn write_photomechanic_packet(directory: &tempfile::TempDir, name: &str, packet: &str) -> PathBuf {
    let path = directory.path().join(name);
    std::fs::write(&path, packet).unwrap();
    path
}

fn imported_template(path: &Path) -> MetadataTemplate {
    import_photomechanic_template(path, FieldMode::Replace).expect("the template imports")
}

fn entry_text(template: &MetadataTemplate, field: FieldName) -> Option<String> {
    template.entries.iter().find_map(|entry| {
        if entry.field != field {
            return None;
        }
        match &entry.value {
            TemplateValue::Text(text) => Some(text.clone()),
            _ => None,
        }
    })
}

#[test]
fn imports_a_realistic_photomechanic_template_from_attribute_and_element_properties() {
    let template = imported_template(&fixture_path());

    assert_eq!(
        entry_text(&template, FieldName::City).as_deref(),
        Some("Degerfors")
    );
    assert_eq!(
        entry_text(&template, FieldName::Country).as_deref(),
        Some("SVERIGE")
    );
    assert_eq!(
        entry_text(&template, FieldName::CreditLine).as_deref(),
        Some("ADA LIND")
    );
    assert_eq!(
        entry_text(&template, FieldName::Source).as_deref(),
        Some("ADA LIND")
    );
    assert_eq!(
        entry_text(&template, FieldName::CountryCode).as_deref(),
        Some("SWE")
    );
    assert_eq!(
        entry_text(&template, FieldName::Sublocation).as_deref(),
        Some("Stora Valla")
    );
    assert_eq!(
        entry_text(&template, FieldName::Creator).as_deref(),
        Some("ADA LIND")
    );
    assert_eq!(
        entry_text(&template, FieldName::CopyrightNotice).as_deref(),
        Some("ADA LIND")
    );
    assert_eq!(
        entry_text(&template, FieldName::Description).as_deref(),
        Some(
            "20261129 under fotbollsmatchen i Allsvenskan mellan Degerfors IF och \u{d6}rgryte IS \
             den 29 november 2026 p\u{e5} Stora Valla i Degerfors. \nFoto: Ada Lind"
        ),
        "the multi-line caption keeps its newline"
    );
    let keywords = template
        .entries
        .iter()
        .find(|entry| entry.field == FieldName::Keywords)
        .map(|entry| match &entry.value {
            TemplateValue::List(items) => items.clone(),
            _ => Vec::new(),
        })
        .unwrap_or_default();
    assert_eq!(
        keywords,
        [
            "fotboll",
            "football",
            "soccer",
            "ada lind",
            "Allsvenskan 2026",
            "Allsvenskan",
            "Degerfors IF",
            "\u{d6}rgryte IS"
        ]
    );
}

#[test]
fn photomechanic_control_attributes_do_not_become_fields_or_marks() {
    let template = imported_template(&fixture_path());

    assert!(template.rating.is_none(), "RatingApply is False");
    assert!(template.label.is_none(), "ColorClassApply is False");
    assert!(template.tagged.is_none(), "TagApply is False");
    for field in [
        FieldName::Headline,
        FieldName::Instructions,
        FieldName::Event,
        FieldName::Urgency,
    ] {
        assert!(
            template.entries.iter().all(|entry| entry.field != field),
            "the template sets no {field:?}"
        );
    }
    assert!(
        template
            .preserved_xmp
            .as_deref()
            .is_some_and(|preserved| preserved.contains("CreatorContactInfo")),
        "the structured contact info is preserved"
    );
}

#[test]
fn the_preserved_contact_info_lands_in_written_sidecars_exactly_once() {
    let template = imported_template(&fixture_path());
    let directory = tempfile::tempdir().unwrap();
    let raw_path = directory.path().join("match.NEF");
    std::fs::write(&raw_path, b"a raw file").unwrap();

    let current = read_photo_metadata(&raw_path).unwrap();
    let mut updated = current.clone();
    updated.fields = MetadataFields {
        city: Some("Degerfors".to_owned()),
        ..MetadataFields::default()
    };
    write_photo_metadata_with_preserved_xmp(&raw_path, &updated, template.preserved_xmp.as_deref())
        .unwrap();

    let sidecar = std::fs::read_to_string(directory.path().join("match.xmp")).unwrap();
    assert!(sidecar.contains("Iptc4xmpCore:CiTelWork=\"+46 70 123 45 67\""));
    assert!(sidecar.contains("Iptc4xmpCore:CiEmailWork=\"kontakt@example.com\""));
    assert!(sidecar.contains("Iptc4xmpCore:CiUrlWork=\"example.com\""));
    assert!(
        sidecar.matches("CreatorContactInfo").count() == 1,
        "writing again must not duplicate the contact info: {sidecar}"
    );

    write_photo_metadata_with_preserved_xmp(&raw_path, &updated, template.preserved_xmp.as_deref())
        .unwrap();
    let rewritten = std::fs::read_to_string(directory.path().join("match.xmp")).unwrap();
    assert!(
        rewritten.matches("CreatorContactInfo").count() == 1,
        "a second write keeps exactly one contact info block"
    );
}

#[test]
fn the_contact_info_is_part_of_the_photo_metadata_so_it_can_be_set_replaced_and_removed() {
    let template = imported_template(&fixture_path());
    let directory = tempfile::tempdir().unwrap();
    let raw_path = directory.path().join("match.NEF");
    std::fs::write(&raw_path, b"a raw file").unwrap();
    let sidecar_path = directory.path().join("match.xmp");
    let mut metadata = read_photo_metadata(&raw_path).unwrap();
    assert_eq!(metadata.creator_contact_info, None);

    metadata.creator_contact_info = template.preserved_xmp.clone();
    photorig_meta::write_photo_metadata(&raw_path, &metadata).unwrap();
    let read_back = read_photo_metadata(&raw_path).unwrap();

    assert_eq!(read_back.creator_contact_info, template.preserved_xmp);
    let sidecar = std::fs::read_to_string(&sidecar_path).unwrap();
    assert_eq!(sidecar.matches("CreatorContactInfo").count(), 1);
    photorig_meta::write_photo_metadata(&raw_path, &read_back).unwrap();
    let rewritten = std::fs::read_to_string(&sidecar_path).unwrap();
    assert_eq!(rewritten, sidecar);

    let mut without = read_back;
    without.creator_contact_info = None;
    photorig_meta::write_photo_metadata(&raw_path, &without).unwrap();
    let removed = std::fs::read_to_string(&sidecar_path).unwrap();
    assert!(!removed.contains("CreatorContactInfo"));
    assert_eq!(
        read_photo_metadata(&raw_path).unwrap().creator_contact_info,
        None
    );
}

const MARKS_PACKET: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/">
 <rdf:RDF>
  <rdf:Description rdf:about="" photomechanic:RatingApply="{rating_apply}" photomechanic:ColorClassApply="{label_apply}" photomechanic:TagApply="{tag_apply}">
   <xmp:Rating>4</xmp:Rating>
   <xmp:Label>Red</xmp:Label>
   <photomechanic:Tagged>True</photomechanic:Tagged>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

fn marks_packet(rating_apply: &str, label_apply: &str, tag_apply: &str) -> String {
    MARKS_PACKET
        .replace("{rating_apply}", rating_apply)
        .replace("{label_apply}", label_apply)
        .replace("{tag_apply}", tag_apply)
}

#[test]
fn marks_are_applied_when_the_photomechanic_apply_flags_allow_it() {
    let directory = tempfile::tempdir().unwrap();
    let path = write_photomechanic_packet(
        &directory,
        "apply-true.xmp",
        &marks_packet("True", "True", "True"),
    );

    let template = imported_template(&path);

    assert_eq!(template.rating, Some(4));
    assert_eq!(template.label, Some(TemplateLabel::Color(ColorLabel::Red)));
    assert_eq!(template.tagged, Some(true));
}

#[test]
fn a_missing_apply_flag_still_applies_the_mark() {
    let directory = tempfile::tempdir().unwrap();
    let packet =
        marks_packet("True", "True", "True").replace(" photomechanic:TagApply=\"True\"", "");
    let path = write_photomechanic_packet(&directory, "flag-missing.xmp", &packet);

    let template = imported_template(&path);

    assert_eq!(template.tagged, Some(true));
}

#[test]
fn marks_are_withheld_when_the_photomechanic_apply_flags_are_false() {
    let directory = tempfile::tempdir().unwrap();
    let path = write_photomechanic_packet(
        &directory,
        "apply-false.xmp",
        &marks_packet("False", "False", "False"),
    );

    let template = imported_template(&path);

    assert_eq!(template.rating, None);
    assert_eq!(template.label, None);
    assert_eq!(template.tagged, None);
}

#[test]
fn template_marks_reach_the_sidecar_through_an_explicit_set() {
    let directory = tempfile::tempdir().unwrap();
    let path = write_photomechanic_packet(
        &directory,
        "marks.xmp",
        &marks_packet("True", "True", "True"),
    );
    let template = imported_template(&path);
    let raw_path = directory.path().join("marked.NEF");
    std::fs::write(&raw_path, b"a raw file").unwrap();

    let mut updated = read_photo_metadata(&raw_path).unwrap();
    if let Some(rating) = template.rating {
        updated.set_rating(Rating::new(rating).unwrap());
    }
    if let Some(label) = template.label {
        updated.set_label(label.color());
    }
    if let Some(tagged) = template.tagged {
        updated.tagged = tagged;
    }
    write_photo_metadata_with_preserved_xmp(&raw_path, &updated, None).unwrap();

    let read_back = read_photo_metadata(&raw_path).unwrap();
    assert_eq!(read_back.rating, Rating::new(4).unwrap());
    assert_eq!(read_back.label, Some(ColorLabel::Red));
    assert!(read_back.tagged);
}

#[test]
fn load_template_dispatches_on_the_xmp_extension_and_keeps_toml_working() {
    let template = load_template(&fixture_path()).unwrap();
    assert!(
        template
            .entries
            .iter()
            .all(|entry| entry.mode == FieldMode::Replace)
    );
    assert_eq!(
        entry_text(&template, FieldName::City).as_deref(),
        Some("Degerfors")
    );

    let directory = tempfile::tempdir().unwrap();
    let toml_path = directory.path().join("plain-template.toml");
    let toml_template = MetadataTemplate::from_fields(
        &MetadataFields {
            city: Some("Stockholm".to_owned()),
            ..MetadataFields::default()
        },
        FieldMode::Replace,
    );
    std::fs::write(&toml_path, toml_template.to_toml().unwrap()).unwrap();
    let loaded = load_template(&toml_path).unwrap();
    assert_eq!(loaded, toml_template);
}

#[test]
fn a_photo_mechanic_template_round_trips_through_toml_without_losing_marks_or_preserves() {
    let template = imported_template(&fixture_path());
    let mut with_marks = template.clone();
    with_marks.rating = Some(5);
    with_marks.label = Some(TemplateLabel::Color(ColorLabel::Blue));
    with_marks.tagged = Some(false);

    let text = with_marks.to_toml().unwrap();
    let reloaded = MetadataTemplate::from_toml(&text).unwrap();

    assert_eq!(reloaded, with_marks);
    assert!(text.contains("rating = 5"));
    assert!(text.contains("label = \"Blue\""), "{text}");
}

#[test]
fn a_realistic_photomechanic_template_saved_again_imports_the_same() {
    let original = std::fs::read_to_string(fixture_path()).unwrap();
    let template = imported_template(&fixture_path());
    let directory = tempfile::tempdir().unwrap();

    for base in [Some(original.as_str()), None] {
        let packet = photomechanic_template_packet(&template, base).unwrap();
        let path = write_photomechanic_packet(&directory, "saved.xmp", &packet);

        assert_eq!(imported_template(&path), template);
    }
}
