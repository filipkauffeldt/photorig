use std::path::Path;

use crate::error::{MetaError, Result};
use crate::fields::{self, FieldName, FieldValue};
use crate::template::{FieldMode, MetadataTemplate, TemplateEntry, TemplateLabel, TemplateValue};
use crate::xml::{XmlElement, serialize_document};
use crate::xmp::{
    CONTACT_INFO_PROPERTY, LABEL_PROPERTY, PHOTOMECHANIC_NAMESPACE, PhotoMetadata, PropertySpec,
    RATING_PROPERTY, TAGGED_PROPERTY, color_label_name, has_property, merge_preserved_fragment,
    new_document, parse_xmp, preserved_creator_contact_info, property_of, property_texts,
    read_metadata, replace_property, serialize_packet, simple,
};

const PHOTORIG_NAMESPACE: &str = "http://photorig.app/ns/1.0/";
const FIELD_MODES_PROPERTY: PropertySpec = simple(PHOTORIG_NAMESPACE, "photorig", "FieldModes");
const CLEARED_PROPERTY: PropertySpec = simple(PHOTORIG_NAMESPACE, "photorig", "Cleared");
const LEGACY_CULL_NAMESPACE: &str = "urn:cull:template:1.0/";
const LEGACY_FIELD_MODES_PROPERTY: PropertySpec =
    simple(LEGACY_CULL_NAMESPACE, "cull", "FieldModes");
const LEGACY_CLEARED_PROPERTY: PropertySpec = simple(LEGACY_CULL_NAMESPACE, "cull", "Cleared");
const RATING_FLAG: PropertySpec = simple(PHOTOMECHANIC_NAMESPACE, "photomechanic", "RatingApply");
const LABEL_FLAG: PropertySpec =
    simple(PHOTOMECHANIC_NAMESPACE, "photomechanic", "ColorClassApply");
const TAG_FLAG: PropertySpec = simple(PHOTOMECHANIC_NAMESPACE, "photomechanic", "TagApply");
const RATING_KEY: &str = "rating";
const LABEL_KEY: &str = "label";
const TAGGED_KEY: &str = "tagged";

pub fn import_photomechanic_template(path: &Path, mode: FieldMode) -> Result<MetadataTemplate> {
    let invalid = |message: String| MetaError::TemplateInvalid {
        path: path.display().to_string(),
        message,
    };
    let packet = std::fs::read_to_string(path).map_err(|failure| invalid(failure.to_string()))?;
    photomechanic_template_from_packet(&packet, mode)
        .map_err(|failure| invalid(failure.to_string()))
}

pub fn photomechanic_template_from_packet(
    packet: &str,
    default_mode: FieldMode,
) -> Result<MetadataTemplate> {
    let document = parse_xmp(packet)?;
    let metadata = read_metadata(&document);
    let cleared = cleared_keys(&document);
    let mut template = MetadataTemplate {
        entries: read_entries(&document, &metadata, &cleared, default_mode),
        preserved_xmp: preserved_creator_contact_info(&document),
        ..MetadataTemplate::default()
    };
    read_marks(&document, &metadata, &cleared, &mut template);
    Ok(template)
}

pub fn photomechanic_template_packet(
    template: &MetadataTemplate,
    original_packet: Option<&str>,
) -> Result<String> {
    let mut document = match original_packet {
        Some(packet) => parse_xmp(packet)?,
        None => new_document(),
    };
    write_entries(&mut document, template);
    write_marks(&mut document, template);
    write_photorig_properties(&mut document, template);
    write_contact_info(&mut document, template)?;
    let is_wrapped = original_packet.is_some_and(|packet| packet.contains("<?xpacket"));
    Ok(match is_wrapped {
        true => serialize_packet(&document),
        false => format!("{}\n", serialize_document(&document)),
    })
}

fn read_entries(
    document: &XmlElement,
    metadata: &PhotoMetadata,
    cleared: &[String],
    default_mode: FieldMode,
) -> Vec<TemplateEntry> {
    let modes = stored_modes(document);
    FieldName::ALL
        .into_iter()
        .filter_map(|field| {
            let value = filled_value(metadata, field).or_else(|| {
                let is_cleared = cleared.iter().any(|key| key == field.as_key())
                    && has_property(document, property_of(field));
                is_cleared.then(|| TemplateValue::blank_for(field))
            })?;
            let mode = modes
                .iter()
                .find(|(stored, _)| *stored == field)
                .map_or(default_mode, |&(_, mode)| mode);
            Some(TemplateEntry { field, mode, value })
        })
        .collect()
}

