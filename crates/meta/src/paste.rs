use photorig_core::MetadataFields;

use crate::fields::{self, FieldName, FieldSelection};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasteOutcome {
    pub fields: MetadataFields,
    pub overwritten: MetadataFields,
}

pub fn copy_metadata(source: &MetadataFields, selection: &FieldSelection) -> MetadataFields {
    let mut copied = MetadataFields::default();
    for field in FieldName::ALL {
        if !selection.contains(field) {
            continue;
        }
        fields::set(&mut copied, field, fields::value(source, field));
    }
    copied
}

pub fn paste_metadata(
    copied: &MetadataFields,
    target: &MetadataFields,
    selection: &FieldSelection,
) -> PasteOutcome {
    let mut fields = target.clone();
    let mut overwritten = MetadataFields::default();
    for field in FieldName::ALL {
        if !selection.contains(field) {
            continue;
        }
        fields::set(&mut overwritten, field, fields::value(target, field));
        fields::set(&mut fields, field, fields::value(copied, field));
    }
    PasteOutcome {
        fields,
        overwritten,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fields::FieldValue;

    fn source_fields() -> MetadataFields {
        MetadataFields {
            headline: Some("FCB 2–1 Sevilla".to_owned()),
            description: Some("Lewandowski scores".to_owned()),
            keywords: vec!["football".to_owned()],
            city: Some("Barcelona".to_owned()),
            urgency: Some(3),
            creator_email: Some("desk@example.com".to_owned()),
            ..MetadataFields::default()
        }
    }

    fn target_fields() -> MetadataFields {
        MetadataFields {
            headline: Some("Old headline".to_owned()),
            instructions: Some("Keep me".to_owned()),
            keywords: vec!["sweden".to_owned()],
            urgency: Some(1),
            ..MetadataFields::default()
        }
    }

    #[test]
    fn copy_takes_only_the_selected_fields() {
        let selection = FieldSelection::only(&[FieldName::Headline, FieldName::City]);
        let copied = copy_metadata(&source_fields(), &selection);
        assert_eq!(copied.headline.as_deref(), Some("FCB 2–1 Sevilla"));
        assert_eq!(copied.city.as_deref(), Some("Barcelona"));
        assert!(copied.description.is_none());
        assert!(copied.keywords.is_empty());
        assert!(copied.urgency.is_none());
    }

    #[test]
    fn the_default_selection_copies_every_field() {
        let copied = copy_metadata(&source_fields(), &FieldSelection::all());
        assert_eq!(copied, source_fields());
    }

    #[test]
    fn paste_overwrites_the_selected_fields_and_reports_what_was_overwritten() {
        let selection = FieldSelection::only(&[FieldName::Headline, FieldName::Keywords]);
        let copied = copy_metadata(&source_fields(), &selection);
        let outcome = paste_metadata(&copied, &target_fields(), &selection);
        assert_eq!(outcome.fields.headline.as_deref(), Some("FCB 2–1 Sevilla"));
        assert_eq!(outcome.fields.keywords, ["football"]);
        assert_eq!(outcome.fields.instructions.as_deref(), Some("Keep me"));
        assert_eq!(
            outcome.overwritten.headline.as_deref(),
            Some("Old headline")
        );
        assert_eq!(outcome.overwritten.keywords, ["sweden"]);
        assert!(outcome.overwritten.instructions.is_none());
    }

    #[test]
    fn pasting_the_overwritten_snapshot_back_restores_the_target_exactly() {
        let selection = FieldSelection::only(&[FieldName::Headline, FieldName::Keywords]);
        let copied = copy_metadata(&source_fields(), &selection);
        let outcome = paste_metadata(&copied, &target_fields(), &selection);
        let undone = paste_metadata(&outcome.overwritten, &outcome.fields, &selection).fields;
        assert_eq!(undone, target_fields());
    }

    #[test]
    fn a_full_selection_paste_is_fully_undoable() {
        let selection = FieldSelection::all();
        let copied = copy_metadata(&source_fields(), &selection);
        let outcome = paste_metadata(&copied, &target_fields(), &selection);
        let undone = paste_metadata(&outcome.overwritten, &outcome.fields, &selection).fields;
        assert_eq!(undone, target_fields());
    }

    #[test]
    fn an_absent_copied_field_clears_the_target_field() {
        let selection = FieldSelection::only(&[FieldName::City]);
        let copied = MetadataFields::default();
        let outcome = paste_metadata(&copied, &target_fields(), &selection);
        assert_eq!(outcome.fields.city, None);
        let undone = paste_metadata(&outcome.overwritten, &outcome.fields, &selection).fields;
        assert_eq!(undone, target_fields());
    }

    #[test]
    fn a_number_field_round_trips_through_copy_and_paste() {
        let selection = FieldSelection::only(&[FieldName::Urgency]);
        let copied = copy_metadata(&source_fields(), &selection);
        assert_eq!(
            fields::value(&copied, FieldName::Urgency),
            Some(FieldValue::Number(3))
        );
        let outcome = paste_metadata(&copied, &target_fields(), &selection);
        assert_eq!(
            fields::value(&outcome.fields, FieldName::Urgency),
            Some(FieldValue::Number(3))
        );
    }
}
