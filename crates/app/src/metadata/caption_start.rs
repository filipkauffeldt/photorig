use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::problem::Problem;

const LEADING_DATE_PATTERN: &str = r"\d{6}(\d{2})?";

static ENDS_IN_A_SEPARATOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[\s\p{P}\p{S}]\z").expect("the separator pattern is valid"));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RuleKind {
    Text,
    Pattern,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredRule {
    kind: RuleKind,
    value: String,
}

#[derive(Debug, Clone)]
enum Matcher {
    Text,
    Pattern(Regex),
    Invalid(regex::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(from = "StoredRule", into = "StoredRule")]
pub(crate) struct CaptionStartRule {
    kind: RuleKind,
    value: String,
    matcher: Matcher,
}

impl CaptionStartRule {
    pub(crate) fn new(kind: RuleKind, value: impl Into<String>) -> Self {
        let value = value.into();
        let matcher = compile(kind, &value);
        Self {
            kind,
            value,
            matcher,
        }
    }

    pub(crate) fn kind(&self) -> RuleKind {
        self.kind
    }

    pub(crate) fn value(&self) -> &str {
        &self.value
    }

    pub(crate) fn problem(&self) -> Option<Problem> {
        match &self.matcher {
            Matcher::Invalid(error) => Some(Problem::new("Invalid pattern", error.to_string())),
            Matcher::Text | Matcher::Pattern(_) => None,
        }
    }

    fn length_skipped_at_start_of(&self, caption_rest: &str) -> Option<usize> {
        let match_length = self.match_length_at_start_of(caption_rest)?;
        let (matched, following) = caption_rest.split_at(match_length);
        let counts = !matched.is_empty() && ends_at_a_word_boundary(matched, following);
        counts.then(|| caption_rest.len() - following.trim_start().len())
    }

    fn match_length_at_start_of(&self, caption_rest: &str) -> Option<usize> {
        match &self.matcher {
            Matcher::Text => caption_rest
                .starts_with(&self.value)
                .then_some(self.value.len()),
            Matcher::Pattern(regex) => regex
                .find(caption_rest)
                .filter(|found| found.start() == 0)
                .map(|found| found.end()),
            Matcher::Invalid(_) => None,
        }
    }
}

fn compile(kind: RuleKind, value: &str) -> Matcher {
    match kind {
        RuleKind::Text => Matcher::Text,
        RuleKind::Pattern => match Regex::new(value) {
            Ok(regex) => Matcher::Pattern(regex),
            Err(error) => Matcher::Invalid(error),
        },
    }
}

fn ends_at_a_word_boundary(matched: &str, following: &str) -> bool {
    following.chars().next().is_none_or(char::is_whitespace)
        || ENDS_IN_A_SEPARATOR.is_match(matched)
}

impl PartialEq for CaptionStartRule {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && self.value == other.value
    }
}

impl From<StoredRule> for CaptionStartRule {
    fn from(stored: StoredRule) -> Self {
        Self::new(stored.kind, stored.value)
    }
}

