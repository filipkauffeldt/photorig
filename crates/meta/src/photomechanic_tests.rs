use photorig_core::{ColorLabel, MetadataFields};

use crate::fields::{FieldName, FieldValue};
use crate::photomechanic::{photomechanic_template_from_packet, photomechanic_template_packet};
use crate::template::{FieldMode, MetadataTemplate, TemplateEntry, TemplateLabel, TemplateValue};
use crate::xmp::{PHOTOMECHANIC_NAMESPACE, parse_xmp, read_metadata};

const AGENCY_PACKET: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="XMP Core 5.6.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"
    xmlns:xmpRights="http://ns.adobe.com/xap/1.0/rights/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
    xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"
    xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/"
   photoshop:City="Exampleton"
   photoshop:Credit="EXAMPLE AGENCY"
    xmpRights:Marked="True"
    photomechanic:ColorClassEval="0"
    photomechanic:ColorClassApply="False"
    photomechanic:RatingEval="0"
    photomechanic:RatingApply="False"
    photomechanic:TagEval="0"
    photomechanic:TagApply="False"
    photomechanic:CaptionMergeStyle="1"
    photomechanic:ApplyDateType="2">
   <dc:subject>
    <rdf:Bag>
     <rdf:li>football</rdf:li>
     <rdf:li>Östra IS</rdf:li>
    </rdf:Bag>
   </dc:subject>
   <dc:description>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">{date} Fans &amp; friends in {city}.
Photo: Jane Example</rdf:li>
    </rdf:Alt>
   </dc:description>
   <Iptc4xmpCore:CreatorContactInfo Iptc4xmpCore:CiEmailWork="desk@example.com" Iptc4xmpCore:CiUrlWork="example.com"/>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"#;

fn imported(packet: &str) -> MetadataTemplate {
    photomechanic_template_from_packet(packet, FieldMode::Replace).unwrap()
}

fn saved_and_read_back(template: &MetadataTemplate) -> MetadataTemplate {
    imported(&photomechanic_template_packet(template, None).unwrap())
}

fn entry(field: FieldName, mode: FieldMode, value: TemplateValue) -> TemplateEntry {
    TemplateEntry { field, mode, value }
}

fn text(value: &str) -> TemplateValue {
    TemplateValue::Text(value.to_owned())
}

fn list(items: &[&str]) -> TemplateValue {
    TemplateValue::List(items.iter().map(|item| (*item).to_owned()).collect())
}

fn sample_value(field: FieldName) -> TemplateValue {
    match field {
        FieldName::Urgency => TemplateValue::Number(3),
        FieldName::DateCreated => text("2026-12-01"),
        _ if field.takes_a_list() => list(&["first", "second one"]),
        _ => text(&format!("{} value", field.as_key())),
    }
}

fn template_of(entries: Vec<TemplateEntry>) -> MetadataTemplate {
    MetadataTemplate {
        entries,
        ..MetadataTemplate::default()
    }
}

fn properties_of(packet: &str, local: &'static str) -> Vec<String> {
    let document = parse_xmp(packet).unwrap();
    let spec = crate::xmp::simple(PHOTOMECHANIC_NAMESPACE, "photomechanic", local);
    crate::xmp::property_texts(&document, spec)
}

#[test]
fn every_field_survives_saving_and_importing() {
    for field in FieldName::ALL {
        let template = template_of(vec![entry(field, FieldMode::Replace, sample_value(field))]);

        assert_eq!(saved_and_read_back(&template), template, "{field:?}");
    }
}

#[test]
fn all_fields_together_survive_saving_and_importing_in_the_field_order() {
    let template = template_of(
        FieldName::ALL
            .into_iter()
            .map(|field| entry(field, FieldMode::Replace, sample_value(field)))
            .collect(),
    );

    assert_eq!(saved_and_read_back(&template), template);
}

#[test]
fn each_fields_mode_survives_whatever_mode_the_import_asks_for() {
    let template = template_of(vec![
        entry(FieldName::Headline, FieldMode::FillEmpty, text("Derby")),
        entry(FieldName::Description, FieldMode::Replace, text("Caption")),
        entry(FieldName::Keywords, FieldMode::Append, list(&["fans"])),
    ]);
    let packet = photomechanic_template_packet(&template, None).unwrap();

    let read_back = photomechanic_template_from_packet(&packet, FieldMode::FillEmpty).unwrap();

    assert_eq!(read_back, template);
}

