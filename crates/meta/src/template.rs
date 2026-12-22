use std::path::Path;

use photorig_core::{ColorLabel, MetadataFields};
use serde::{Deserialize, Serialize};

use crate::codes::CodeReplacementSet;
use crate::contact::{shown_members_of, without_shown_members};
use crate::error::{MetaError, Result};
use crate::expand::expand_codes_then_variables;
use crate::fields::{self, FieldName, FieldValue};
use crate::paths::is_xmp_path;
use crate::photomechanic::import_photomechanic_template;
use crate::variables::ExpansionContext;
use crate::xmp::property_of;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FieldMode {
    Replace,
    FillEmpty,
    Append,
}

impl FieldMode {
    pub const ALL: [FieldMode; 3] = [FieldMode::Replace, FieldMode::FillEmpty, FieldMode::Append];

    pub fn as_key(self) -> &'static str {
        match self {
            FieldMode::Replace => "replace",
            FieldMode::FillEmpty => "fill-empty",
            FieldMode::Append => "append",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.as_key() == key)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TemplateValue {
    List(Vec<String>),
    Number(u8),
    Text(String),
}

impl TemplateValue {
    pub fn blank_for(field: FieldName) -> Self {
        match field.takes_a_list() {
            true => TemplateValue::List(Vec::new()),
            false => TemplateValue::Text(String::new()),
        }
    }

