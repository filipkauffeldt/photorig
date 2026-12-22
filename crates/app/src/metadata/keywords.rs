use std::collections::HashMap;

const MOST_SUGGESTIONS: usize = 8;

pub(crate) fn add_keyword(keywords: &mut Vec<String>, typed: &str) {
    let keyword = typed.trim();
    if keyword.is_empty() || keywords.iter().any(|existing| existing == keyword) {
        return;
    }
    keywords.push(keyword.to_owned());
}

pub(crate) fn count_keywords(counts: &mut HashMap<String, u32>, keywords: &[String]) {
    for (position, keyword) in keywords.iter().enumerate() {
        if keyword.trim().is_empty() || keywords[..position].contains(keyword) {
            continue;
        }
        *counts.entry(keyword.clone()).or_default() += 1;
    }
}

struct KeywordMatch<'a> {
    keyword: &'a str,
    lowercase: String,
    uses: u32,
    starts_keyword: bool,
}

pub(crate) fn suggest_keywords(
    typed: &str,
    own: &[String],
    counts: &HashMap<String, u32>,
    code_delimiter: char,
) -> Vec<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.starts_with(code_delimiter) || typed.starts_with('{') {
        return Vec::new();
    }
    let typed_lower = typed.to_lowercase();
    let own_lower: Vec<String> = own.iter().map(|keyword| keyword.to_lowercase()).collect();
    let mut matches: Vec<KeywordMatch> = counts
        .iter()
        .filter_map(|(keyword, &uses)| {
            let lowercase = keyword.to_lowercase();
            if own_lower.contains(&lowercase) {
                return None;
            }
            let starts_keyword = lowercase.starts_with(&typed_lower);
            let matches_a_word = starts_keyword
                || lowercase
                    .split_whitespace()
                    .any(|word| word.starts_with(&typed_lower));
            matches_a_word.then_some(KeywordMatch {
                keyword,
                lowercase,
                uses,
                starts_keyword,
            })
        })
        .collect();
    matches.sort_by(|first, second| {
        second
            .starts_keyword
            .cmp(&first.starts_keyword)
            .then_with(|| second.uses.cmp(&first.uses))
            .then_with(|| first.lowercase.cmp(&second.lowercase))
            .then_with(|| first.keyword.cmp(second.keyword))
    });
    matches.truncate(MOST_SUGGESTIONS);
    matches
        .into_iter()
        .map(|found| found.keyword.to_owned())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_a_trimmed_keyword_once() {
        let mut keywords = vec!["derby".to_owned()];

        for typed in [" fans ", "derby", "  "] {
            add_keyword(&mut keywords, typed);
        }

        assert_eq!(keywords, ["derby", "fans"]);
    }

    struct Case {
        typed: &'static str,
        entries: &'static [(&'static str, u32)],
        own: &'static [&'static str],
        delimiter: char,
        expected: &'static [&'static str],
    }

    #[test]
    fn suggests_keywords_in_the_documented_order() {
        let cases = [
            Case {
                typed: "",
                entries: &[("bus", 5)],
                own: &[],
                delimiter: '=',
                expected: &[],
            },
            Case {
                typed: "BU",
                entries: &[("Team Bus", 4)],
                own: &[],
                delimiter: '=',
                expected: &["Team Bus"],
            },
            Case {
                typed: "bu",
                entries: &[("team bus", 9), ("bus", 1), ("bus stop", 1)],
                own: &[],
                delimiter: '=',
                expected: &["bus", "bus stop", "team bus"],
            },
            Case {
                typed: "bu",
                entries: &[("bus", 1), ("bus stop", 5), ("team bus", 9)],
                own: &[],
                delimiter: '=',
                expected: &["bus stop", "bus", "team bus"],
            },
            Case {
                typed: "bu",
                entries: &[("Bus", 5), ("team bus", 3)],
                own: &["bus"],
                delimiter: '=',
                expected: &["team bus"],
            },
            Case {
                typed: "b",
                entries: &[
                    ("b1", 1),
                    ("b2", 2),
                    ("b3", 3),
                    ("b4", 4),
                    ("b5", 5),
                    ("b6", 6),
                    ("b7", 7),
                    ("b8", 8),
                    ("b9", 9),
                ],
                own: &[],
                delimiter: '=',
                expected: &["b9", "b8", "b7", "b6", "b5", "b4", "b3", "b2"],
            },
            Case {
                typed: "=t",
                entries: &[("=team=", 9), ("bus", 5)],
                own: &[],
                delimiter: '=',
                expected: &[],
            },
            Case {
                typed: "{f",
                entries: &[("{file}", 9), ("bus", 5)],
                own: &[],
                delimiter: '=',
                expected: &[],
            },
        ];

        for case in cases {
            let counts: HashMap<String, u32> = case
                .entries
                .iter()
                .map(|&(keyword, uses)| (keyword.to_owned(), uses))
                .collect();
            let own: Vec<String> = case
                .own
                .iter()
                .map(|keyword| (*keyword).to_owned())
                .collect();

            assert_eq!(
                suggest_keywords(case.typed, &own, &counts, case.delimiter),
                case.expected,
                "typed {:?}",
                case.typed
            );
        }
    }
}