#[test]
fn ticked_but_empty_fields_stay_ticked_and_empty() {
    let template = template_of(vec![
        entry(FieldName::Headline, FieldMode::Replace, text("")),
        entry(FieldName::Description, FieldMode::Replace, text("")),
        entry(FieldName::Keywords, FieldMode::Replace, list(&[])),
        entry(FieldName::Creator, FieldMode::Replace, text("")),
        entry(FieldName::City, FieldMode::Replace, text("")),
        entry(FieldName::Urgency, FieldMode::Replace, text("")),
    ]);

    assert_eq!(saved_and_read_back(&template), template);
}

#[test]
fn an_empty_property_written_by_someone_else_is_not_taken_as_ticked() {
    let packet = AGENCY_PACKET.replace("photoshop:City=\"Exampleton\"", "photoshop:City=\"\"");

    let template = imported(&packet);

    assert!(
        template
            .entries
            .iter()
            .all(|entry| entry.field != FieldName::City)
    );
}

#[test]
fn unticked_fields_are_absent_from_the_saved_file() {
    let mut template = imported(AGENCY_PACKET);
    template
        .entries
        .retain(|entry| entry.field != FieldName::City);

    let packet = photomechanic_template_packet(&template, Some(AGENCY_PACKET)).unwrap();

    assert!(!packet.contains("photoshop:City"));
    assert!(packet.contains("EXAMPLE AGENCY"));
}

#[test]
fn unicode_markup_characters_line_breaks_and_tokens_survive() {
    let template = template_of(vec![
        entry(
            FieldName::Description,
            FieldMode::Replace,
            text("=fce= <Ö> & \"Å\" 'ñ' 日本 📷\nPhoto: {byline}"),
        ),
        entry(
            FieldName::Keywords,
            FieldMode::Replace,
            list(&["a & b", "x<y>z", "Örgryte"]),
        ),
    ]);

    assert_eq!(saved_and_read_back(&template), template);
}

#[test]
fn rating_label_and_tag_survive_with_their_apply_flags_on() {
    let template = MetadataTemplate {
        rating: Some(4),
        label: Some(TemplateLabel::Color(ColorLabel::Green)),
        tagged: Some(true),
        ..MetadataTemplate::default()
    };

    let packet = photomechanic_template_packet(&template, None).unwrap();

    assert_eq!(imported(&packet), template);
    for flag in ["RatingApply", "ColorClassApply", "TagApply"] {
        assert_eq!(properties_of(&packet, flag), ["True"], "{flag}");
    }
}

#[test]
fn marks_that_clear_survive() {
    let template = MetadataTemplate {
        rating: Some(0),
        label: Some(TemplateLabel::Cleared),
        tagged: Some(false),
        ..MetadataTemplate::default()
    };

    assert_eq!(saved_and_read_back(&template), template);
}

#[test]
fn unticked_marks_are_absent_and_switched_off() {
    let packet = photomechanic_template_packet(&MetadataTemplate::default(), None).unwrap();

    assert!(!packet.contains("xmp:Rating") && !packet.contains("xmp:Label"));
    assert!(!packet.contains("photomechanic:Tagged"));
    for flag in ["RatingApply", "ColorClassApply", "TagApply"] {
        assert_eq!(properties_of(&packet, flag), ["False"], "{flag}");
    }
    assert_eq!(imported(&packet), MetadataTemplate::default());
}

#[test]
fn importing_saving_and_importing_gives_the_same_template() {
    let first = imported(AGENCY_PACKET);

    let over_the_original = photomechanic_template_packet(&first, Some(AGENCY_PACKET)).unwrap();
    let into_a_new_file = photomechanic_template_packet(&first, None).unwrap();

    assert_eq!(imported(&over_the_original), first);
    assert_eq!(imported(&into_a_new_file), first);
    assert_eq!(first.preserved_xmp, None, "every contact member is a field");
    assert!(over_the_original.contains("desk@example.com"));
    assert!(into_a_new_file.contains("desk@example.com"));
}