fn filled_value(metadata: &PhotoMetadata, field: FieldName) -> Option<TemplateValue> {
    let value = match fields::value(&metadata.fields, field)? {
        FieldValue::Text(text) => TemplateValue::Text(text),
        FieldValue::Number(number) => TemplateValue::Number(number),
        FieldValue::List(mut items) => {
            items.retain(|item| !item.trim().is_empty());
            TemplateValue::List(items)
        }
    };
    (!value.is_blank()).then_some(value)
}

fn read_marks(
    document: &XmlElement,
    metadata: &PhotoMetadata,
    cleared: &[String],
    template: &mut MetadataTemplate,
) {
    let is_cleared = |key: &str, property: PropertySpec| {
        cleared.iter().any(|stored| stored == key) && has_property(document, property)
    };
    if is_applied(document, RATING_FLAG) {
        let stars = metadata.rating.stars();
        let clears = !is_beyond_a_template(metadata) && is_cleared(RATING_KEY, RATING_PROPERTY);
        template.rating = (stars > 0 || clears).then_some(stars);
    }
    if is_applied(document, LABEL_FLAG) {
        let clears = metadata.raw_label.is_none() && is_cleared(LABEL_KEY, LABEL_PROPERTY);
        template.label = match metadata.label {
            Some(label) => Some(TemplateLabel::Color(label)),
            None => clears.then_some(TemplateLabel::Cleared),
        };
    }
    if is_applied(document, TAG_FLAG) {
        let clears = is_cleared(TAGGED_KEY, TAGGED_PROPERTY);
        template.tagged = (metadata.tagged || clears).then_some(metadata.tagged);
    }
}

// A template states stars only, so a rejection or an unknown value stays unless it states some.
fn is_beyond_a_template(metadata: &PhotoMetadata) -> bool {
    metadata.rating.is_rejected() || metadata.raw_rating.is_some()
}

fn is_applied(document: &XmlElement, flag: PropertySpec) -> bool {
    property_texts(document, flag)
        .first()
        .is_none_or(|text| !matches!(text.trim().to_lowercase().as_str(), "false" | "0"))
}

fn stored_modes(document: &XmlElement) -> Vec<(FieldName, FieldMode)> {
    words_of_first_present(document, FIELD_MODES_PROPERTY, LEGACY_FIELD_MODES_PROPERTY)
        .iter()
        .filter_map(|word| {
            let (field, mode) = word.split_once('=')?;
            Some((FieldName::from_key(field)?, FieldMode::from_key(mode)?))
        })
        .collect()
}

fn cleared_keys(document: &XmlElement) -> Vec<String> {
    words_of_first_present(document, CLEARED_PROPERTY, LEGACY_CLEARED_PROPERTY)
}

fn words_of_first_present(
    document: &XmlElement,
    primary: PropertySpec,
    legacy: PropertySpec,
) -> Vec<String> {
    let words = words_of(document, primary);
    match words.is_empty() {
        true => words_of(document, legacy),
        false => words,
    }
}

fn words_of(document: &XmlElement, property: PropertySpec) -> Vec<String> {
    property_texts(document, property)
        .iter()
        .flat_map(|text| text.split_whitespace())
        .map(str::to_owned)
        .collect()
}

fn write_entries(document: &mut XmlElement, template: &MetadataTemplate) {
    let held = read_metadata(document);
    for field in FieldName::ALL {
        let property = property_of(field);
        match template.entries.iter().rfind(|entry| entry.field == field) {
            None => replace_property(document, property, None),
            Some(entry) if filled_value(&held, field).as_ref() == Some(&entry.value) => {}
            Some(entry) => replace_property(document, property, Some(texts_of(&entry.value))),
        }
    }
}

fn texts_of(value: &TemplateValue) -> Vec<String> {
    let texts = match value {
        TemplateValue::Text(text) => vec![text.clone()],
        TemplateValue::Number(number) => vec![number.to_string()],
        TemplateValue::List(items) => items.clone(),
    };
    texts
        .into_iter()
        .filter(|text| !text.trim().is_empty())
        .collect()
}