    pub fn is_blank(&self) -> bool {
        match self {
            TemplateValue::Text(text) => text.trim().is_empty(),
            TemplateValue::Number(_) => false,
            TemplateValue::List(items) => items.iter().all(|item| item.trim().is_empty()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TemplateLabel {
    #[serde(rename = "none")]
    Cleared,
    #[serde(untagged)]
    Color(ColorLabel),
}

impl TemplateLabel {
    pub fn color(self) -> Option<ColorLabel> {
        match self {
            TemplateLabel::Cleared => None,
            TemplateLabel::Color(label) => Some(label),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplateEntry {
    pub field: FieldName,
    pub mode: FieldMode,
    pub value: TemplateValue,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MetadataTemplate {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "entry", default)]
    pub entries: Vec<TemplateEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<TemplateLabel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tagged: Option<bool>,
    /// The members of `CreatorContactInfo` that are no [`FieldName`], as that structure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preserved_xmp: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateApplication {
    pub fields: MetadataFields,
    pub overwritten: MetadataFields,
    pub unresolved: Vec<String>,
    pub rating: Option<u8>,
    pub label: Option<TemplateLabel>,
    pub tagged: Option<bool>,
    pub preserved_xmp: Option<String>,
}

impl MetadataTemplate {
    pub fn from_fields(fields: &MetadataFields, mode: FieldMode) -> Self {
        let mut entries = Vec::new();
        for field in FieldName::ALL {
            let Some(value) = template_value_of(fields::value(fields, field)) else {
                continue;
            };
            if value.is_blank() {
                continue;
            }
            entries.push(TemplateEntry { field, mode, value });
        }
        MetadataTemplate {
            entries,
            ..MetadataTemplate::default()
        }
    }

    pub fn to_toml(&self) -> Result<String> {
        toml::to_string_pretty(self).map_err(|failure| MetaError::TemplateInvalid {
            path: String::new(),
            message: failure.to_string(),
        })
    }

    pub fn from_toml(text: &str) -> Result<Self> {
        let mut template: Self =
            toml::from_str(text).map_err(|failure| MetaError::TemplateInvalid {
                path: String::new(),
                message: failure.to_string(),
            })?;
        template.lift_contact_fields_out_of_preserved_xmp();
        Ok(template)
    }

    // Templates used to keep the whole contact structure in `preserved_xmp`.
    fn lift_contact_fields_out_of_preserved_xmp(&mut self) {
        let Some(structure) = self.preserved_xmp.take() else {
            return;
        };
        for (member, text) in shown_members_of(&structure) {
            let field = contact_field(member);
            if self.entries.iter().all(|entry| entry.field != field) {
                self.entries.push(TemplateEntry {
                    field,
                    mode: FieldMode::Replace,
                    value: TemplateValue::Text(text),
                });
            }
        }
        self.preserved_xmp = without_shown_members(&structure);
    }
}

fn contact_field(member: &str) -> FieldName {
    FieldName::ALL
        .into_iter()
        .find(|&field| property_of(field).local_name() == member)
        .expect("every shown contact member is a field")
}

pub fn load_template_file(path: &Path) -> Result<MetadataTemplate> {
    let text = std::fs::read_to_string(path).map_err(|failure| MetaError::TemplateInvalid {
        path: path.display().to_string(),
        message: failure.to_string(),
    })?;
    MetadataTemplate::from_toml(&text).map_err(|failure| match failure {
        MetaError::TemplateInvalid { message, .. } => MetaError::TemplateInvalid {
            path: path.display().to_string(),
            message,
        },
        other => other,
    })
}

pub fn load_template(path: &Path) -> Result<MetadataTemplate> {
    if is_xmp_path(path) {
        import_photomechanic_template(path, FieldMode::Replace)
    } else {
        load_template_file(path)
    }
}

pub fn apply_template(
    template: &MetadataTemplate,
    target: &MetadataFields,
    context: &ExpansionContext,
    codes: Option<&CodeReplacementSet>,
) -> TemplateApplication {
    let mut fields = target.clone();
    let mut overwritten = MetadataFields::default();
    let mut unresolved = Vec::new();
    for entry in &template.entries {
        let expanded = expand_template_value(&entry.value, context, codes);
        extend_unique(&mut unresolved, &expanded.unresolved);
        let new_value = match clears_the_field(entry) {
            true => None,
            false => match combined_value(entry, expanded.field_value, &fields) {
                Some(combined) => Some(combined),
                None => continue,
            },
        };
        fields::set(
            &mut overwritten,
            entry.field,
            fields::value(&fields, entry.field),
        );
        fields::set(&mut fields, entry.field, new_value);
    }
    TemplateApplication {
        fields,
        overwritten,
        unresolved,
        rating: template.rating,
        label: template.label,
        tagged: template.tagged,
        preserved_xmp: template.preserved_xmp.clone(),
    }
}

fn clears_the_field(entry: &TemplateEntry) -> bool {
    entry.mode == FieldMode::Replace && entry.value.is_blank()
}

fn combined_value(
    entry: &TemplateEntry,
    expanded: Option<FieldValue>,
    current: &MetadataFields,
) -> Option<FieldValue> {
    match entry.mode {
        FieldMode::Replace => expanded,
        FieldMode::FillEmpty => {
            if !fields::is_empty(current, entry.field) {
                return None;
            }
            expanded
        }
        FieldMode::Append => append_value(expanded, current, entry.field),
    }
}

fn append_value(
    expanded: Option<FieldValue>,
    current: &MetadataFields,
    field: FieldName,
) -> Option<FieldValue> {
    let expanded = expanded?;
    if field.takes_a_list() {
        let mut items = match fields::value(current, field) {
            Some(FieldValue::List(existing)) => existing,
            _ => Vec::new(),
        };
        for item in expanded_items(&expanded) {
            if !items.contains(&item) {
                items.push(item);
            }
        }
        return Some(FieldValue::List(items));
    }
    let existing = match fields::value(current, field) {
        Some(FieldValue::Text(existing)) if !existing.trim().is_empty() => existing,
        _ => return Some(expanded),
    };
    let addition = expanded.as_text();
    if addition.trim().is_empty() {
        return None;
    }
    Some(FieldValue::Text(format!("{existing} {addition}")))
}

fn expanded_items(value: &FieldValue) -> Vec<String> {
    match value {
        FieldValue::List(items) => items.clone(),
        other => {
            let text = other.as_text();
            if text.trim().is_empty() {
                Vec::new()
            } else {
                vec![text]
            }
        }
    }
}

struct ExpandedTemplateValue {
    field_value: Option<FieldValue>,
    unresolved: Vec<String>,
}

fn expand_template_value(
    value: &TemplateValue,
    context: &ExpansionContext,
    codes: Option<&CodeReplacementSet>,
) -> ExpandedTemplateValue {
    let (texts, is_list, is_number) = match value {
        TemplateValue::List(items) => (items.clone(), true, false),
        TemplateValue::Text(text) => (vec![text.clone()], false, false),
        TemplateValue::Number(number) => (vec![number.to_string()], false, true),
    };
    let mut expanded_texts = Vec::new();
    let mut unresolved = Vec::new();
    for text in texts {
        let outcome = expand_codes_then_variables(&text, context, codes);
        extend_unique(&mut unresolved, &outcome.unresolved);
        expanded_texts.push(outcome.text);
    }
    let field_value = if is_number {
        expanded_texts
            .first()
            .and_then(|text| text.parse().ok())
            .map(FieldValue::Number)
    } else if is_list {
        let items: Vec<String> = expanded_texts
            .into_iter()
            .filter(|text| !text.trim().is_empty())
            .collect();
        (!items.is_empty()).then_some(FieldValue::List(items))
    } else {
        let text = expanded_texts.into_iter().next().unwrap_or_default();
        (!text.trim().is_empty()).then_some(FieldValue::Text(text))
    };
    ExpandedTemplateValue {
        field_value,
        unresolved,
    }
}

fn template_value_of(value: Option<FieldValue>) -> Option<TemplateValue> {
    match value {
        Some(FieldValue::Text(text)) => Some(TemplateValue::Text(text)),
        Some(FieldValue::Number(number)) => Some(TemplateValue::Number(number)),
        Some(FieldValue::List(items)) => Some(TemplateValue::List(items)),
        None => None,
    }
}

fn extend_unique(target: &mut Vec<String>, additions: &[String]) {
    for addition in additions {
        if !target.contains(addition) {
            target.push(addition.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template_context() -> ExpansionContext {
        ExpansionContext {
            file_name: Some("_DSC8330.NEF".to_owned()),
            capture_time: Some("2026-11-04T19:00:00".to_owned()),
            fields: Some(MetadataFields {
                city: Some("Göteborg".to_owned()),
                ..MetadataFields::default()
            }),
            ..ExpansionContext::default()
        }
    }

    fn codes() -> CodeReplacementSet {
        CodeReplacementSet::merged(
            &[crate::codes::parse_code_replacement_file(
                "gbg\tGAIS\nname\tAda Lind",
            )],
            None,
            None,
        )
    }

    #[test]
    fn saves_and_loads_a_template_as_toml() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some("Shot by =name=".to_owned()),
                keywords: vec!["football".to_owned(), "la liga".to_owned()],
                urgency: Some(3),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let text = template.to_toml().unwrap();
        assert_eq!(MetadataTemplate::from_toml(&text).unwrap(), template);
        assert!(text.contains("field = \"description\""));
        assert!(text.contains("mode = \"replace\""));
        assert!(text.contains("value = 3"));
    }

    #[test]
    fn apply_expands_codes_and_variables_before_replacing() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some("=name= at {city}, {date}".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let application = apply_template(
            &template,
            &MetadataFields {
                description: Some("old".to_owned()),
                ..MetadataFields::default()
            },
            &template_context(),
            Some(&codes()),
        );
        assert_eq!(
            application.fields.description.as_deref(),
            Some("Ada Lind at Göteborg, 2026-11-04")
        );
        assert!(application.unresolved.is_empty());
        assert_eq!(application.overwritten.description.as_deref(), Some("old"));
    }

    #[test]
    fn replace_mode_leaves_fields_the_template_does_not_set() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                city: Some("Stockholm".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let application = apply_template(
            &template,
            &MetadataFields {
                city: Some("Göteborg".to_owned()),
                instructions: Some("Keep me".to_owned()),
                ..MetadataFields::default()
            },
            &ExpansionContext::default(),
            None,
        );
        assert_eq!(application.fields.city.as_deref(), Some("Stockholm"));
        assert_eq!(application.fields.instructions.as_deref(), Some("Keep me"));
    }

    #[test]
    fn fill_empty_mode_only_fills_blank_fields() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                city: Some("Stockholm".to_owned()),
                headline: Some("Template headline".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::FillEmpty,
        );
        let application = apply_template(
            &template,
            &MetadataFields {
                city: Some("Göteborg".to_owned()),
                ..MetadataFields::default()
            },
            &ExpansionContext::default(),
            None,
        );
        assert_eq!(application.fields.city.as_deref(), Some("Göteborg"));
        assert_eq!(
            application.fields.headline.as_deref(),
            Some("Template headline")
        );
        assert!(application.overwritten.headline.is_none());
        assert!(application.overwritten.city.is_none());
    }

    #[test]
    fn append_mode_appends_keywords_without_duplicates() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                keywords: vec!["football".to_owned(), "la liga".to_owned()],
                ..MetadataFields::default()
            },
            FieldMode::Append,
        );
        let application = apply_template(
            &template,
            &MetadataFields {
                keywords: vec!["la liga".to_owned(), "sweden".to_owned()],
                ..MetadataFields::default()
            },
            &ExpansionContext::default(),
            None,
        );
        assert_eq!(
            application.fields.keywords,
            ["la liga", "sweden", "football"]
        );
    }

    #[test]
    fn append_mode_joins_text_fields_with_a_single_space() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some("more words".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::Append,
        );
        let application = apply_template(
            &template,
            &MetadataFields {
                description: Some("existing words".to_owned()),
                ..MetadataFields::default()
            },
            &ExpansionContext::default(),
            None,
        );
        assert_eq!(
            application.fields.description.as_deref(),
            Some("existing words more words")
        );
    }

    #[test]
    fn unresolved_tokens_are_reported() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some("=nope= {nosuch}".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let application = apply_template(
            &template,
            &MetadataFields::default(),
            &ExpansionContext::default(),
            Some(&codes()),
        );
        assert_eq!(application.unresolved, ["=nope=", "{nosuch}"]);
    }

    #[test]
    fn a_ticked_empty_field_clears_it_when_replacing() {
        let template = MetadataTemplate {
            entries: vec![
                TemplateEntry {
                    field: FieldName::City,
                    mode: FieldMode::Replace,
                    value: TemplateValue::blank_for(FieldName::City),
                },
                TemplateEntry {
                    field: FieldName::Keywords,
                    mode: FieldMode::Replace,
                    value: TemplateValue::blank_for(FieldName::Keywords),
                },
            ],
            ..MetadataTemplate::default()
        };
        let target = MetadataFields {
            city: Some("Göteborg".to_owned()),
            keywords: vec!["football".to_owned()],
            headline: Some("Kept".to_owned()),
            ..MetadataFields::default()
        };

        let application = apply_template(&template, &target, &ExpansionContext::default(), None);

        assert_eq!(application.fields.city, None);
        assert!(application.fields.keywords.is_empty());
        assert_eq!(application.fields.headline.as_deref(), Some("Kept"));
        assert_eq!(application.overwritten.city.as_deref(), Some("Göteborg"));
    }

    #[test]
    fn an_empty_field_changes_nothing_when_filling_or_appending() {
        for mode in [FieldMode::FillEmpty, FieldMode::Append] {
            let template = MetadataTemplate {
                entries: vec![TemplateEntry {
                    field: FieldName::City,
                    mode,
                    value: TemplateValue::blank_for(FieldName::City),
                }],
                ..MetadataTemplate::default()
            };
            let target = MetadataFields {
                city: Some("Göteborg".to_owned()),
                ..MetadataFields::default()
            };

            let application =
                apply_template(&template, &target, &ExpansionContext::default(), None);

            assert_eq!(application.fields, target, "{mode:?}");
        }
    }

    #[test]
    fn a_value_that_expands_to_nothing_leaves_the_field_alone() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                city: Some("{headline}".to_owned()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let target = MetadataFields {
            city: Some("Göteborg".to_owned()),
            ..MetadataFields::default()
        };
        let context = ExpansionContext {
            fields: Some(target.clone()),
            ..ExpansionContext::default()
        };

        let application = apply_template(&template, &target, &context, None);

        assert_eq!(application.fields, target);
    }

    #[test]
    fn a_toml_template_keeps_its_name_marks_and_cleared_marks() {
        let template = MetadataTemplate {
            name: Some("Match day".to_owned()),
            entries: vec![TemplateEntry {
                field: FieldName::Keywords,
                mode: FieldMode::Append,
                value: TemplateValue::blank_for(FieldName::Keywords),
            }],
            rating: Some(0),
            label: Some(TemplateLabel::Cleared),
            tagged: Some(false),
            ..MetadataTemplate::default()
        };

        let text = template.to_toml().unwrap();

        assert_eq!(MetadataTemplate::from_toml(&text).unwrap(), template);
        assert!(text.contains("label = \"none\""));
    }

    #[test]
    fn a_toml_template_with_a_colour_label_reads_as_before() {
        let template = MetadataTemplate::from_toml("label = \"Red\"").unwrap();

        assert_eq!(template.label, Some(TemplateLabel::Color(ColorLabel::Red)));
    }
}