#[test]
fn xmp_that_cull_does_not_model_is_written_back_unchanged() {
    let mut template = imported(AGENCY_PACKET);
    template.entries.push(entry(
        FieldName::Instructions,
        FieldMode::Replace,
        text("Embargo"),
    ));

    let packet = photomechanic_template_packet(&template, Some(AGENCY_PACKET)).unwrap();

    for unmodelled in [
        "xmpRights:Marked=\"True\"",
        "photomechanic:ColorClassEval=\"0\"",
        "photomechanic:RatingEval=\"0\"",
        "photomechanic:TagEval=\"0\"",
        "photomechanic:CaptionMergeStyle=\"1\"",
        "photomechanic:ApplyDateType=\"2\"",
        "x:xmptk=\"XMP Core 5.6.0\"",
        "photoshop:City=\"Exampleton\"",
        "<Iptc4xmpCore:CreatorContactInfo Iptc4xmpCore:CiEmailWork=\"desk@example.com\" Iptc4xmpCore:CiUrlWork=\"example.com\"/>",
    ] {
        assert!(packet.contains(unmodelled), "{unmodelled}\n{packet}");
    }
}

#[test]
fn a_colour_class_name_cull_does_not_know_is_left_in_place() {
    let original = AGENCY_PACKET.replace(
        "photomechanic:ColorClassApply=\"False\"",
        "xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmp:Label=\"Winner\" photomechanic:ColorClassApply=\"True\"",
    );
    let template = imported(&original);

    let packet = photomechanic_template_packet(&template, Some(&original)).unwrap();

    assert_eq!(template.label, None);
    assert!(packet.contains("xmp:Label=\"Winner\""));
    assert_eq!(properties_of(&packet, "ColorClassApply"), ["True"]);
}

#[test]
fn saving_a_template_without_stars_over_a_rejection_keeps_it() {
    let original = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:RDF><rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmp:Rating="-1"/></rdf:RDF></x:xmpmeta>"#;

    let packet =
        photomechanic_template_packet(&MetadataTemplate::default(), Some(original)).unwrap();

    assert!(packet.contains("xmp:Rating=\"-1\""), "{packet}");
    assert_eq!(imported(&packet).rating, None);
}

#[test]
fn saving_twice_over_the_same_file_adds_nothing_the_second_time() {
    let template = MetadataTemplate {
        entries: vec![entry(FieldName::City, FieldMode::Replace, text(""))],
        rating: Some(2),
        ..MetadataTemplate::default()
    };
    let once = photomechanic_template_packet(&template, None).unwrap();

    let twice = photomechanic_template_packet(&template, Some(&once)).unwrap();

    assert_eq!(imported(&twice), template);
    assert_eq!(twice.matches("FieldModes").count(), 2);
    assert_eq!(twice.matches("<photoshop:City").count(), 1);
}

#[test]
fn the_saved_values_are_the_standard_xmp_properties() {
    let template = template_of(vec![
        entry(FieldName::Description, FieldMode::Replace, text("Caption")),
        entry(FieldName::Keywords, FieldMode::Append, list(&["fans"])),
    ]);

    let packet = photomechanic_template_packet(&template, None).unwrap();

    let read = read_metadata(&parse_xmp(&packet).unwrap());
    assert_eq!(
        read.fields,
        MetadataFields {
            description: Some("Caption".to_owned()),
            keywords: vec!["fans".to_owned()],
            ..MetadataFields::default()
        }
    );
    assert_eq!(
        crate::fields::value(&read.fields, FieldName::Keywords),
        Some(FieldValue::List(vec!["fans".to_owned()]))
    );
}

#[test]
fn legacy_cull_template_properties_still_import_and_save_under_photorig() {
    let legacy = AGENCY_PACKET.replace(
        "xmlns:photomechanic=\"http://ns.camerabits.com/photomechanic/1.0/\"",
        "xmlns:photomechanic=\"http://ns.camerabits.com/photomechanic/1.0/\" xmlns:cull=\"urn:cull:template:1.0/\" cull:FieldModes=\"city=fill-empty\"",
    );

    let template = imported(&legacy);
    let saved = photomechanic_template_packet(&template, Some(&legacy)).unwrap();

    assert_eq!(
        template
            .entries
            .iter()
            .find(|entry| entry.field == FieldName::City)
            .map(|entry| entry.mode),
        Some(FieldMode::FillEmpty)
    );
    assert!(saved.contains("photorig:FieldModes"));
    assert!(!saved.contains("cull:FieldModes"));
    assert_eq!(imported(&saved), template);
}
