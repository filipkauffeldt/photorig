use std::collections::BTreeMap;

use photorig_core::MetadataFields;
use photorig_meta::{
    FieldMode, FieldValue, MetadataTemplate, TemplateEntry, TemplateLabel, TemplateValue, fields,
};
use rune::TextEdit;

use crate::metadata::{Field, FoldedGroup, Marks, add_keyword, comma_separated};

const DESCRIPTION_FIELDS: [Field; 4] = [
    Field::Headline,
    Field::Description,
    Field::Keywords,
    Field::Title,
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EditorTab {
    #[default]
    Description,
    Credits,
    Location,
    EventAndJob,
    Categories,
    Rights,
    Contact,
    Accessibility,
    Marks,
}

impl EditorTab {
    pub(crate) const ALL: [EditorTab; 9] = [
        EditorTab::Description,
        EditorTab::Credits,
        EditorTab::Location,
        EditorTab::EventAndJob,
        EditorTab::Categories,
        EditorTab::Rights,
        EditorTab::Contact,
        EditorTab::Accessibility,
        EditorTab::Marks,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            EditorTab::Description => "Description",
            EditorTab::Credits => FoldedGroup::Credits.title(),
            EditorTab::Location => FoldedGroup::Location.title(),
            EditorTab::EventAndJob => FoldedGroup::EventAndJob.title(),
            EditorTab::Categories => FoldedGroup::Categories.title(),
            EditorTab::Rights => FoldedGroup::Rights.title(),
            EditorTab::Contact => FoldedGroup::Contact.title(),
            EditorTab::Accessibility => FoldedGroup::Accessibility.title(),
            EditorTab::Marks => "Marks",
        }
    }

    pub(crate) fn fields(self) -> &'static [Field] {
        match self {
            EditorTab::Description => &DESCRIPTION_FIELDS,
            EditorTab::Credits => FoldedGroup::Credits.fields(),
            EditorTab::Location => FoldedGroup::Location.fields(),
            EditorTab::EventAndJob => FoldedGroup::EventAndJob.fields(),
            EditorTab::Categories => FoldedGroup::Categories.fields(),
            EditorTab::Rights => FoldedGroup::Rights.fields(),
            EditorTab::Contact => FoldedGroup::Contact.fields(),
            EditorTab::Accessibility => FoldedGroup::Accessibility.fields(),
            EditorTab::Marks => &[],
        }
    }
}

fn editable_fields() -> impl Iterator<Item = Field> {
    EditorTab::ALL
        .into_iter()
        .flat_map(|tab| tab.fields().iter().copied())
}

#[derive(Clone)]
pub(crate) struct DraftRow {
    pub(crate) included: bool,
    pub(crate) mode: FieldMode,
    pub(crate) input: TextEdit,
    pub(crate) items: Vec<String>,
}

impl DraftRow {
    fn unticked(field: Field) -> Self {
        let mode = match field.takes_a_list() {
            true => FieldMode::Append,
            false => FieldMode::Replace,
        };
        Self {
            included: false,
            mode,
            input: TextEdit::new(""),
            items: Vec::new(),
        }
    }

    fn holding(field: Field, entry: &TemplateEntry) -> Self {
        let mut row = Self {
            included: true,
            mode: entry.mode,
            ..Self::unticked(field)
        };
        row.set_value(field, &entry.value);
        row
    }

    fn set_value(&mut self, field: Field, value: &TemplateValue) {
        let (text, items) = match (value, field.takes_a_list()) {
            (TemplateValue::List(items), true) => (String::new(), items.clone()),
            (TemplateValue::List(items), false) => (items.join(", "), Vec::new()),
            (TemplateValue::Text(text), true) => (String::new(), non_blank(text)),
            (TemplateValue::Text(text), false) => (text.clone(), Vec::new()),
            (TemplateValue::Number(number), _) => (number.to_string(), Vec::new()),
        };
        self.input = TextEdit::new(&text);
        self.items = items;
    }

    pub(crate) fn values(&self, field: Field) -> Vec<String> {
        match field.takes_a_list() {
            true => self.items_with_the_typed_one(),
            false => vec![self.input.text.clone()],
        }
    }

    fn template_value(&self, field: Field) -> TemplateValue {
        match field.takes_a_list() {
            true => TemplateValue::List(self.items_with_the_typed_one()),
            false => self.typed_value(field),
        }
    }

    // An imported urgency is a number, and the draft must not differ from what it was made of.
    fn typed_value(&self, field: Field) -> TemplateValue {
        let urgency = (field == Field::Urgency)
            .then(|| self.input.text.parse().ok())
            .flatten();
        urgency.map_or_else(
            || TemplateValue::Text(self.input.text.clone()),
            TemplateValue::Number,
        )
    }

    fn items_with_the_typed_one(&self) -> Vec<String> {
        let mut items = self.items.clone();
        for typed in comma_separated(&self.input.text) {
            add_keyword(&mut items, &typed);
        }
        items
    }

    pub(crate) fn add_typed_items(&mut self) {
        if self.input.text.is_empty() {
            return;
        }
        self.items = self.items_with_the_typed_one();
        self.input.replace_text("");
    }

    pub(crate) fn remove_item(&mut self, position: usize) {
        if position < self.items.len() {
            self.items.remove(position);
            self.included = true;
        }
    }
}

fn non_blank(text: &str) -> Vec<String> {
    match text.trim().is_empty() {
        true => Vec::new(),
        false => vec![text.to_owned()],
    }
}