impl From<CaptionStartRule> for StoredRule {
    fn from(rule: CaptionStartRule) -> Self {
        Self {
            kind: rule.kind,
            value: rule.value,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CaptionPreview {
    pub(crate) skipped: String,
    pub(crate) rest: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct CaptionStartRules(Vec<CaptionStartRule>);

impl Default for CaptionStartRules {
    fn default() -> Self {
        Self(vec![CaptionStartRule::new(
            RuleKind::Pattern,
            LEADING_DATE_PATTERN,
        )])
    }
}

impl CaptionStartRules {
    pub(crate) fn new(rules: impl IntoIterator<Item = CaptionStartRule>) -> Self {
        Self(rules.into_iter().collect())
    }

    pub(crate) fn in_order(&self) -> &[CaptionStartRule] {
        &self.0
    }

    pub(crate) fn add_blank_rule(&mut self) {
        self.0.push(CaptionStartRule::new(RuleKind::Text, ""));
    }

    pub(crate) fn remove(&mut self, position: usize) {
        if position < self.0.len() {
            self.0.remove(position);
        }
    }

    pub(crate) fn change_kind(&mut self, position: usize, kind: RuleKind) {
        if let Some(rule) = self.0.get_mut(position) {
            *rule = CaptionStartRule::new(kind, std::mem::take(&mut rule.value));
        }
    }

    pub(crate) fn change_value(&mut self, position: usize, value: &str) {
        if let Some(rule) = self.0.get_mut(position) {
            *rule = CaptionStartRule::new(rule.kind, value);
        }
    }

    pub(crate) fn caret_position(&self, caption: &str) -> usize {
        let mut position = 0;
        while let Some(skipped) = self.longest_skip_at_start_of(&caption[position..]) {
            position += skipped;
        }
        position
    }

    pub(crate) fn preview_of(&self, caption: &str) -> CaptionPreview {
        let (skipped, rest) = caption.split_at(self.caret_position(caption));
        CaptionPreview {
            skipped: on_one_line(skipped),
            rest: on_one_line(rest),
        }
    }

    fn longest_skip_at_start_of(&self, caption_rest: &str) -> Option<usize> {
        self.0
            .iter()
            .filter_map(|rule| rule.length_skipped_at_start_of(caption_rest))
            .max()
    }
}

fn on_one_line(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\r', '\n', '\t'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(value: &str) -> CaptionStartRule {
        CaptionStartRule::new(RuleKind::Text, value)
    }

    fn pattern(value: &str) -> CaptionStartRule {
        CaptionStartRule::new(RuleKind::Pattern, value)
    }

    fn after_the_caret(rules: impl IntoIterator<Item = CaptionStartRule>, caption: &str) -> &str {
        &caption[CaptionStartRules::new(rules).caret_position(caption)..]
    }

    fn date_then_exclusive() -> [CaptionStartRule; 2] {
        [pattern(r"\d{6}(\d{2})?"), text("EXCLUSIVE:")]
    }

    #[test]
    fn the_default_rule_skips_a_leading_date_of_six_or_eight_digits_and_its_spaces() {
        let rules = CaptionStartRules::default();

        assert_eq!(rules.caret_position("20261201 Fans arrive"), 9);
        assert_eq!(rules.caret_position("261201 Fans arrive"), 7);
        assert_eq!(rules.caret_position("20261201   Fans"), 11);
        assert_eq!(rules.caret_position("20261201\n\tFans"), 10);
        assert_eq!(rules.caret_position("20261201"), 8);
        assert_eq!(rules.caret_position("20261201   "), 11);
    }

    #[test]
    fn the_default_rule_leaves_any_other_caption_alone() {
        let rules = CaptionStartRules::default();

        for caption in [
            "",
            "Fans arrive",
            "12345 x",
            "2026120 x",
            "202612010 x",
            "20261201x",
            "20261201: x",
            "2026-12-01 x",
            " 20261201 x",
            "Fans 20261201 x",
            "åäöåäö",
        ] {
            assert_eq!(rules.caret_position(caption), 0, "{caption:?}");
        }
    }

    #[test]
    fn without_rules_the_caret_goes_to_the_start() {
        assert_eq!(after_the_caret([], "20261201 Fans"), "20261201 Fans");
    }

    #[test]
    fn a_text_rule_matches_exactly_that_text_with_its_case() {
        let rules = [text("EXCLUSIVE:")];

        assert_eq!(after_the_caret(rules.clone(), "EXCLUSIVE: Fans"), "Fans");
        assert_eq!(
            after_the_caret(rules.clone(), "Exclusive: Fans"),
            "Exclusive: Fans"
        );
        assert_eq!(
            after_the_caret(rules, "An EXCLUSIVE: Fans"),
            "An EXCLUSIVE: Fans"
        );
    }

    #[test]
    fn a_text_rule_is_not_read_as_a_pattern() {
        let rules = [text(r"\d{8}")];

        assert_eq!(after_the_caret(rules.clone(), r"\d{8} Fans"), "Fans");
        assert_eq!(after_the_caret(rules, "20261201 Fans"), "20261201 Fans");
    }

    #[test]
    fn a_pattern_matches_only_at_the_start_without_being_anchored_by_hand() {
        for rule in [
            pattern("ab|cd"),
            pattern("^(ab|cd)"),
            pattern("(?x) ab | cd # either"),
        ] {
            assert_eq!(after_the_caret([rule.clone()], "cd Fans"), "Fans");
            assert_eq!(after_the_caret([rule], "x cd Fans"), "x cd Fans");
        }
    }

    #[test]
    fn a_multiline_pattern_still_matches_only_at_the_start_of_the_caption() {
        let rules = [pattern("(?m)^cd")];

        assert_eq!(after_the_caret(rules, "x\ncd Fans"), "x\ncd Fans");
    }

    #[test]
    fn rules_stack_in_whichever_order_the_prefixes_come() {
        for caption in ["20261201 EXCLUSIVE: Fans", "EXCLUSIVE: 20261201 Fans"] {
            assert_eq!(after_the_caret(date_then_exclusive(), caption), "Fans");
        }
        assert_eq!(
            after_the_caret(date_then_exclusive(), "EXCLUSIVE: EXCLUSIVE: Fans"),
            "Fans"
        );
    }

    #[test]
    fn a_match_followed_by_a_letter_or_digit_does_not_count_unless_it_ends_on_a_separator() {
        assert_eq!(
            after_the_caret([text("EXCLUSIVE")], "EXCLUSIVELY x"),
            "EXCLUSIVELY x"
        );
        assert_eq!(
            after_the_caret([text("EXCLUSIVE")], "EXCLUSIVE: x"),
            "EXCLUSIVE: x"
        );
        for (rule, caption) in [
            ("EXCLUSIVE:", "EXCLUSIVE:Fans"),
            ("EXCLUSIVE: ", "EXCLUSIVE: Fans"),
            ("PHOTO/", "PHOTO/Fans"),
            ("NEWS |", "NEWS |Fans"),
            ("EXKLUSIV –", "EXKLUSIV –Fans"),
            ("【速報】", "【速報】Fans"),
        ] {
            assert_eq!(after_the_caret([text(rule)], caption), "Fans", "{rule:?}");
        }
    }

    #[test]
    fn a_rule_that_stops_short_of_a_word_leaves_the_longer_rule_to_match() {
        let rules = [text("EXCLUSIVE"), text("EXCLUSIVE:")];

        assert_eq!(after_the_caret(rules, "EXCLUSIVE: Fans"), "Fans");
    }

    #[test]
    fn of_several_rules_matching_at_once_the_longest_one_is_skipped() {
        let shorter_first = [text("BREAKING"), text("BREAKING NEWS")];
        let longer_first = [text("BREAKING NEWS"), text("BREAKING")];

        for rules in [shorter_first, longer_first] {
            assert_eq!(after_the_caret(rules, "BREAKING NEWS Fans"), "Fans");
        }
    }

    #[test]
    fn matches_of_nothing_skip_nothing_and_do_not_loop() {
        for rule in [
            text(""),
            pattern(""),
            pattern("x*"),
            pattern(r"\b"),
            pattern(r"\s*"),
        ] {
            assert_eq!(after_the_caret([rule], "Fans arrive"), "Fans arrive");
        }
        assert_eq!(
            after_the_caret([pattern("x*"), text("EXCLUSIVE:")], "EXCLUSIVE: Fans"),
            "Fans"
        );
    }

    #[test]
    fn an_invalid_pattern_is_ignored_while_the_other_rules_still_apply() {
        let rules = [pattern(r"\d{6("), text("EXCLUSIVE:")];

        assert_eq!(after_the_caret(rules.clone(), "EXCLUSIVE: Fans"), "Fans");
        assert_eq!(after_the_caret(rules, r"\d{6( Fans"), r"\d{6( Fans");
    }

    #[test]
    fn unbalanced_brackets_are_invalid_rather_than_a_way_past_the_start() {
        let rule = pattern("a)|(b");

        assert!(rule.problem().is_some());
        assert_eq!(after_the_caret([rule], "x b Fans"), "x b Fans");
    }

    #[test]
    fn an_invalid_pattern_reads_short_and_keeps_the_parser_message() {
        let problem = pattern(r"\d{6(").problem().unwrap();

        assert_eq!(problem.summary, "Invalid pattern");
        let detail = problem.detail.unwrap();
        assert!(detail.contains("regex parse error"), "{detail}");
        assert_eq!(pattern(r"\d{6}").problem(), None);
        assert_eq!(text(r"\d{6(").problem(), None);
    }

    #[test]
    fn the_preview_splits_the_caption_at_the_caret_onto_one_line() {
        let preview = CaptionStartRules::default().preview_of("20261201\r\nFans\narrive");

        assert_eq!(preview.skipped, "20261201 ");
        assert_eq!(preview.rest, "Fans arrive");
    }

    #[test]
    fn captions_beyond_ascii_are_split_on_whole_characters() {
        assert_eq!(after_the_caret([text("ÅÄÖ:")], "ÅÄÖ: Örebro"), "Örebro");
        assert_eq!(after_the_caret([text("Å")], "Åre"), "Åre");
        assert_eq!(
            after_the_caret([pattern(r"\p{Lu}+:")], "ÉCLUSIF:\u{a0}Été"),
            "Été"
        );
        assert_eq!(after_the_caret([text("📷")], "📷Fans"), "Fans");
    }
}
