use std::ops::Range;

use photorig_core::MetadataFields;
use photorig_meta::{FieldValue, fields};

use super::field::Field;

const EXCERPT_CONTEXT_CHARACTERS: usize = 22;
const ELLIPSIS: &str = "…";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FindIn {
    #[default]
    Caption,
    Headline,
    Keywords,
    AllTextFields,
}

impl FindIn {
    pub(crate) const CHOICES: [FindIn; 4] = [
        FindIn::Caption,
        FindIn::Headline,
        FindIn::Keywords,
        FindIn::AllTextFields,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            FindIn::Caption => "Caption",
            FindIn::Headline => "Headline",
            FindIn::Keywords => "Keywords",
            FindIn::AllTextFields => "All text fields",
        }
    }

    fn fields(self) -> Vec<Field> {
        match self {
            FindIn::Caption => vec![Field::Description],
            FindIn::Headline => vec![Field::Headline],
            FindIn::Keywords => vec![Field::Keywords],
            FindIn::AllTextFields => Field::ALL
                .into_iter()
                .filter(|&field| holds_text(field))
                .collect(),
        }
    }
}

fn holds_text(field: Field) -> bool {
    !matches!(field, Field::Urgency | Field::DigitalSourceType)
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Needle<'text> {
    pub(crate) text: &'text str,
    pub(crate) match_case: bool,
    pub(crate) whole_word: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Occurrence {
    pub(crate) field: Field,
    pub(crate) item: usize,
    pub(crate) range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Excerpt {
    pub(crate) text: String,
    pub(crate) highlight: Range<usize>,
}

pub(crate) fn occurrences_in(
    metadata: &MetadataFields,
    scope: FindIn,
    needle: Needle,
) -> Vec<Occurrence> {
    if needle.text.is_empty() {
        return Vec::new();
    }
    let mut found = Vec::new();
    for field in scope.fields() {
        for (item, text) in items_of(metadata, field).iter().enumerate() {
            let in_item = ranges_of_matches(text, needle)
                .into_iter()
                .map(|range| Occurrence { field, item, range });
            found.extend(in_item);
        }
    }
    found
}

pub(crate) fn ranges_ignoring_case(text: &str, query: &str) -> Vec<Range<usize>> {
    let needle = Needle {
        text: query,
        match_case: false,
        whole_word: false,
    };
    match query.is_empty() {
        true => Vec::new(),
        false => ranges_of_matches(text, needle),
    }
}

pub(crate) fn item_text(metadata: &MetadataFields, field: Field, item: usize) -> Option<String> {
    items_of(metadata, field).into_iter().nth(item)
}

pub(crate) fn field_rank(scope: FindIn, field: Field) -> usize {
    scope
        .fields()
        .iter()
        .position(|&searched| searched == field)
        .unwrap_or(0)
}

pub(crate) fn replacing_one(
    metadata: &MetadataFields,
    occurrence: &Occurrence,
    replacement: &str,
) -> MetadataFields {
    let mut items = items_of(metadata, occurrence.field);
    if let Some(text) = items.get_mut(occurrence.item) {
        text.replace_range(occurrence.range.clone(), replacement);
    }
    with_items(metadata, occurrence.field, items)
}

pub(crate) fn replacing_every_match(
    metadata: &MetadataFields,
    scope: FindIn,
    needle: Needle,
    replacement: &str,
) -> MetadataFields {
    let mut replaced = metadata.clone();
    for field in scope.fields() {
        let items = items_of(metadata, field)
            .iter()
            .map(|text| replacing_in_text(text, needle, replacement))
            .collect();
        replaced = with_items(&replaced, field, items);
    }
    replaced
}

pub(crate) fn excerpt_around(text: &str, range: Range<usize>) -> Excerpt {
    let start = characters_back(text, range.start, EXCERPT_CONTEXT_CHARACTERS);
    let end = characters_forward(text, range.end, EXCERPT_CONTEXT_CHARACTERS);
    let lead = if start > 0 { ELLIPSIS } else { "" };
    let trail = if end < text.len() { ELLIPSIS } else { "" };
    let before = on_one_line(&text[start..range.start]);
    let found = on_one_line(&text[range.clone()]);
    let after = on_one_line(&text[range.end..end]);
    let highlight_start = lead.len() + before.len();
    Excerpt {
        highlight: highlight_start..highlight_start + found.len(),
        text: format!("{lead}{before}{found}{after}{trail}"),
    }
}

fn on_one_line(text: &str) -> String {
    text.replace(['\n', '\r'], " ")
}

fn characters_back(text: &str, from: usize, count: usize) -> usize {
    text[..from]
        .char_indices()
        .rev()
        .nth(count - 1)
        .map_or(0, |(offset, _)| offset)
}

fn characters_forward(text: &str, from: usize, count: usize) -> usize {
    text[from..]
        .char_indices()
        .nth(count)
        .map_or(text.len(), |(offset, _)| from + offset)
}

fn items_of(metadata: &MetadataFields, field: Field) -> Vec<String> {
    match fields::value(metadata, field) {
        Some(FieldValue::Text(text)) => vec![text],
        Some(FieldValue::List(items)) => items,
        Some(FieldValue::Number(_)) | None => Vec::new(),
    }
}

fn with_items(metadata: &MetadataFields, field: Field, items: Vec<String>) -> MetadataFields {
    let mut changed = metadata.clone();
    let kept: Vec<String> = items
        .into_iter()
        .map(|item| match field.takes_a_list() {
            true => item.trim().to_owned(),
            false => item,
        })
        .filter(|item| !item.is_empty())
        .collect();
    let value = match (field.takes_a_list(), kept.is_empty()) {
        (_, true) => None,
        (true, false) => Some(FieldValue::List(kept)),
        (false, false) => kept.into_iter().next().map(FieldValue::Text),
    };
    fields::set(&mut changed, field, value);
    changed
}

fn replacing_in_text(text: &str, needle: Needle, replacement: &str) -> String {
    let mut replaced = String::with_capacity(text.len());
    let mut copied_up_to = 0;
    for range in ranges_of_matches(text, needle) {
        replaced.push_str(&text[copied_up_to..range.start]);
        replaced.push_str(replacement);
        copied_up_to = range.end;
    }
    replaced.push_str(&text[copied_up_to..]);
    replaced
}

fn ranges_of_matches(text: &str, needle: Needle) -> Vec<Range<usize>> {
    let wanted: Vec<char> = needle.text.chars().collect();
    let mut ranges = Vec::new();
    let mut next_start = 0;
    for (start, _) in text.char_indices() {
        if start < next_start {
            continue;
        }
        let Some(end) = end_of_match_at(text, start, &wanted, needle.match_case) else {
            continue;
        };
        if needle.whole_word && !stands_alone(text, start..end) {
            continue;
        }
        ranges.push(start..end);
        next_start = end;
    }
    ranges
}

fn end_of_match_at(text: &str, start: usize, wanted: &[char], match_case: bool) -> Option<usize> {
    let mut end = start;
    let mut rest = text[start..].chars();
    for &expected in wanted {
        let actual = rest.next()?;
        if !same_character(actual, expected, match_case) {
            return None;
        }
        end += actual.len_utf8();
    }
    Some(end)
}

fn same_character(actual: char, expected: char, match_case: bool) -> bool {
    match match_case {
        true => actual == expected,
        false => actual == expected || actual.to_lowercase().eq(expected.to_lowercase()),
    }
}

fn stands_alone(text: &str, range: Range<usize>) -> bool {
    let first = text[range.clone()].chars().next();
    let last = text[range.clone()].chars().next_back();
    let before = text[..range.start].chars().next_back();
    let after = text[range.end..].chars().next();
    let free_before =
        !first.is_some_and(is_word_character) || !before.is_some_and(is_word_character);
    let free_after = !last.is_some_and(is_word_character) || !after.is_some_and(is_word_character);
    free_before && free_after
}

fn is_word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

#[cfg(test)]
mod tests {
    use super::*;

    fn needle(text: &str) -> Needle<'_> {
        Needle {
            text,
            match_case: false,
            whole_word: false,
        }
    }

    fn captioned(caption: &str) -> MetadataFields {
        MetadataFields {
            description: Some(caption.to_owned()),
            ..MetadataFields::default()
        }
    }

    fn ranges(text: &str, needle: Needle) -> Vec<Range<usize>> {
        ranges_of_matches(text, needle)
    }

    #[test]
    fn finds_every_match_ignoring_case_by_default() {
        assert_eq!(
            ranges("Jane jane JANE", needle("jane")),
            [0..4, 5..9, 10..14]
        );
    }

    #[test]
    fn match_case_skips_other_spellings() {
        let exact = Needle {
            match_case: true,
            ..needle("jane")
        };

        assert_eq!(ranges("Jane jane JANE", exact), vec![5..9]);
    }

    #[test]
    fn whole_word_skips_matches_inside_longer_words() {
        let whole = Needle {
            whole_word: true,
            ..needle("doe")
        };

        assert_eq!(
            ranges("Doe, Doey and doe_x and doe.", whole),
            [0..3, 24..27]
        );
    }

    #[test]
    fn matches_do_not_overlap() {
        assert_eq!(ranges("aaaa", needle("aa")), [0..2, 2..4]);
    }

    #[test]
    fn finds_text_that_changes_length_when_lowercased() {
        assert_eq!(ranges("Åre ÅRE", needle("åre")), [0..4, 5..9]);
    }

    #[test]
    fn caption_scope_ignores_the_other_fields() {
        let metadata = MetadataFields {
            headline: Some("Jane".into()),
            keywords: vec!["Jane".into()],
            ..captioned("Jane scores")
        };

        let found = occurrences_in(&metadata, FindIn::Caption, needle("jane"));

        assert_eq!(
            found,
            [Occurrence {
                field: Field::Description,
                item: 0,
                range: 0..4
            }]
        );
    }

    #[test]
    fn keyword_matches_are_inside_each_keyword() {
        let metadata = MetadataFields {
            keywords: vec!["Jane Doe".into(), "derby".into(), "Jane".into()],
            ..MetadataFields::default()
        };

        let found = occurrences_in(&metadata, FindIn::Keywords, needle("jane"));

        let places: Vec<(usize, Range<usize>)> = found
            .into_iter()
            .map(|occurrence| (occurrence.item, occurrence.range))
            .collect();
        assert_eq!(places, [(0, 0..4), (2, 0..4)]);
    }

    #[test]
    fn all_text_fields_reach_every_text_field_but_not_urgency() {
        let metadata = MetadataFields {
            city: Some("Doe City".into()),
            creator: Some("Jane Doe".into()),
            persons_shown: vec!["Doe".into()],
            urgency: Some(3),
            ..MetadataFields::default()
        };

        let found = occurrences_in(&metadata, FindIn::AllTextFields, needle("doe"));

        let fields: Vec<Field> = found.iter().map(|occurrence| occurrence.field).collect();
        assert_eq!(fields, [Field::Creator, Field::City, Field::PersonsShown]);
        assert!(occurrences_in(&metadata, FindIn::AllTextFields, needle("3")).is_empty());
    }

    #[test]
    fn replacing_one_match_leaves_the_others() {
        let metadata = captioned("Doh and Doh");
        let found = occurrences_in(&metadata, FindIn::Caption, needle("doh"));

        let replaced = replacing_one(&metadata, &found[1], "Doe");

        assert_eq!(replaced.description.as_deref(), Some("Doh and Doe"));
    }

    #[test]
    fn replacing_every_match_edits_each_keyword_and_drops_emptied_ones() {
        let metadata = MetadataFields {
            keywords: vec!["derby".into(), "team".into(), "derby win".into()],
            ..MetadataFields::default()
        };

        let replaced = replacing_every_match(&metadata, FindIn::Keywords, needle("derby"), "");

        assert_eq!(replaced.keywords, ["team", "win"]);
    }

    #[test]
    fn a_text_field_emptied_by_replacing_is_cleared() {
        let metadata = captioned("Doh");

        let replaced = replacing_every_match(&metadata, FindIn::Caption, needle("doh"), "");

        assert_eq!(replaced.description, None);
    }

    #[test]
    fn the_excerpt_marks_the_match_and_cuts_long_context_with_ellipses() {
        let text = "Supporters of the home side including Jane Doh (23) pose by the stands after the match";
        let start = text.find("Jane Doh").unwrap();

        let excerpt = excerpt_around(text, start..start + 8);

        assert_eq!(&excerpt.text[excerpt.highlight.clone()], "Jane Doh");
        assert!(excerpt.text.starts_with('…') && excerpt.text.ends_with('…'));
    }

    #[test]
    fn a_short_text_is_shown_whole_on_one_line() {
        let excerpt = excerpt_around("Jane\nDoh", 5..8);

        assert_eq!(excerpt.text, "Jane Doh");
        assert_eq!(&excerpt.text[excerpt.highlight], "Doh");
    }
}