#[derive(Clone)]
pub(crate) struct TemplateDraft {
    rows: BTreeMap<Field, DraftRow>,
    pub(crate) rating: Option<u8>,
    pub(crate) label: Option<TemplateLabel>,
    pub(crate) tagged: Option<bool>,
    pub(crate) name: Option<String>,
    preserved_xmp: Option<String>,
}

impl Default for TemplateDraft {
    fn default() -> Self {
        Self::of(&MetadataTemplate::default())
    }
}

impl TemplateDraft {
    pub(crate) fn of(template: &MetadataTemplate) -> Self {
        let rows = editable_fields()
            .map(|field| {
                let entry = template.entries.iter().rfind(|entry| entry.field == field);
                let row = entry.map_or_else(
                    || DraftRow::unticked(field),
                    |entry| DraftRow::holding(field, entry),
                );
                (field, row)
            })
            .collect::<BTreeMap<_, _>>();
        Self {
            rows,
            rating: template.rating,
            label: template.label,
            tagged: template.tagged,
            name: template.name.clone(),
            preserved_xmp: template.preserved_xmp.clone(),
        }
    }

    pub(crate) fn template(&self) -> MetadataTemplate {
        let entries = Field::ALL
            .into_iter()
            .filter_map(|field| {
                let row = self.row(field);
                row.included.then(|| TemplateEntry {
                    field,
                    mode: row.mode,
                    value: row.template_value(field),
                })
            })
            .collect();
        MetadataTemplate {
            name: self.name.clone(),
            entries,
            rating: self.rating,
            label: self.label,
            tagged: self.tagged,
            preserved_xmp: self.preserved_xmp.clone(),
        }
    }

    pub(crate) fn row(&self, field: Field) -> &DraftRow {
        self.rows.get(&field).expect("every editor field has a row")
    }

    pub(crate) fn row_mut(&mut self, field: Field) -> &mut DraftRow {
        self.rows
            .get_mut(&field)
            .expect("every editor field has a row")
    }

    pub(crate) fn add_all_typed_items(&mut self) {
        for (field, row) in &mut self.rows {
            if field.takes_a_list() {
                row.add_typed_items();
            }
        }
    }

    pub(crate) fn fill_from(&mut self, photo: &MetadataFields, marks: Marks) {
        for (&field, row) in &mut self.rows {
            let value = fields::value(photo, field).filter(|_| !fields::is_empty(photo, field));
            row.included = value.is_some();
            let shown = value.map_or_else(|| TemplateValue::blank_for(field), template_value);
            row.set_value(field, &shown);
        }
        self.rating = Some(marks.rating.stars()).filter(|&stars| stars > 0);
        self.label = marks.label.map(TemplateLabel::Color);
        self.tagged = marks.tagged.then_some(true);
    }
}

fn template_value(value: FieldValue) -> TemplateValue {
    match value {
        FieldValue::Text(text) => TemplateValue::Text(text),
        FieldValue::Number(number) => TemplateValue::Number(number),
        FieldValue::List(items) => TemplateValue::List(items),
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::{ColorLabel, Rating};

    use super::*;

    fn entry(field: Field, mode: FieldMode, value: TemplateValue) -> TemplateEntry {
        TemplateEntry { field, mode, value }
    }

    #[test]
    fn keeps_every_entry_and_the_contact_members_it_has_no_row_for() {
        let template = MetadataTemplate {
            name: Some("Match day".into()),
            entries: vec![
                entry(
                    Field::City,
                    FieldMode::FillEmpty,
                    TemplateValue::Text("Exampleton".into()),
                ),
                entry(
                    Field::Category,
                    FieldMode::Replace,
                    TemplateValue::Text("SPO".into()),
                ),
                entry(Field::Urgency, FieldMode::Replace, TemplateValue::Number(3)),
                entry(
                    Field::CreatorEmail,
                    FieldMode::FillEmpty,
                    TemplateValue::Text("desk@example.com".into()),
                ),
            ],
            rating: Some(2),
            preserved_xmp: Some("<contact/>".into()),
            ..MetadataTemplate::default()
        };

        assert_eq!(TemplateDraft::of(&template).template(), template);
    }

    #[test]
    fn an_item_still_being_typed_belongs_to_the_template() {
        let mut draft = TemplateDraft::default();
        let row = draft.row_mut(Field::Keywords);
        row.included = true;
        row.items = vec!["derby".into()];
        row.input.insert("fans, derby");

        let template = draft.template();

        assert_eq!(
            template.entries,
            [entry(
                Field::Keywords,
                FieldMode::Append,
                TemplateValue::List(vec!["derby".into(), "fans".into()]),
            )]
        );
    }

    #[test]
    fn filling_from_a_photo_ticks_exactly_what_the_photo_has() {
        let mut draft = TemplateDraft::default();
        draft.row_mut(Field::Headline).included = true;
        let photo = MetadataFields {
            city: Some("Exampleton".into()),
            persons_shown: vec!["Jane Doe".into()],
            title: Some("  ".into()),
            ..MetadataFields::default()
        };
        let marks = Marks {
            rating: Rating::new(3).unwrap(),
            label: Some(ColorLabel::Red),
            ..Marks::default()
        };

        draft.fill_from(&photo, marks);

        let template = draft.template();
        assert_eq!(
            template
                .entries
                .iter()
                .map(|entry| entry.field)
                .collect::<Vec<_>>(),
            [Field::City, Field::PersonsShown]
        );
        assert_eq!(template.rating, Some(3));
        assert_eq!(template.label, Some(TemplateLabel::Color(ColorLabel::Red)));
        assert_eq!(template.tagged, None);
    }
}
