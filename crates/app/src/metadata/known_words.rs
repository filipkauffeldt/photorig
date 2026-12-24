use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use photorig_meta::CodeReplacementTable;

const TYPOGRAPHIC_APOSTROPHE: char = '\u{2019}';
const WIDE_PUNCTUATION: [char; 10] = ['“', '”', '„', '«', '»', '‘', '‚', '–', '—', '…'];

#[derive(Default)]
pub(crate) struct KnownWords(HashSet<String>);

impl KnownWords {
    pub(crate) fn in_replacements(tables: &[CodeReplacementTable]) -> Self {
        let replacements = tables.iter().flat_map(|table| {
            (table.codes().into_iter())
                .filter_map(|code| table.lookup(code))
                .flatten()
        });
        Self(
            replacements
                .flat_map(|replacement| words(replacement))
                .map(|(_, word)| with_plain_apostrophes(word).into_owned())
                .collect(),
        )
    }

    pub(crate) fn ranges_in<'a>(
        &'a self,
        text: &'a str,
    ) -> impl Iterator<Item = Range<usize>> + 'a {
        words(text)
            .filter(|(_, word)| self.knows(word))
            .map(|(start, word)| start..start + word.len())
    }

    fn knows(&self, word: &str) -> bool {
        let word = with_plain_apostrophes(word);
        let owner = word.strip_suffix("'s");
        self.0.contains(word.as_ref()) || owner.is_some_and(|owner| self.0.contains(owner))
    }
}

fn words(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split(separates_words)
        .map(|piece| piece.trim_matches(is_apostrophe))
        .filter(|word| !word.is_empty())
        .map(|word| (word.as_ptr() as usize - text.as_ptr() as usize, word))
}

// why: splitting at punctuation rather than at non-letters keeps decomposed accents in their word.
fn separates_words(character: char) -> bool {
    let ascii_punctuation = character.is_ascii_punctuation() && character != '\'';
    ascii_punctuation || character.is_whitespace() || WIDE_PUNCTUATION.contains(&character)
}

fn is_apostrophe(character: char) -> bool {
    character == '\'' || character == TYPOGRAPHIC_APOSTROPHE
}

fn with_plain_apostrophes(word: &str) -> Cow<'_, str> {
    if word.contains(TYPOGRAPHIC_APOSTROPHE) {
        Cow::Owned(word.replace(TYPOGRAPHIC_APOSTROPHE, "'"))
    } else {
        Cow::Borrowed(word)
    }
}

#[cfg(test)]
mod tests {
    use photorig_meta::parse_code_replacement_file;

    use super::*;

    #[test]
    fn knows_whole_words_of_the_replacement_texts_and_their_possessives() {
        let table = parse_code_replacement_file("ln\tLinus Nordqvist-Ek\tO’Brien, Zoë\n");
        let known = KnownWords::in_replacements(&[table]);

        for (text, marked_as_known) in [
            ("Nordqvist", vec!["Nordqvist"]),
            ("(Nordqvist's)", vec!["Nordqvist's"]),
            ("Nordqvist’s", vec!["Nordqvist’s"]),
            ("‘Nordqvist’", vec!["Nordqvist"]),
            ("Nordqvist-Ek", vec!["Nordqvist", "Ek"]),
            ("O'Brien and Zoë", vec!["O'Brien", "Zoë"]),
            ("Nordqvists Nord nordqvist ln", vec![]),
        ] {
            let found: Vec<&str> = known.ranges_in(text).map(|range| &text[range]).collect();

            assert_eq!(found, marked_as_known, "{text}");
        }
    }
}
