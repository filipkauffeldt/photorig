use photorig_core::MetadataFields;
use photorig_meta::{FieldValue, fields};

pub(crate) use photorig_meta::FieldName as Field;

const MOST_URGENT: u8 = 1;
const LEAST_URGENT: u8 = 8;

pub(crate) fn field_label(field: Field) -> &'static str {
    match field {
        Field::Description => "Caption",
        Field::Keywords => "Keywords",
        Field::Headline => "Headline",
        Field::Title => "Object name",
        Field::Creator => "Byline",
        Field::CreatorJobTitle => "Byline title",
        Field::CreditLine => "Credit",
        Field::Source => "Source",
        Field::CopyrightNotice => "Copyright",
        Field::DescriptionWriter => "Caption writer",
        Field::City => "City",
        Field::ProvinceState => "State / province",
        Field::Country => "Country",
        Field::CountryCode => "Country code",
        Field::Sublocation => "Location",
        Field::Event => "Event",
        Field::JobId => "Job id",
        Field::Instructions => "Instructions",
        Field::DateCreated => "Date created",
        Field::Category => "Category",
        Field::SupplementalCategories => "Supplemental categories",
        Field::Urgency => "Urgency",
        Field::PersonsShown => "Persons shown",
    }
}

pub(crate) fn field_slug(field: Field) -> &'static str {
    field.as_key()
}

pub(crate) fn is_multiline(field: Field) -> bool {
    matches!(field, Field::Description | Field::Instructions)
}

pub(crate) fn field_text(field: Field, metadata: &MetadataFields) -> String {
    fields::value(metadata, field).map_or_else(String::new, |value| value.as_text())
}

pub(crate) fn set_field_from_text(field: Field, metadata: &mut MetadataFields, typed: &str) {
    let value = match field {
        Field::Urgency => urgency_from_text(typed, metadata.urgency),
        _ if field.takes_a_list() => Some(FieldValue::List(comma_separated(typed))),
        _ => (!typed.is_empty()).then(|| FieldValue::Text(typed.to_owned())),
    };
    fields::set(metadata, field, value);
}

pub(crate) fn search_text_of(metadata: &MetadataFields) -> String {
    let lines: Vec<String> = Field::ALL
        .into_iter()
        .filter(|&field| is_searchable(field))
        .filter_map(|field| fields::value(metadata, field))
        .flat_map(searchable_lines)
        .collect();
    lines.join("\n").to_lowercase()
}

fn is_searchable(field: Field) -> bool {
    field != Field::Urgency
}

fn searchable_lines(value: FieldValue) -> Vec<String> {
    match value {
        FieldValue::Text(text) => vec![text],
        FieldValue::List(items) => items,
        FieldValue::Number(_) => Vec::new(),
    }
}

pub(super) fn changed_fields<'metadata>(
    before: &'metadata MetadataFields,
    after: &'metadata MetadataFields,
) -> impl Iterator<Item = Field> + 'metadata {
    Field::ALL
        .into_iter()
        .filter(|&field| fields::value(before, field) != fields::value(after, field))
}

pub(crate) fn comma_separated(typed: &str) -> Vec<String> {
    typed
        .split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .map(str::to_owned)
        .collect()
}

fn urgency_from_text(typed: &str, current: Option<u8>) -> Option<FieldValue> {
    let typed = typed.trim();
    let urgency = match typed.parse() {
        _ if typed.is_empty() => None,
        Ok(urgency) if (MOST_URGENT..=LEAST_URGENT).contains(&urgency) => Some(urgency),
        _ => current,
    };
    urgency.map(FieldValue::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_lists_as_comma_separated_text_and_empty_text_as_nothing() {
        let mut metadata = MetadataFields {
            city: Some("Leipzig".into()),
            ..MetadataFields::default()
        };

        set_field_from_text(Field::PersonsShown, &mut metadata, " Jane Doe, ,John Roe ");
        set_field_from_text(Field::City, &mut metadata, "");

        assert_eq!(metadata.persons_shown, ["Jane Doe", "John Roe"]);
        assert_eq!(metadata.city, None);
    }

    #[test]
    fn the_search_text_holds_every_text_field_in_lower_case_one_item_per_line() {
        let metadata = MetadataFields {
            description: Some("Away FANS".into()),
            keywords: vec!["Derby".into(), "team bus".into()],
            headline: Some("Late Winner".into()),
            city: Some("Göteborg".into()),
            credit_line: Some("Reuters".into()),
            persons_shown: vec!["Jane Doe".into()],
            urgency: Some(3),
            ..MetadataFields::default()
        };

        let text = search_text_of(&metadata);

        let lines: Vec<&str> = text.lines().collect();
        for wanted in [
            "away fans",
            "derby",
            "team bus",
            "late winner",
            "göteborg",
            "reuters",
            "jane doe",
        ] {
            assert!(lines.contains(&wanted), "{wanted:?} missing from {lines:?}");
        }
        assert!(!lines.contains(&"3"));
    }

    #[test]
    fn the_search_text_of_a_photo_without_fields_is_empty() {
        assert_eq!(search_text_of(&MetadataFields::default()), "");
    }
}
