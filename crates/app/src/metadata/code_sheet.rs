use std::collections::HashSet;

use super::code_tables::CodeTables;
use super::find_text::ranges_ignoring_case;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeRow {
    pub(crate) code: String,
    pub(crate) shown_code: String,
    pub(crate) variations: Vec<String>,
}

impl CodeRow {
    pub(crate) fn cell(&self, column: usize) -> Option<&str> {
        let variation = match column {
            0 => 0,
            column => column - 1,
        };
        self.variations.get(variation).map(String::as_str)
    }

    fn matches(&self, search: &str) -> bool {
        let cells = std::iter::once(&self.shown_code).chain(&self.variations);
        let mut texts = cells.chain(std::iter::once(&self.code));
        texts.any(|text| !ranges_ignoring_case(text, search).is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeSection {
    pub(crate) file_name: String,
    pub(crate) delimiter: char,
    pub(crate) total: usize,
    pub(crate) columns: usize,
    pub(crate) widest_code: String,
    pub(crate) rows: Vec<CodeRow>,
}

#[derive(Debug)]
pub(crate) struct ShownCodes {
    search: String,
    tables_revision: u64,
    pub(crate) sections: Vec<CodeSection>,
}

impl ShownCodes {
    pub(crate) fn filtered(tables: &CodeTables, search: &str) -> Self {
        Self {
            search: search.to_owned(),
            tables_revision: tables.revision(),
            sections: code_sections(tables, search),
        }
    }

    pub(crate) fn answers(&self, tables: &CodeTables, search: &str) -> bool {
        self.tables_revision == tables.revision() && self.search == search
    }
}

pub(crate) fn code_sections(tables: &CodeTables, search: &str) -> Vec<CodeSection> {
    let delimiter = tables.set().delimiter();
    let mut taken: HashSet<&str> = HashSet::new();
    let mut sections: Vec<CodeSection> = tables
        .loaded()
        .iter()
        .rev()
        .map(|file| {
            let winners: Vec<CodeRow> = file
                .table
                .codes()
                .into_iter()
                .filter(|code| taken.insert(*code))
                .filter_map(|code| {
                    let variations = file.table.lookup(code)?.to_vec();
                    Some(CodeRow {
                        code: code.to_owned(),
                        shown_code: format!("{delimiter}{code}{delimiter}"),
                        variations,
                    })
                })
                .collect();
            section_of(&file.name, delimiter, winners, search)
        })
        .filter(|section| !section.rows.is_empty())
        .collect();
    sections.reverse();
    sections
}

fn section_of(name: &str, delimiter: char, winners: Vec<CodeRow>, search: &str) -> CodeSection {
    let columns = winners
        .iter()
        .map(|row| row.variations.len())
        .max()
        .unwrap_or(0);
    let widest_code = widest_shown_code(&winners);
    let total = winners.len();
    let rows = winners
        .into_iter()
        .filter(|row| search.is_empty() || row.matches(search))
        .collect();
    CodeSection {
        file_name: name.to_owned(),
        delimiter,
        total,
        columns,
        widest_code,
        rows,
    }
}

fn widest_shown_code(rows: &[CodeRow]) -> String {
    rows.iter()
        .map(|row| &row.shown_code)
        .max_by_key(|code| code.chars().count())
        .cloned()
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use photorig_meta::parse_code_replacement_file;

    use super::*;
    use crate::metadata::CodeFile;

    fn tables_of(files: &[(&str, &str)]) -> CodeTables {
        CodeTables::from_tables(
            files
                .iter()
                .map(|(name, text)| CodeFile {
                    name: (*name).to_owned(),
                    table: parse_code_replacement_file(text),
                })
                .collect(),
        )
    }

    #[test]
    fn a_section_is_as_wide_as_its_widest_row() {
        let tables = tables_of(&[("a.txt", "fce\tFC Example\njd\tJane Doe\tDoe\tJane\n")]);

        let sections = code_sections(&tables, "");

        assert_eq!(sections[0].columns, 3);
        assert_eq!(sections[0].rows[0].shown_code, "=fce=");
        assert_eq!(sections[0].rows[1].cell(2), Some("Doe"));
        assert_eq!(sections[0].rows[0].cell(2), None);
    }

    #[test]
    fn a_section_knows_its_widest_code_even_when_the_search_hides_it() {
        let tables = tables_of(&[("a.txt", "a\tApple\nlong-code\tPear\n")]);

        let sections = code_sections(&tables, "apple");

        assert_eq!(sections[0].rows.len(), 1);
        assert_eq!(sections[0].widest_code, "=long-code=");
    }

    #[test]
    fn the_code_cell_reads_as_the_first_variation() {
        let tables = tables_of(&[("a.txt", "fce\tFC Example\tFCE\n")]);

        let row = &code_sections(&tables, "")[0].rows[0];

        assert_eq!(
            (row.cell(0), row.cell(1), row.cell(2)),
            (Some("FC Example"), Some("FC Example"), Some("FCE"))
        );
    }

    #[test]
    fn searching_matches_the_code_or_any_cell_ignoring_case() {
        let tables = tables_of(&[("a.txt", "fce\tFC Example\nstv\tStora Valla\tDegerfors\n")]);

        let by_cell = code_sections(&tables, "DEGER");
        let by_code = code_sections(&tables, "FCE");

        assert_eq!(by_cell[0].rows.len(), 1);
        assert_eq!(by_cell[0].rows[0].code, "stv");
        assert_eq!(by_cell[0].total, 2);
        assert_eq!(by_code[0].rows[0].code, "fce");
    }

    #[test]
    fn a_code_is_shown_in_the_file_that_wins_the_merge() {
        let tables = tables_of(&[
            ("first.txt", "jd\tOld\nonly\tOnly first\n"),
            ("second.txt", "jd\tNew\n"),
        ]);

        let sections = code_sections(&tables, "");

        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].file_name, "first.txt");
        assert_eq!(sections[0].total, 1);
        assert_eq!(sections[1].rows[0].variations, ["New"]);
    }

    #[test]
    fn the_shown_codes_answer_only_the_search_and_tables_they_were_filtered_for() {
        let tables = tables_of(&[("a.txt", "a\tapple\n")]);
        let other_tables = tables_of(&[("a.txt", "a\tapple\n")]);

        let shown = ShownCodes::filtered(&tables, "app");

        assert!(shown.answers(&tables, "app"));
        assert!(!shown.answers(&tables, "ap"));
        assert!(!shown.answers(&other_tables, "app"));
    }

    #[test]
    fn sections_without_a_matching_row_are_left_out() {
        let tables = tables_of(&[("a.txt", "a\tapple\n"), ("b.txt", "b\tbanana\n")]);

        let sections = code_sections(&tables, "ban");

        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].file_name, "b.txt");
    }
}
