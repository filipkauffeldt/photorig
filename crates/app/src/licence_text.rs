use std::sync::LazyLock;

use regex::Regex;

pub(crate) fn reflowed_for_reading(licence_text: &str) -> String {
    let paragraphs: Vec<String> = paragraphs_of(licence_text)
        .iter()
        .map(|lines| join_hard_wrapped_lines(lines))
        .collect();
    paragraphs.join("\n\n")
}

fn paragraphs_of(licence_text: &str) -> Vec<Vec<&str>> {
    let mut paragraphs: Vec<Vec<&str>> = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for line in licence_text.lines().map(str::trim) {
        match line.is_empty() {
            true if !current.is_empty() => paragraphs.push(std::mem::take(&mut current)),
            true => {}
            false => current.push(line),
        }
    }
    if !current.is_empty() {
        paragraphs.push(current);
    }
    paragraphs
}

fn join_hard_wrapped_lines(lines: &[&str]) -> String {
    let mut joined = String::new();
    let mut previous: Option<&str> = None;
    for &line in lines {
        let separator = match previous {
            None => "",
            Some(earlier) if starts_its_own_line(earlier, line) => "\n",
            Some(_) => " ",
        };
        joined.push_str(separator);
        joined.push_str(line);
        previous = Some(line);
    }
    joined
}

const LONGEST_HEADING: usize = 40;

fn starts_its_own_line(previous: &str, line: &str) -> bool {
    is_a_rule(previous)
        || is_a_heading(previous)
        || is_a_rule(line)
        || is_a_list_item(line)
        || is_a_copyright_line(line)
}

fn is_a_heading(line: &str) -> bool {
    line.len() <= LONGEST_HEADING
        && line.chars().any(char::is_alphabetic)
        && !line.chars().any(char::is_lowercase)
}

fn is_a_rule(line: &str) -> bool {
    line.chars().all(|character| "-=*_#~".contains(character))
}

fn is_a_list_item(line: &str) -> bool {
    static LIST_MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(?:[-*•]|\d{1,3}[.)]|\([0-9A-Za-z]{1,4}\)|[A-Za-z][.)])\s")
            .expect("the list marker pattern is valid")
    });
    LIST_MARKER.is_match(line)
}

fn is_a_copyright_line(line: &str) -> bool {
    line.to_lowercase().starts_with("copyright")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_hard_wrapped_lines_into_paragraphs() {
        let text = "Permission is hereby granted, free of charge,\n  to any person obtaining a copy\n\n\nTHE SOFTWARE IS PROVIDED \"AS IS\"";

        assert_eq!(
            reflowed_for_reading(text),
            "Permission is hereby granted, free of charge, to any person obtaining a copy\n\nTHE SOFTWARE IS PROVIDED \"AS IS\""
        );
    }

    #[test]
    fn keeps_list_items_on_their_own_lines() {
        let text = "conditions are met:\n1. Redistributions of source code\n   must retain\n(b) Binaries must\n- Neither the name";

        assert_eq!(
            reflowed_for_reading(text),
            "conditions are met:\n1. Redistributions of source code must retain\n(b) Binaries must\n- Neither the name"
        );
    }

    #[test]
    fn a_short_heading_in_capitals_keeps_its_own_line() {
        let text = "PREAMBLE\nThe goals of the Open Font License\nare to stimulate";

        assert_eq!(
            reflowed_for_reading(text),
            "PREAMBLE\nThe goals of the Open Font License are to stimulate"
        );
    }

    #[test]
    fn keeps_each_copyright_line_and_underlined_titles() {
        let text = "Copyright (c) 2016 Alex Crichton\nCopyright (c) 2017 The Tokio Authors\n\nSIL OPEN FONT LICENSE\n-----------\nPREAMBLE";

        assert_eq!(
            reflowed_for_reading(text),
            "Copyright (c) 2016 Alex Crichton\nCopyright (c) 2017 The Tokio Authors\n\nSIL OPEN FONT LICENSE\n-----------\nPREAMBLE"
        );
    }
}
