use std::collections::BTreeMap;

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252};

use crate::error::{MetaError, Result};
use crate::hot_codes::{Declarations, HotCodes};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeReplacementTable {
    entries: BTreeMap<String, Vec<String>>,
    hot_codes: HotCodes,
}

impl CodeReplacementTable {
    pub fn lookup(&self, code: &str) -> Option<&[String]> {
        self.entries.get(code).map(|items| items.as_slice())
    }

    pub fn codes(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeReplacementSet {
    delimiter: char,
    default_replacement: Option<String>,
    entries: BTreeMap<String, Vec<String>>,
    hot_codes: HotCodes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replacement {
    pub start: usize,
    pub end: usize,
    pub replacement: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectedReplacement {
    pub replacement: String,
    pub token: String,
}

impl CodeReplacementSet {
    pub fn merged(
        tables: &[CodeReplacementTable],
        delimiter: Option<char>,
        default_replacement: Option<String>,
    ) -> Self {
        let mut entries = BTreeMap::new();
        let mut hot_codes = HotCodes::default();
        for table in tables {
            hot_codes.extend(&table.hot_codes);
            for code in table.codes() {
                if let Some(replacements) = table.lookup(code) {
                    entries.insert(code.to_owned(), replacements.to_vec());
                }
            }
        }
        CodeReplacementSet {
            delimiter: delimiter.unwrap_or('='),
            default_replacement,
            entries,
            hot_codes,
        }
    }

    pub fn empty(delimiter: Option<char>) -> Self {
        Self::merged(&[], delimiter, None)
    }

    pub fn delimiter(&self) -> char {
        self.delimiter
    }

    pub fn lookup(&self, code: &str) -> Option<&[String]> {
        self.entries.get(code).map(|items| items.as_slice())
    }

    pub fn size(&self) -> usize {
        self.entries.len()
    }

    /// The declared names as they go between square brackets, each namespace in column order.
    pub fn hot_code_names(&self) -> Vec<&str> {
        self.hot_codes.references()
    }

    pub fn declares_hot_code(&self, name: &str) -> bool {
        self.hot_codes.declares(name)
    }

    pub(crate) fn hot_codes(&self) -> &HotCodes {
        &self.hot_codes
    }
}

pub fn parse_code_replacement_file(text: &str) -> CodeReplacementTable {
    let mut entries = BTreeMap::new();
    let mut declarations = Declarations::default();
    for line in text.trim_start_matches('\u{feff}').lines() {
        if line.trim_start().starts_with("//") {
            declarations.read_comment_line(line);
            continue;
        }
        if line.trim().is_empty() {
            continue;
        }
        let mut columns = line.split('\t');
        let Some(code) = columns.next() else {
            continue;
        };
        if code.is_empty() {
            continue;
        }
        let mut replacements = Vec::new();
        for column in columns {
            if column.starts_with("//") {
                break;
            }
            replacements.push(column.to_owned());
        }
        if replacements.is_empty() {
            continue;
        }
        entries.insert(code.to_owned(), replacements);
    }
    CodeReplacementTable {
        entries,
        hot_codes: declarations.into_hot_codes(),
    }
}

pub fn decode_code_replacement_file(bytes: &[u8]) -> String {
    let encoding_without_byte_order_mark = match std::str::from_utf8(bytes) {
        Ok(_) => UTF_8,
        Err(_) => WINDOWS_1252,
    };
    let (text, _, _) = encoding_without_byte_order_mark.decode(without_half_a_utf16_unit(bytes));
    text.into_owned()
}

fn without_half_a_utf16_unit(bytes: &[u8]) -> &[u8] {
    match Encoding::for_bom(bytes) {
        Some((encoding, _)) if encoding == UTF_16LE || encoding == UTF_16BE => {
            &bytes[..bytes.len() - bytes.len() % 2]
        }
        _ => bytes,
    }
}

pub fn select_replacement(set: &CodeReplacementSet, token: &str) -> Option<SelectedReplacement> {
    if let Some(replacements) = set.lookup(token) {
        return replacements.first().map(|replacement| SelectedReplacement {
            replacement: replacement.clone(),
            token: token.to_owned(),
        });
    }
    let (code, column) = split_column_selector(token)?;
    let replacement = set.lookup(code)?.get(column.checked_sub(1)?)?;
    Some(SelectedReplacement {
        replacement: replacement.clone(),
        token: token.to_owned(),
    })
}

fn split_column_selector(token: &str) -> Option<(&str, usize)> {
    let selector_position = token.rfind('#')?;
    let column = token[selector_position + 1..].parse::<usize>().ok()?;
    Some((&token[..selector_position], column))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReplacedRange {
    pub from: usize,
    pub to: usize,
    pub new_from: usize,
    pub new_to: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CodeExpansion {
    pub text: String,
    pub unknown_codes: Vec<String>,
    pub edits: Vec<ReplacedRange>,
}

pub fn expand_code_replacements(
    text: &str,
    set: &CodeReplacementSet,
    resolve_token: Option<&dyn Fn(&str) -> String>,
) -> CodeExpansion {
    let delimiter = set.delimiter;
    let mut unknown_codes = Vec::new();
    let mut edits = Vec::new();
    let mut output = String::new();
    let mut index = 0;

    while let Some(open) = text[index..].find(delimiter) {
        let open = index + open;
        output.push_str(&text[index..open]);
        let Some(close) = text[open + delimiter.len_utf8()..].find(delimiter) else {
            index = open;
            break;
        };
        let close = open + delimiter.len_utf8() + close;
        let token = &text[open + delimiter.len_utf8()..close];
        if token.is_empty() {
            output.push(delimiter);
            output.push(delimiter);
            index = close + delimiter.len_utf8();
            continue;
        }
        let mut selected = select_replacement(set, token);
        if selected.is_none()
            && let Some(resolve) = resolve_token
        {
            let resolved = resolve(token);
            if resolved != token {
                selected = select_replacement(set, &resolved);
            }
        }
        let new_from = output.len();
        match selected {
            Some(selected) => output.push_str(&selected.replacement),
            None => match &set.default_replacement {
                Some(default) => {
                    output.push_str(default);
                    unknown_codes.push(token.to_owned());
                }
                None => {
                    output.push_str(&text[open..close + delimiter.len_utf8()]);
                    unknown_codes.push(token.to_owned());
                    index = close + delimiter.len_utf8();
                    continue;
                }
            },
        }
        edits.push(ReplacedRange {
            from: open,
            to: close + delimiter.len_utf8(),
            new_from,
            new_to: output.len(),
        });
        index = close + delimiter.len_utf8();
    }
    output.push_str(&text[index..]);

    CodeExpansion {
        text: output,
        unknown_codes,
        edits,
    }
}

pub fn instant_replacement(
    text: &str,
    caret: usize,
    set: &CodeReplacementSet,
) -> Option<Replacement> {
    let delimiter = set.delimiter;
    let delimiter_length = delimiter.len_utf8();
    let line_start = line_start_before(text, caret);
    let line_end = line_end_after(text, caret);

    let known_code_at = |open: usize, close: usize| -> Option<Replacement> {
        if open < line_start || close >= line_end || close - open < 2 {
            return None;
        }
        let selected = select_replacement(set, &text[open + delimiter_length..close])?;
        Some(Replacement {
            start: open,
            end: close + delimiter_length,
            replacement: selected.replacement,
        })
    };

    let mut delimiter_bytes = [0u8; 4];
    let delimiter_utf8 = delimiter.encode_utf8(&mut delimiter_bytes);
    if caret > line_start
        && caret >= delimiter_length
        && &text.as_bytes()[caret - delimiter_length..caret] == delimiter_utf8.as_bytes()
    {
        let closing = caret - delimiter_length;
        if let Some(open) = text[..closing].rfind(delimiter)
            && let Some(closed) = known_code_at(open, closing)
        {
            return Some(closed);
        }
    }

    let open = text[..caret].rfind(delimiter)?;
    let close = caret + text[caret..].find(delimiter)?;
    known_code_at(open, close)
}

fn line_start_before(text: &str, caret: usize) -> usize {
    let prefix = &text.as_bytes()[..caret];
    let last_newline = prefix
        .iter()
        .rposition(|byte| *byte == b'\n' || *byte == b'\r');
    match last_newline {
        Some(position) => position + 1,
        None => 0,
    }
}

fn line_end_after(text: &str, caret: usize) -> usize {
    let suffix = &text.as_bytes()[caret..];
    let newline = suffix
        .iter()
        .position(|byte| *byte == b'\n' || *byte == b'\r');
    match newline {
        Some(position) => caret + position,
        None => text.len(),
    }
}

pub fn map_caret(position: usize, edits: &[ReplacedRange]) -> usize {
    let mut shift: i64 = 0;
    for edit in edits {
        if position <= edit.from {
            break;
        }
        if position <= edit.to {
            return edit.new_to;
        }
        shift = edit.new_to as i64 - edit.to as i64;
    }
    (position as i64 + shift).max(0) as usize
}

pub fn map_caret_through(position: usize, passes: &[&[ReplacedRange]]) -> usize {
    passes
        .iter()
        .fold(position, |current, edits| map_caret(current, edits))
}

pub fn load_code_replacement_file(path: &std::path::Path) -> Result<CodeReplacementTable> {
    let bytes = std::fs::read(path).map_err(|failure| MetaError::CodeReplacementUnreadable {
        path: path.display().to_string(),
        message: failure.to_string(),
    })?;
    Ok(parse_code_replacement_file(&decode_code_replacement_file(
        &bytes,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_set() -> CodeReplacementSet {
        let text =
            "t1\tGAIS\nt2\tAIK\tAllsvenskan\nÅ1\tÅngelholm\neq\ta=b\nloop\t=t1=\nwhen\t{date}";
        CodeReplacementSet::merged(&[parse_code_replacement_file(text)], None, None)
    }

    fn columns_set() -> CodeReplacementSet {
        CodeReplacementSet::merged(
            &[parse_code_replacement_file(
                "a10\tAlfa\tBravo\tCharlie\nÅ2\tÅre\tÄlvsbyn",
            )],
            None,
            None,
        )
    }

    #[derive(Debug, Clone)]
    struct EditedField {
        text: String,
        caret: usize,
        set: CodeReplacementSet,
    }

    impl EditedField {
        fn new(text: &str, caret: usize, set: CodeReplacementSet) -> Self {
            EditedField {
                text: text.to_owned(),
                caret,
                set,
            }
        }

        fn expand_known_code_at_caret(&mut self) {
            if let Some(hit) = instant_replacement(&self.text, self.caret, &self.set) {
                self.text
                    .replace_range(hit.start..hit.end, &hit.replacement);
                self.caret = hit.start + hit.replacement.len();
            }
        }

        fn type_text(mut self, typed: &str) -> Self {
            for character in typed.chars() {
                self.text.insert(self.caret, character);
                self.caret += character.len_utf8();
                self.expand_known_code_at_caret();
            }
            self
        }

        fn backspace(mut self, count: usize) -> Self {
            for _ in 0..count {
                let Some((index, _)) = self.text[..self.caret].char_indices().next_back() else {
                    break;
                };
                self.text.remove(index);
                self.caret = index;
                self.expand_known_code_at_caret();
            }
            self
        }

        fn delete(mut self, count: usize) -> Self {
            for _ in 0..count {
                if self.caret >= self.text.len() {
                    break;
                }
                self.text.remove(self.caret);
                self.expand_known_code_at_caret();
            }
            self
        }

        fn at(mut self, caret: usize) -> Self {
            self.caret = caret;
            self
        }
    }

    #[test]
    fn parses_tab_delimited_files_with_multiple_columns_and_comments() {
        let text = "// player codes\nwc8\tAlex Ovechkin\tAlex Ovechkin, Left wing\tOvi\npt18\tJulio Cascante\tCascante\tCB\nwith space\tspaced code\n// trailing comment\n";
        let table = parse_code_replacement_file(text);
        assert_eq!(
            table.lookup("wc8").unwrap(),
            ["Alex Ovechkin", "Alex Ovechkin, Left wing", "Ovi"]
        );
        assert_eq!(table.lookup("pt18").unwrap()[2], "CB");
        assert_eq!(table.lookup("with space").unwrap(), ["spaced code"]);
        assert!(table.lookup("// player codes").is_none());
    }

    #[test]
    fn a_line_with_no_replacement_columns_is_skipped() {
        let table = parse_code_replacement_file("lonely\n\nanother\t// only a comment");
        assert!(table.is_empty());
    }

    #[test]
    fn later_lines_for_the_same_code_win() {
        let table = parse_code_replacement_file("code\tfirst\ncode\tsecond");
        assert_eq!(table.lookup("code").unwrap(), ["second"]);
    }

    #[test]
    fn later_files_override_earlier_ones() {
        let first = parse_code_replacement_file("code\tfrom first\r\nother\tkept\r\n");
        let second =
            parse_code_replacement_file("code\tfrom second\r\nonlysecond\tfrom second\r\n");
        let set = CodeReplacementSet::merged(&[first, second], None, None);
        assert_eq!(set.size(), 3);
        let expansion = expand_code_replacements("=code= =other= =onlysecond=", &set, None);
        assert_eq!(expansion.text, "from second kept from second");
    }

    #[test]
    fn decodes_utf16_and_latin1_files_instead_of_garbling_swedish_letters() {
        let latin1: Vec<u8> = "ÅMÅL\tÅsa Svensson\n"
            .chars()
            .filter_map(|character| {
                let code = character as u32;
                (code < 0x100).then_some(code as u8)
            })
            .collect();
        assert!(decode_code_replacement_file(&latin1).contains("ÅMÅL"));
        let text = "ÅMÅL\tÅsa Svensson\n";
        let units: Vec<u8> = text
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        let mut little_endian = vec![0xff, 0xfe];
        little_endian.extend(units.iter().copied());
        assert!(decode_code_replacement_file(&little_endian).contains("Åsa Svensson"));
        let mut big_endian = vec![0xfe, 0xff];
        big_endian.extend(units.chunks(2).flat_map(|pair| [pair[1], pair[0]]));
        assert!(decode_code_replacement_file(&big_endian).contains("Åsa Svensson"));
    }

    #[test]
    fn ignores_half_a_unit_at_the_end_of_a_utf16_file() {
        let little_endian = [0xff, 0xfe, b'a', 0, b'b'];
        let big_endian = [0xfe, 0xff, 0, b'a', 0];
        assert_eq!(decode_code_replacement_file(&little_endian), "a");
        assert_eq!(decode_code_replacement_file(&big_endian), "a");
    }

    #[test]
    fn expands_the_default_column_and_the_column_selectors() {
        let set = CodeReplacementSet::merged(
            &[parse_code_replacement_file(
                "wc8\tAlex Ovechkin\tAlex Ovechkin, Left wing\tOvi",
            )],
            None,
            None,
        );
        assert_eq!(
            expand_code_replacements("=wc8=", &set, None).text,
            "Alex Ovechkin"
        );
        assert_eq!(
            expand_code_replacements("=wc8#1=", &set, None).text,
            "Alex Ovechkin"
        );
        assert_eq!(
            expand_code_replacements("=wc8#2=", &set, None).text,
            "Alex Ovechkin, Left wing"
        );
        assert_eq!(expand_code_replacements("=wc8#3=", &set, None).text, "Ovi");
        assert_eq!(
            expand_code_replacements("=wc8#9=", &set, None).text,
            "=wc8#9="
        );
        assert_eq!(
            expand_code_replacements("=wc8#0=", &set, None).text,
            "=wc8#0="
        );
    }

    #[test]
    fn leaves_unknown_codes_verbatim_and_reports_them() {
        let expansion = expand_code_replacements("Hi =nope= and =wc8#9=", &sample_set(), None);
        assert_eq!(expansion.text, "Hi =nope= and =wc8#9=");
        assert_eq!(expansion.unknown_codes, ["nope", "wc8#9"]);
    }

    #[test]
    fn a_configured_default_replacement_covers_unknown_codes() {
        let set = CodeReplacementSet::merged(
            &[parse_code_replacement_file("wc8\tAlex Ovechkin")],
            None,
            Some("UNKNOWN".to_owned()),
        );
        let expansion = expand_code_replacements("Hi =nope=", &set, None);
        assert_eq!(expansion.text, "Hi UNKNOWN");
        assert_eq!(expansion.unknown_codes, ["nope"]);
    }

    #[test]
    fn an_empty_pair_or_an_unpaired_delimiter_is_not_a_code() {
        let set = sample_set();
        assert_eq!(expand_code_replacements("==", &set, None).text, "==");
        assert_eq!(
            expand_code_replacements("one = two", &set, None).text,
            "one = two"
        );
        assert_eq!(
            expand_code_replacements("C:\\a\\b", &set, None).text,
            "C:\\a\\b"
        );
        assert!(
            expand_code_replacements("==", &set, None)
                .unknown_codes
                .is_empty()
        );
    }

    #[test]
    fn a_replacement_is_expanded_once() {
        let set = sample_set();
        assert_eq!(expand_code_replacements("=eq=", &set, None).text, "a=b");
        assert_eq!(expand_code_replacements("=loop=", &set, None).text, "=t1=");
        assert_eq!(
            expand_code_replacements("=when=", &set, None).text,
            "{date}"
        );
    }

    #[test]
    fn supports_a_custom_one_character_delimiter() {
        let set = CodeReplacementSet::merged(
            &[parse_code_replacement_file("wc8\tAlex Ovechkin")],
            Some('\\'),
            None,
        );
        let expansion = expand_code_replacements("\\wc8\\ and \\\\", &set, None);
        assert_eq!(expansion.text, "Alex Ovechkin and \\\\");
        assert!(expansion.unknown_codes.is_empty());
    }

    #[test]
    fn instant_replacement_fires_when_the_closing_delimiter_is_typed() {
        let set = sample_set();
        let hit = instant_replacement("Goal =t1=", "Goal =t1=".len(), &set).unwrap();
        assert_eq!(hit.start, "Goal ".len());
        assert_eq!(hit.end, "Goal =t1=".len());
        assert_eq!(hit.replacement, "GAIS");
        let typed = EditedField::new("", 0, set).type_text("Goal =t1= scores");
        assert_eq!(typed.text, "Goal GAIS scores");
    }

    #[test]
    fn instant_replacement_leaves_text_that_does_not_end_a_known_token_alone() {
        let set = sample_set();
        for text in ["a=b", "=t1", "=zz=", "==", "=", "t1=", "=t1x=", "=T1="] {
            assert!(
                instant_replacement(text, text.len(), &set).is_none(),
                "{text}"
            );
        }
    }

    #[test]
    fn instant_replacement_only_looks_at_the_delimiter_just_before_the_caret() {
        let set = sample_set();
        assert_eq!(
            instant_replacement("=t1= more", "=t1=".len(), &set)
                .unwrap()
                .replacement,
            "GAIS"
        );
        assert!(instant_replacement("=t1= more", "=t1= more".len(), &set).is_none());
    }

    #[test]
    fn the_closing_delimiter_of_an_unknown_token_opens_the_next_one() {
        let set = sample_set();
        let typed = EditedField::new("", 0, set).type_text("=x=t1=");
        assert_eq!(typed.text, "=xGAIS");
        let second = EditedField::new("", 0, sample_set()).type_text("a=b=t1=");
        assert_eq!(second.text, "a=bGAIS");
        let third = EditedField::new("", 0, sample_set()).type_text("a=b=c");
        assert_eq!(third.text, "a=b=c");
    }

    #[test]
    fn codes_are_case_sensitive_and_handle_swedish_letters() {
        let typed = EditedField::new("", 0, sample_set()).type_text("=t1=");
        assert_eq!(typed.text, "GAIS");
        let upper = EditedField::new("", 0, sample_set()).type_text("=T1=");
        assert_eq!(upper.text, "=T1=");
        let a_with_ring = EditedField::new("", 0, sample_set()).type_text("=Å1=");
        assert_eq!(a_with_ring.text, "Ångelholm");
        let lower_a_with_ring = EditedField::new("", 0, sample_set()).type_text("=å1=");
        assert_eq!(lower_a_with_ring.text, "=å1=");
    }

    #[test]
    fn a_column_picks_a_replacement_and_follows_the_later_file() {
        let set = sample_set();
        let typed = EditedField::new("", 0, set).type_text("=t2#2=");
        assert_eq!(typed.text, "Allsvenskan");
        let missing = EditedField::new("", 0, sample_set()).type_text("=t2#3=");
        assert_eq!(missing.text, "=t2#3=");
        let later = CodeReplacementSet::merged(
            &[
                parse_code_replacement_file("t1\tGAIS\nt9\tnine"),
                parse_code_replacement_file("t1\tAIK"),
            ],
            None,
            None,
        );
        let overridden = EditedField::new("", 0, later).type_text("=t1= =t9=");
        assert_eq!(overridden.text, "AIK nine");
    }

    #[test]
    fn an_edit_inside_a_token_can_make_it_a_known_code() {
        let retyped = EditedField::new("=foo=", 4, sample_set())
            .backspace(3)
            .type_text("t1");
        assert_eq!(retyped.text, "GAIS");
        assert_eq!(retyped.caret, "GAIS".len());
        let backspaced = EditedField::new("=t1x=", 4, sample_set()).backspace(1);
        assert_eq!(backspaced.text, "GAIS");
    }

    #[test]
    fn backspace_and_delete_expand_with_the_caret_after_the_replacement() {
        let backspaced = EditedField::new("Goal =t1x= more", 9, sample_set()).backspace(1);
        assert_eq!(backspaced.text, "Goal GAIS more");
        assert_eq!(backspaced.caret, "Goal GAIS".len());
        let deleted = EditedField::new("Goal =xt1= more", "Goal =".len(), sample_set()).delete(1);
        assert_eq!(deleted.text, "Goal GAIS more");
        assert_eq!(deleted.caret, "Goal GAIS".len());
    }

    #[test]
    fn an_opening_delimiter_typed_in_front_of_existing_text_expands() {
        let field = EditedField::new("t1= and more", 0, sample_set()).type_text("=");
        assert_eq!(field.text, "GAIS and more");
        assert_eq!(field.caret, "GAIS".len());
        let second = EditedField::new("Goal t2=", "Goal ".len(), sample_set()).type_text("=");
        assert_eq!(second.text, "Goal AIK");
    }

    #[test]
    fn an_edit_leaving_the_caret_right_after_a_token_expands() {
        let backspaced = EditedField::new("=t1=x", "=t1=x".len(), sample_set()).backspace(1);
        assert_eq!(backspaced.text, "GAIS");
        let deleted = EditedField::new("=t1=x", "=t1=".len(), sample_set()).delete(1);
        assert_eq!(deleted.text, "GAIS");
    }

    #[test]
    fn a_token_with_no_match_is_left_alone_however_it_is_edited() {
        let edited = EditedField::new("=foo=", 4, sample_set())
            .backspace(1)
            .type_text("o");
        assert_eq!(edited.text, "=foo=");
        let typed_after = EditedField::new("=foo=", "=foo=".len(), sample_set()).type_text("x");
        assert_eq!(typed_after.text, "=foo=x");
        let deleted = EditedField::new("=zz=", 3, sample_set()).delete(1);
        assert_eq!(deleted.text, "=zz");
    }

    #[test]
    fn editing_ordinary_text_outside_a_token_never_expands() {
        let plain = EditedField::new("plain t1 text", "plain t1".len(), sample_set())
            .type_text("x")
            .backspace(1);
        assert_eq!(plain.text, "plain t1 text");
        let other =
            EditedField::new("=zz= and t1", "=zz= and t".len() + 1, sample_set()).type_text(" t1");
        assert_eq!(other.text, "=zz= and t1 t1");
        let retyped = EditedField::new("t1", "t".len() + 1, sample_set())
            .backspace(1)
            .type_text("1");
        assert_eq!(retyped.text, "t1");
    }

    #[test]
    fn a_token_with_spaces_needs_exactly_that_code_in_the_file() {
        let with_space = || {
            CodeReplacementSet::merged(&[parse_code_replacement_file("b c\tBEE SEE")], None, None)
        };
        let edited = EditedField::new("a=b c=d", "a=b ".len() + 1, sample_set())
            .type_text("x")
            .backspace(1);
        assert_eq!(edited.text, "a=b c=d");
        let expanded = EditedField::new("a=b c=d", "a=b ".len() + 1, with_space())
            .type_text("x")
            .backspace(1);
        assert_eq!(expanded.text, "aBEE SEEd");
        let deleted = EditedField::new("a=b c=d", "a=b".len(), with_space())
            .delete(1)
            .type_text(" ");
        assert_eq!(deleted.text, "aBEE SEEd");
    }

    #[test]
    fn an_exact_case_sensitive_code_is_required() {
        let set = sample_set();
        let upper = EditedField::new("=T1x=", "=T1x".len(), set.clone()).backspace(1);
        assert_eq!(upper.text, "=T1=");
        let trailing_space = EditedField::new("=t1 =", "=t1 ".len(), set.clone()).backspace(1);
        assert_eq!(trailing_space.text, "GAIS");
        let leading_space = EditedField::new("= t1=", "= ".len(), set.clone()).backspace(1);
        assert_eq!(leading_space.text, "GAIS");
        let doubled = EditedField::new("=t1t=", "=t1t".len(), set.clone()).backspace(1);
        assert_eq!(doubled.text, "GAIS");
        let lower = EditedField::new("=å1x=", "=å1x".len(), set.clone()).backspace(1);
        assert_eq!(lower.text, "=å1=");
        let upper_ring = EditedField::new("=Å1x=", "=Å1x".len(), set).backspace(1);
        assert_eq!(upper_ring.text, "Ångelholm");
    }

    #[test]
    fn a_token_stays_on_one_line() {
        let set = sample_set();
        let typed = EditedField::new("=t1\nx=", "=t1".len(), set.clone()).type_text("x");
        assert_eq!(typed.text, "=t1x\nx=");
        let untouched = EditedField::new("x=\n=t1", "x=\n=t1".len(), set.clone())
            .delete(0)
            .type_text("");
        assert_eq!(untouched.text, "x=\n=t1");
        let across_lines = EditedField::new("x=\n=t1", "x=\n=t1".len(), set.clone()).type_text("=");
        assert_eq!(across_lines.text, "x=\nGAIS");
        let retyped = EditedField::new("=\nt1=", "=\nt1".len(), set)
            .type_text("")
            .backspace(1)
            .type_text("1");
        assert_eq!(retyped.text, "=\nt1=");
    }

    #[test]
    fn nothing_expands_after_an_undo_restores_the_typed_code() {
        let restored = EditedField::new("Goal =t1=", "Goal =t1=".len(), sample_set());
        assert_eq!(restored.text, "Goal =t1=");
        let typed_after = restored.clone().type_text(" x");
        assert_eq!(typed_after.text, "Goal =t1= x");
        let typed_elsewhere = EditedField::new("Goal =t1=", "Goal =t1=".len(), sample_set())
            .at(0)
            .type_text("A");
        assert_eq!(typed_elsewhere.text, "AGoal =t1=");
        let made_known = EditedField::new("Goal =t1=", "Goal =t1".len(), sample_set())
            .type_text("x")
            .backspace(1);
        assert_eq!(made_known.text, "Goal GAIS");
    }

    #[test]
    fn a_code_expands_at_the_first_delimiter_that_closes_it() {
        let set = sample_set();
        let typed = EditedField::new("=x=", "=x=".len(), set).type_text("t1=");
        assert_eq!(typed.text, "=xGAIS");
    }

    #[test]
    fn column_selectors_expand_and_survive_edits() {
        let columns = columns_set();
        let typed = EditedField::new("", 0, columns.clone()).type_text("Goal =Å2#2= now");
        assert_eq!(typed.text, "Goal Älvsbyn now");
        for (typed_text, expected) in [
            ("=a10#2=", "Bravo"),
            ("=a10#3=", "Charlie"),
            ("=a10#1=", "Alfa"),
            ("=a10=", "Alfa"),
            ("=a10#9=", "=a10#9="),
            ("=a10#0=", "=a10#0="),
            ("=zz#2=", "=zz#2="),
            ("=A10#2=", "=A10#2="),
        ] {
            let field = EditedField::new("", 0, columns.clone()).type_text(typed_text);
            assert_eq!(field.text, expected, "{typed_text}");
        }
        let caret_after = EditedField::new("", 0, columns.clone()).type_text("=a10#2=");
        assert_eq!(caret_after.caret, "Bravo".len());
        let closed_then_edited =
            EditedField::new("", 0, columns.clone()).type_text("Goal =a10#9= more");
        assert_eq!(closed_then_edited.text, "Goal =a10#9= more");
        let made_known = closed_then_edited
            .at("Goal =a10#9".len())
            .backspace(1)
            .type_text("2");
        assert_eq!(made_known.text, "Goal Bravo more");
        assert_eq!(made_known.caret, "Goal Bravo".len());
        let backspaced = EditedField::new("=a10#92=", "=a10#9".len(), columns.clone()).backspace(1);
        assert_eq!(backspaced.text, "Bravo");
        let deleted = EditedField::new("=a10#x2=", "=a10#".len(), columns.clone()).delete(1);
        assert_eq!(deleted.text, "Bravo");
        let opened = EditedField::new("a10#2=", 0, columns).type_text("=");
        assert_eq!(opened.text, "Bravo");
    }

    #[test]
    fn map_caret_moves_with_the_edits() {
        let edits = [ReplacedRange {
            from: 2,
            to: 6,
            new_from: 2,
            new_to: 10,
        }];
        assert_eq!(map_caret(0, &edits), 0);
        assert_eq!(map_caret(2, &edits), 2);
        assert_eq!(map_caret(4, &edits), 10);
        assert_eq!(map_caret(6, &edits), 10);
        assert_eq!(map_caret(8, &edits), 12);
    }

    #[test]
    fn map_caret_survives_a_replacement_shorter_than_its_code() {
        let shrinking = [ReplacedRange {
            from: 0,
            to: 10,
            new_from: 0,
            new_to: 2,
        }];
        assert_eq!(map_caret(10, &shrinking), 2);
        assert_eq!(map_caret(12, &shrinking), 4);
        assert_eq!(map_caret(11, &shrinking), 3);
    }

    #[test]
    fn map_caret_survives_a_replacement_longer_than_its_code() {
        let growing = [ReplacedRange {
            from: 0,
            to: 4,
            new_from: 0,
            new_to: 20,
        }];
        assert_eq!(map_caret(4, &growing), 20);
        assert_eq!(map_caret(6, &growing), 22);
    }

    #[test]
    fn map_caret_handles_shrinking_and_growing_edits_in_one_pass() {
        let edits = [
            ReplacedRange {
                from: 1,
                to: 5,
                new_from: 1,
                new_to: 3,
            },
            ReplacedRange {
                from: 6,
                to: 10,
                new_from: 4,
                new_to: 9,
            },
        ];
        assert_eq!(map_caret(5, &edits), 3);
        assert_eq!(map_caret(10, &edits), 9);
        assert_eq!(map_caret(12, &edits), 11);
    }

    #[test]
    fn map_caret_through_a_real_expansion_never_panics() {
        let set = CodeReplacementSet::merged(
            &[parse_code_replacement_file("long\tALLSVENSKAN\nab\tx")],
            None,
            None,
        );
        let expansion = expand_code_replacements("=long= and =ab=", &set, None);
        assert_eq!(expansion.text, "ALLSVENSKAN and x");
        for position in 0.."=long= and =ab=".len() + 1 {
            let _ = map_caret(position, &expansion.edits);
        }
    }

    #[test]
    fn expansion_edits_are_reported_in_both_coordinates() {
        let expansion = expand_code_replacements("a=t1=b", &sample_set(), None);
        assert_eq!(expansion.text, "aGAISb");
        let edit = expansion.edits[0];
        assert_eq!(
            (edit.from, edit.to, edit.new_from, edit.new_to),
            (1, 5, 1, 5)
        );
    }

    #[test]
    fn map_caret_through_passes_the_caret_through_each_pass() {
        let set = sample_set();
        let context = crate::variables::ExpansionContext {
            file_name: Some("a.jpg".to_owned()),
            capture_time: Some("2026-11-04T19:00:00".to_owned()),
            ..crate::variables::ExpansionContext::default()
        };
        let outcome = crate::expand::expand_codes_then_variables(
            "Before =when= after {filename}",
            &context,
            Some(&set),
        );
        assert_eq!(outcome.text, "Before 2026-11-04 after a.jpg");
        let passes = [&outcome.code_edits[..], &outcome.variable_edits[..]];
        let caret = |position: usize| map_caret_through(position, &passes);
        assert_eq!(
            &outcome.text[..caret("Before =when=".len())],
            "Before 2026-11-04"
        );
        assert_eq!(
            &outcome.text[caret("Before =when= after".len())..],
            " a.jpg"
        );
        assert_eq!(caret(3), 3);
    }
}
