use std::collections::BTreeSet;

use photorig_core::MetadataFields;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldName {
    Headline,
    Description,
    DescriptionWriter,
    Title,
    Keywords,
    Creator,
    CreatorJobTitle,
    CreditLine,
    Source,
    CopyrightNotice,
    Instructions,
    JobId,
    DateCreated,
    Sublocation,
    City,
    ProvinceState,
    Country,
    CountryCode,
    Category,
    SupplementalCategories,
    Urgency,
    Event,
    PersonsShown,
    UsageTerms,
    WebStatement,
    DigitalSourceType,
    CreatorAddress,
    CreatorCity,
    CreatorRegion,
    CreatorPostalCode,
    CreatorCountry,
    CreatorEmail,
    CreatorPhone,
    CreatorWebsite,
    AltText,
    ExtendedDescription,
}

impl FieldName {
    pub const ALL: [FieldName; 36] = [
        FieldName::Headline,
        FieldName::Description,
        FieldName::DescriptionWriter,
        FieldName::Title,
        FieldName::Keywords,
        FieldName::Creator,
        FieldName::CreatorJobTitle,
        FieldName::CreditLine,
        FieldName::Source,
        FieldName::CopyrightNotice,
        FieldName::Instructions,
        FieldName::JobId,
        FieldName::DateCreated,
        FieldName::Sublocation,
        FieldName::City,
        FieldName::ProvinceState,
        FieldName::Country,
        FieldName::CountryCode,
        FieldName::Category,
        FieldName::SupplementalCategories,
        FieldName::Urgency,
        FieldName::Event,
        FieldName::PersonsShown,
        FieldName::UsageTerms,
        FieldName::WebStatement,
        FieldName::DigitalSourceType,
        FieldName::CreatorAddress,
        FieldName::CreatorCity,
        FieldName::CreatorRegion,
        FieldName::CreatorPostalCode,
        FieldName::CreatorCountry,
        FieldName::CreatorEmail,
        FieldName::CreatorPhone,
        FieldName::CreatorWebsite,
        FieldName::AltText,
        FieldName::ExtendedDescription,
    ];

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "headline" => Some(FieldName::Headline),
            "description" => Some(FieldName::Description),
            "description_writer" => Some(FieldName::DescriptionWriter),
            "title" => Some(FieldName::Title),
            "keywords" => Some(FieldName::Keywords),
            "creator" => Some(FieldName::Creator),
            "creator_job_title" => Some(FieldName::CreatorJobTitle),
            "credit_line" => Some(FieldName::CreditLine),
            "source" => Some(FieldName::Source),
            "copyright_notice" => Some(FieldName::CopyrightNotice),
            "instructions" => Some(FieldName::Instructions),
            "job_id" => Some(FieldName::JobId),
            "date_created" => Some(FieldName::DateCreated),
            "sublocation" => Some(FieldName::Sublocation),
            "city" => Some(FieldName::City),
            "province_state" => Some(FieldName::ProvinceState),
            "country" => Some(FieldName::Country),
            "country_code" => Some(FieldName::CountryCode),
            "category" => Some(FieldName::Category),
            "supplemental_categories" => Some(FieldName::SupplementalCategories),
            "urgency" => Some(FieldName::Urgency),
            "event" => Some(FieldName::Event),
            "persons_shown" => Some(FieldName::PersonsShown),
            "usage_terms" => Some(FieldName::UsageTerms),
            "web_statement" => Some(FieldName::WebStatement),
            "digital_source_type" => Some(FieldName::DigitalSourceType),
            "creator_address" => Some(FieldName::CreatorAddress),
            "creator_city" => Some(FieldName::CreatorCity),
            "creator_region" => Some(FieldName::CreatorRegion),
            "creator_postal_code" => Some(FieldName::CreatorPostalCode),
            "creator_country" => Some(FieldName::CreatorCountry),
            "creator_email" => Some(FieldName::CreatorEmail),
            "creator_phone" => Some(FieldName::CreatorPhone),
            "creator_website" => Some(FieldName::CreatorWebsite),
            "alt_text" => Some(FieldName::AltText),
            "extended_description" => Some(FieldName::ExtendedDescription),
            _ => None,
        }
    }

    pub fn as_key(self) -> &'static str {
        match self {
            FieldName::Headline => "headline",
            FieldName::Description => "description",
            FieldName::DescriptionWriter => "description_writer",
            FieldName::Title => "title",
            FieldName::Keywords => "keywords",
            FieldName::Creator => "creator",
            FieldName::CreatorJobTitle => "creator_job_title",
            FieldName::CreditLine => "credit_line",
            FieldName::Source => "source",
            FieldName::CopyrightNotice => "copyright_notice",
            FieldName::Instructions => "instructions",
            FieldName::JobId => "job_id",
            FieldName::DateCreated => "date_created",
            FieldName::Sublocation => "sublocation",
            FieldName::City => "city",
            FieldName::ProvinceState => "province_state",
            FieldName::Country => "country",
            FieldName::CountryCode => "country_code",
            FieldName::Category => "category",
            FieldName::SupplementalCategories => "supplemental_categories",
            FieldName::Urgency => "urgency",
            FieldName::Event => "event",
            FieldName::PersonsShown => "persons_shown",
            FieldName::UsageTerms => "usage_terms",
            FieldName::WebStatement => "web_statement",
            FieldName::DigitalSourceType => "digital_source_type",
            FieldName::CreatorAddress => "creator_address",
            FieldName::CreatorCity => "creator_city",
            FieldName::CreatorRegion => "creator_region",
            FieldName::CreatorPostalCode => "creator_postal_code",
            FieldName::CreatorCountry => "creator_country",
            FieldName::CreatorEmail => "creator_email",
            FieldName::CreatorPhone => "creator_phone",
            FieldName::CreatorWebsite => "creator_website",
            FieldName::AltText => "alt_text",
            FieldName::ExtendedDescription => "extended_description",
        }
    }

    pub fn supports_append(self) -> bool {
        !matches!(
            self,
            FieldName::Urgency
                | FieldName::DateCreated
                | FieldName::CountryCode
                | FieldName::WebStatement
                | FieldName::DigitalSourceType
        )
    }

    pub fn takes_a_list(self) -> bool {
        matches!(
            self,
            FieldName::Keywords | FieldName::SupplementalCategories | FieldName::PersonsShown
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    Text(String),
    Number(u8),
    List(Vec<String>),
}

impl FieldValue {
    pub fn as_text(&self) -> String {
        match self {
            FieldValue::Text(text) => text.clone(),
            FieldValue::Number(number) => number.to_string(),
            FieldValue::List(items) => items.join(", "),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FieldSelection {
    fields: BTreeSet<FieldName>,
}

impl FieldSelection {
    pub fn all() -> Self {
        Self {
            fields: FieldName::ALL.into_iter().collect(),
        }
    }

    pub fn only(fields: &[FieldName]) -> Self {
        Self {
            fields: fields.iter().copied().collect(),
        }
    }

    pub fn contains(&self, field: FieldName) -> bool {
        self.fields.contains(&field)
    }
}

pub fn value(fields: &MetadataFields, name: FieldName) -> Option<FieldValue> {
    match name {
        FieldName::Headline => fields.headline.clone().map(FieldValue::Text),
        FieldName::Description => fields.description.clone().map(FieldValue::Text),
        FieldName::DescriptionWriter => fields.description_writer.clone().map(FieldValue::Text),
        FieldName::Title => fields.title.clone().map(FieldValue::Text),
        FieldName::Keywords => list_or_none(&fields.keywords),
        FieldName::Creator => fields.creator.clone().map(FieldValue::Text),
        FieldName::CreatorJobTitle => fields.creator_job_title.clone().map(FieldValue::Text),
        FieldName::CreditLine => fields.credit_line.clone().map(FieldValue::Text),
        FieldName::Source => fields.source.clone().map(FieldValue::Text),
        FieldName::CopyrightNotice => fields.copyright_notice.clone().map(FieldValue::Text),
        FieldName::Instructions => fields.instructions.clone().map(FieldValue::Text),
        FieldName::JobId => fields.job_id.clone().map(FieldValue::Text),
        FieldName::DateCreated => fields.date_created.clone().map(FieldValue::Text),
        FieldName::Sublocation => fields.sublocation.clone().map(FieldValue::Text),
        FieldName::City => fields.city.clone().map(FieldValue::Text),
        FieldName::ProvinceState => fields.province_state.clone().map(FieldValue::Text),
        FieldName::Country => fields.country.clone().map(FieldValue::Text),
        FieldName::CountryCode => fields.country_code.clone().map(FieldValue::Text),
        FieldName::Category => fields.category.clone().map(FieldValue::Text),
        FieldName::SupplementalCategories => list_or_none(&fields.supplemental_categories),
        FieldName::Urgency => fields.urgency.map(FieldValue::Number),
        FieldName::Event => fields.event.clone().map(FieldValue::Text),
        FieldName::PersonsShown => list_or_none(&fields.persons_shown),
        FieldName::UsageTerms => fields.usage_terms.clone().map(FieldValue::Text),
        FieldName::WebStatement => fields.web_statement.clone().map(FieldValue::Text),
        FieldName::DigitalSourceType => fields.digital_source_type.clone().map(FieldValue::Text),
        FieldName::CreatorAddress => fields.creator_address.clone().map(FieldValue::Text),
        FieldName::CreatorCity => fields.creator_city.clone().map(FieldValue::Text),
        FieldName::CreatorRegion => fields.creator_region.clone().map(FieldValue::Text),
        FieldName::CreatorPostalCode => fields.creator_postal_code.clone().map(FieldValue::Text),
        FieldName::CreatorCountry => fields.creator_country.clone().map(FieldValue::Text),
        FieldName::CreatorEmail => fields.creator_email.clone().map(FieldValue::Text),
        FieldName::CreatorPhone => fields.creator_phone.clone().map(FieldValue::Text),
        FieldName::CreatorWebsite => fields.creator_website.clone().map(FieldValue::Text),
        FieldName::AltText => fields.alt_text.clone().map(FieldValue::Text),
        FieldName::ExtendedDescription => fields.extended_description.clone().map(FieldValue::Text),
    }
}

pub fn set(fields: &mut MetadataFields, name: FieldName, new_value: Option<FieldValue>) {
    match name {
        FieldName::Headline => fields.headline = text(new_value),
        FieldName::Description => fields.description = text(new_value),
        FieldName::DescriptionWriter => fields.description_writer = text(new_value),
        FieldName::Title => fields.title = text(new_value),
        FieldName::Keywords => fields.keywords = list(new_value),
        FieldName::Creator => fields.creator = text(new_value),
        FieldName::CreatorJobTitle => fields.creator_job_title = text(new_value),
        FieldName::CreditLine => fields.credit_line = text(new_value),
        FieldName::Source => fields.source = text(new_value),
        FieldName::CopyrightNotice => fields.copyright_notice = text(new_value),
        FieldName::Instructions => fields.instructions = text(new_value),
        FieldName::JobId => fields.job_id = text(new_value),
        FieldName::DateCreated => fields.date_created = text(new_value),
        FieldName::Sublocation => fields.sublocation = text(new_value),
        FieldName::City => fields.city = text(new_value),
        FieldName::ProvinceState => fields.province_state = text(new_value),
        FieldName::Country => fields.country = text(new_value),
        FieldName::CountryCode => fields.country_code = text(new_value),
        FieldName::Category => fields.category = text(new_value),
        FieldName::SupplementalCategories => fields.supplemental_categories = list(new_value),
        FieldName::Urgency => fields.urgency = number(new_value),
        FieldName::Event => fields.event = text(new_value),
        FieldName::PersonsShown => fields.persons_shown = list(new_value),
        FieldName::UsageTerms => fields.usage_terms = text(new_value),
        FieldName::WebStatement => fields.web_statement = text(new_value),
        FieldName::DigitalSourceType => fields.digital_source_type = text(new_value),
        FieldName::CreatorAddress => fields.creator_address = text(new_value),
        FieldName::CreatorCity => fields.creator_city = text(new_value),
        FieldName::CreatorRegion => fields.creator_region = text(new_value),
        FieldName::CreatorPostalCode => fields.creator_postal_code = text(new_value),
        FieldName::CreatorCountry => fields.creator_country = text(new_value),
        FieldName::CreatorEmail => fields.creator_email = text(new_value),
        FieldName::CreatorPhone => fields.creator_phone = text(new_value),
        FieldName::CreatorWebsite => fields.creator_website = text(new_value),
        FieldName::AltText => fields.alt_text = text(new_value),
        FieldName::ExtendedDescription => fields.extended_description = text(new_value),
    }
}

pub fn is_empty(fields: &MetadataFields, name: FieldName) -> bool {
    match value(fields, name) {
        None => true,
        Some(FieldValue::Text(text)) => text.trim().is_empty(),
        Some(FieldValue::List(items)) => items.is_empty(),
        Some(FieldValue::Number(_)) => false,
    }
}

fn list_or_none(items: &[String]) -> Option<FieldValue> {
    (!items.is_empty()).then(|| FieldValue::List(items.to_vec()))
}

fn text(value: Option<FieldValue>) -> Option<String> {
    value.map(|value| value.as_text())
}

fn number(value: Option<FieldValue>) -> Option<u8> {
    match value {
        Some(FieldValue::Number(number)) => Some(number),
        Some(FieldValue::Text(text)) => text.trim().parse().ok(),
        _ => None,
    }
}

fn list(value: Option<FieldValue>) -> Vec<String> {
    match value {
        Some(FieldValue::List(items)) => items,
        Some(FieldValue::Text(text)) if !text.trim().is_empty() => vec![text],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_and_read_back_every_field_exactly() {
        for name in FieldName::ALL {
            let field_value = if name.takes_a_list() {
                FieldValue::List(vec!["one".to_owned(), "two".to_owned()])
            } else if name == FieldName::Urgency {
                FieldValue::Number(3)
            } else {
                FieldValue::Text("value".to_owned())
            };
            let mut fields = MetadataFields::default();
            set(&mut fields, name, Some(field_value.clone()));
            assert_eq!(value(&fields, name), Some(field_value), "{name:?}");
        }
    }

    #[test]
    fn clearing_a_field_restores_the_default() {
        let mut fields = MetadataFields::default();
        set(
            &mut fields,
            FieldName::City,
            Some(FieldValue::Text("Göteborg".to_owned())),
        );
        set(&mut fields, FieldName::Urgency, Some(FieldValue::Number(3)));
        set(&mut fields, FieldName::City, None);
        set(&mut fields, FieldName::Urgency, None);
        assert_eq!(fields, MetadataFields::default());
    }

    #[test]
    fn field_keys_round_trip_through_from_key() {
        for name in FieldName::ALL {
            assert_eq!(FieldName::from_key(name.as_key()), Some(name));
        }
        assert_eq!(FieldName::from_key("nope"), None);
    }

    #[test]
    fn a_blank_text_field_is_empty_but_a_number_is_not() {
        let mut fields = MetadataFields::default();
        set(
            &mut fields,
            FieldName::City,
            Some(FieldValue::Text("  ".to_owned())),
        );
        assert!(is_empty(&fields, FieldName::City));
        set(&mut fields, FieldName::Urgency, Some(FieldValue::Number(0)));
        assert!(!is_empty(&fields, FieldName::Urgency));
    }
}
