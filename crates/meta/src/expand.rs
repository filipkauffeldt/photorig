use std::ops::Range;

use crate::codes::{
    CodeReplacementSet, ReplacedRange, expand_code_replacements, map_caret_through,
};
use crate::variables::{ExpansionContext, expand_variables};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExpansionOutcome {
    pub text: String,
    pub unknown_codes: Vec<String>,
    pub unknown_variables: Vec<String>,
    pub unresolved: Vec<String>,
    pub code_edits: Vec<ReplacedRange>,
    pub variable_edits: Vec<ReplacedRange>,
}

pub fn expand_codes_then_variables(
    text: &str,
    context: &ExpansionContext,
    codes: Option<&CodeReplacementSet>,
) -> ExpansionOutcome {
    let code_expansion = match codes {
        Some(set) => {
            let resolve_token = |token: &str| expand_variables(token, context).text;
            expand_code_replacements(text, set, Some(&resolve_token))
        }
        None => crate::codes::CodeExpansion {
            text: text.to_owned(),
            unknown_codes: Vec::new(),
            edits: Vec::new(),
        },
    };
    let variable_expansion = expand_variables(&code_expansion.text, context);
    let delimiter = codes.map(|set| set.delimiter()).unwrap_or('=');
    let mut unresolved = code_expansion
        .unknown_codes
        .iter()
        .map(|code| format!("{delimiter}{code}{delimiter}"))
        .collect::<Vec<String>>();
    unresolved.extend(
        variable_expansion
            .unknown_variables
            .iter()
            .map(|name| format!("{{{name}}}")),
    );
    ExpansionOutcome {
        text: variable_expansion.text,
        unknown_codes: code_expansion.unknown_codes,
        unknown_variables: variable_expansion.unknown_variables,
        unresolved,
        code_edits: code_expansion.edits,
        variable_edits: variable_expansion.edits,
    }
}

pub fn token_ranges(text: &str, code_delimiter: char) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut position = 0;
    while let Some(character) = text[position..].chars().next() {
        let token_end = match character {
            '{' => variable_end(text, position),
            _ if character == code_delimiter => code_end(text, position, code_delimiter),
            _ => None,
        };
        let next = token_end.unwrap_or(position + character.len_utf8());
        ranges.extend(token_end.map(|end| position..end));
        position = next;
    }
    ranges
}

fn variable_end(text: &str, open: usize) -> Option<usize> {
    let inside = &text[open + 1..];
    let close = inside.find(['{', '}', '\r', '\n'])?;
    (close > 0 && inside[close..].starts_with('}')).then_some(open + 1 + close + 1)
}

fn code_end(text: &str, open: usize, delimiter: char) -> Option<usize> {
    let inside = &text[open + delimiter.len_utf8()..];
    let close =
        inside.find(|character: char| character == delimiter || character.is_whitespace())?;
    let is_a_code = close > 0 && inside[close..].starts_with(delimiter);
    is_a_code.then_some(open + delimiter.len_utf8() + close + delimiter.len_utf8())
}

pub fn map_caret_through_expansion(position: usize, outcome: &ExpansionOutcome) -> usize {
    map_caret_through(position, &[&outcome.code_edits, &outcome.variable_edits])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codes::parse_code_replacement_file;

    #[test]
    fn expands_variables_inside_a_code_before_lookup_and_in_the_replacement_after() {
        let months = parse_code_replacement_file("July\tJulio\nmydate\t{day} {monthname} {year4}");
        let set = CodeReplacementSet::merged(&[months], None, None);
        let context = ExpansionContext {
            capture_time: Some("2024-07-06T12:00:00".to_owned()),
            ..ExpansionContext::default()
        };
        let outcome =
            expand_codes_then_variables("={monthname}= on =mydate=", &context, Some(&set));
        assert_eq!(outcome.text, "Julio on 6 July 2024");
        assert!(outcome.unknown_codes.is_empty());
        assert!(outcome.unknown_variables.is_empty());
    }

    #[test]
    fn reports_unknown_codes_and_variables_together_with_delimiters_intact() {
        let set = CodeReplacementSet::merged(
            &[parse_code_replacement_file("wc8\tAlex Ovechkin")],
            None,
            None,
        );
        let outcome = expand_codes_then_variables(
            "=nope= {nosuch}",
            &ExpansionContext::default(),
            Some(&set),
        );
        assert_eq!(outcome.text, "=nope= {nosuch}");
        assert_eq!(outcome.unknown_codes, ["nope"]);
        assert_eq!(outcome.unknown_variables, ["nosuch"]);
        assert_eq!(outcome.unresolved, ["=nope=", "{nosuch}"]);
    }

    #[test]
    fn marks_variables_and_codes_where_they_stand() {
        let text = "{date:%Y%m%d} Ö =fce= in {city}, a = b and 2=2 {} {open =no pe=";

        let marked: Vec<&str> = token_ranges(text, '=')
            .into_iter()
            .map(|range| &text[range])
            .collect();

        assert_eq!(marked, ["{date:%Y%m%d}", "=fce=", "{city}"]);
    }

    #[test]
    fn without_codes_only_variables_expand() {
        let context = ExpansionContext {
            file_name: Some("a.jpg".to_owned()),
            ..ExpansionContext::default()
        };
        let outcome = expand_codes_then_variables("=t1= {filename}", &context, None);
        assert_eq!(outcome.text, "=t1= a.jpg");
        assert!(outcome.unknown_codes.is_empty());
        assert!(outcome.unresolved.is_empty());
    }
}