fn write_marks(document: &mut XmlElement, template: &MetadataTemplate) {
    let held = read_metadata(document);
    let rating = template.rating.map(|rating| rating.to_string());
    let label = template
        .label
        .map(|label| label.color().map_or("", color_label_name).to_owned());
    let tagged = template.tagged.map(|tagged| match tagged {
        true => "True".to_owned(),
        false => "False".to_owned(),
    });
    if rating.is_some() || !is_beyond_a_template(&held) {
        write_mark(document, RATING_PROPERTY, RATING_FLAG, rating);
    }
    if label.is_some() || held.raw_label.is_none() {
        write_mark(document, LABEL_PROPERTY, LABEL_FLAG, label);
    }
    write_mark(document, TAGGED_PROPERTY, TAG_FLAG, tagged);
}

fn write_mark(
    document: &mut XmlElement,
    property: PropertySpec,
    flag: PropertySpec,
    value: Option<String>,
) {
    let applies = match value.is_some() {
        true => "True",
        false => "False",
    };
    set_unless_held(document, flag, Some(applies.to_owned()));
    set_unless_held(document, property, value);
}

fn set_unless_held(document: &mut XmlElement, property: PropertySpec, value: Option<String>) {
    let held = property_texts(document, property);
    if value.as_ref().is_some_and(|value| held == [value.as_str()]) {
        return;
    }
    replace_property(document, property, value.map(|value| vec![value]));
}

fn write_photorig_properties(document: &mut XmlElement, template: &MetadataTemplate) {
    let modes: Vec<String> = template
        .entries
        .iter()
        .map(|entry| format!("{}={}", entry.field.as_key(), entry.mode.as_key()))
        .collect();
    set_unless_held(document, FIELD_MODES_PROPERTY, joined(&modes));
    set_unless_held(document, CLEARED_PROPERTY, joined(&cleared_by(template)));
    replace_property(document, LEGACY_FIELD_MODES_PROPERTY, None);
    replace_property(document, LEGACY_CLEARED_PROPERTY, None);
}

fn cleared_by(template: &MetadataTemplate) -> Vec<String> {
    let blank_fields = template
        .entries
        .iter()
        .filter(|entry| entry.value.is_blank())
        .map(|entry| entry.field.as_key());
    let cleared_marks = [
        (template.rating == Some(0), RATING_KEY),
        (template.label == Some(TemplateLabel::Cleared), LABEL_KEY),
        (template.tagged == Some(false), TAGGED_KEY),
    ];
    blank_fields
        .chain(
            cleared_marks
                .into_iter()
                .filter_map(|(is_cleared, key)| is_cleared.then_some(key)),
        )
        .map(str::to_owned)
        .collect()
}

fn joined(words: &[String]) -> Option<String> {
    (!words.is_empty()).then(|| words.join(" "))
}

fn write_contact_info(document: &mut XmlElement, template: &MetadataTemplate) -> Result<()> {
    if preserved_creator_contact_info(document) == template.preserved_xmp {
        return Ok(());
    }
    replace_property(document, CONTACT_INFO_PROPERTY, None);
    match &template.preserved_xmp {
        Some(fragment) => merge_preserved_fragment(document, fragment),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::MetadataFields;

    use super::*;

    #[test]
    fn importing_a_photomechanic_xmp_takes_only_the_fields_it_sets() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("PM_Metadata.XMP");
        let packet = crate::xmp::packet_for(&PhotoMetadata {
            fields: MetadataFields {
                city: Some("Stockholm".to_owned()),
                keywords: vec!["template".to_owned()],
                ..MetadataFields::default()
            },
            ..PhotoMetadata::default()
        });
        std::fs::write(&path, packet).unwrap();

        let template = import_photomechanic_template(&path, FieldMode::FillEmpty).unwrap();

        assert_eq!(
            template,
            MetadataTemplate {
                entries: vec![
                    TemplateEntry {
                        field: FieldName::Keywords,
                        mode: FieldMode::FillEmpty,
                        value: TemplateValue::List(vec!["template".to_owned()]),
                    },
                    TemplateEntry {
                        field: FieldName::City,
                        mode: FieldMode::FillEmpty,
                        value: TemplateValue::Text("Stockholm".to_owned()),
                    },
                ],
                ..MetadataTemplate::default()
            }
        );
    }
}
