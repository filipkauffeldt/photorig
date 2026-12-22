use std::collections::HashSet;

use photorig_meta::{CodeReplacementSet, ExpansionContext, expand_codes_then_variables};

use super::code_tables::{CodeTables, fresh_revision};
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SectionKind {
    CodeFile { delimiter: char },
    HotCodes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CodeSection {
    pub(crate) kind: SectionKind,
    pub(crate) title: String,
    pub(crate) total: usize,
    pub(crate) columns: usize,
    pub(crate) widest_code: String,
    pub(crate) rows: Vec<CodeRow>,
}

impl CodeSection {
    pub(crate) fn text_to_paste<'row>(
        &self,
        row: &'row CodeRow,
        column: usize,
    ) -> Option<&'row str> {
        match self.kind {
            SectionKind::CodeFile { .. } => row.cell(column),
            SectionKind::HotCodes => Some(&row.shown_code),
        }
    }
}

pub(crate) fn hot_code_rows(
    codes: &CodeReplacementSet,
    context: &ExpansionContext,
) -> Vec<CodeRow> {
    let names = codes.hot_code_names().into_iter();
    names
        .map(|name| {
            let shown_code = format!("[{name}]");
            let value = expand_codes_then_variables(&shown_code, context, Some(codes)).text;
            CodeRow {
                code: name.to_owned(),
                shown_code,
                variations: vec![value],
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeLine {
    Heading(usize),
    ColumnTitles(usize),
    Row(usize),
}

#[derive(Debug, Clone, Copy)]
struct RowAt {
    section: usize,
    row: usize,
}

pub(crate) struct ShownRow<'shown> {
    pub(crate) section_position: usize,
    pub(crate) section: &'shown CodeSection,
    pub(crate) row: &'shown CodeRow,
}

#[derive(Debug)]
pub(crate) struct ShownCodes {
    generation: u64,
    search: String,
    tables_revision: u64,
    pub(crate) sections: Vec<CodeSection>,
    pub(crate) lines: Vec<CodeLine>,
    rows: Vec<RowAt>,
}

impl ShownCodes {
    pub(crate) fn filtered(tables: &CodeTables, hot_codes: &[CodeRow], search: &str) -> Self {
        let mut sections = code_sections(tables, search);
        let hot_codes = section_of(
            "Hot codes",
            SectionKind::HotCodes,
            hot_codes.to_vec(),
            search,
        );
        if !hot_codes.rows.is_empty() {
            sections.insert(0, hot_codes);
        }
        let (lines, rows) = lay_out_lines(&sections);
        Self {
            generation: fresh_revision(),
            search: search.to_owned(),
            tables_revision: tables.revision(),
            sections,
            lines,
            rows,
        }
    }

    pub(crate) fn answers(&self, tables: &CodeTables, search: &str) -> bool {
        self.tables_revision == tables.revision() && self.search == search
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub(crate) fn row_at(&self, position: usize) -> Option<ShownRow<'_>> {
        let at = self.rows.get(position)?;
        let section = &self.sections[at.section];
        Some(ShownRow {
            section_position: at.section,
            section,
            row: &section.rows[at.row],
        })
    }
}

fn lay_out_lines(sections: &[CodeSection]) -> (Vec<CodeLine>, Vec<RowAt>) {
    let mut lines = Vec::new();
    let mut rows = Vec::new();
    for (section_position, section) in sections.iter().enumerate() {
        lines.push(CodeLine::Heading(section_position));
        lines.push(CodeLine::ColumnTitles(section_position));
        for row in 0..section.rows.len() {
            lines.push(CodeLine::Row(rows.len()));
            rows.push(RowAt {
                section: section_position,
                row,
            });
        }
    }
    (lines, rows)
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
            let kind = SectionKind::CodeFile { delimiter };
            section_of(&file.name, kind, winners, search)
        })
        .filter(|section| !section.rows.is_empty())
        .collect();
    sections.reverse();
    sections
}

fn section_of(title: &str, kind: SectionKind, winners: Vec<CodeRow>, search: &str) -> CodeSection {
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
        kind,
        title: title.to_owned(),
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
        assert_eq!(sections[0].title, "first.txt");
        assert_eq!(sections[0].total, 1);
        assert_eq!(sections[1].rows[0].variations, ["New"]);
    }

    #[test]
    fn the_shown_codes_answer_only_the_search_and_tables_they_were_filtered_for() {
        let tables = tables_of(&[("a.txt", "a\tapple\n")]);
        let other_tables = tables_of(&[("a.txt", "a\tapple\n")]);

        let shown = ShownCodes::filtered(&tables, &[], "app");

        assert!(shown.answers(&tables, "app"));
        assert!(!shown.answers(&tables, "ap"));
        assert!(!shown.answers(&other_tables, "app"));
    }

    #[test]
    fn every_section_lists_its_heading_then_its_column_titles_then_its_rows() {
        let tables = tables_of(&[("a.txt", "a\tapple\nb\tbanana\n"), ("b.txt", "c\tcherry\n")]);

        let shown = ShownCodes::filtered(&tables, &[], "");

        assert_eq!(
            shown.lines,
            [
                CodeLine::Heading(0),
                CodeLine::ColumnTitles(0),
                CodeLine::Row(0),
                CodeLine::Row(1),
                CodeLine::Heading(1),
                CodeLine::ColumnTitles(1),
                CodeLine::Row(2),
            ]
        );
        assert_eq!(shown.row_count(), 3);
        assert_eq!(shown.row_at(2).unwrap().row.code, "c");
        assert_eq!(shown.row_at(2).unwrap().section.title, "b.txt");
        assert!(shown.row_at(3).is_none());
    }

    #[test]
    fn each_filtering_gets_its_own_generation() {
        let tables = tables_of(&[("a.txt", "a\tapple\n")]);

        let first = ShownCodes::filtered(&tables, &[], "");
        let second = ShownCodes::filtered(&tables, &[], "");

        assert_ne!(first.generation(), second.generation());
    }

    #[test]
    fn sections_without_a_matching_row_are_left_out() {
        let tables = tables_of(&[("a.txt", "a\tapple\n"), ("b.txt", "b\tbanana\n")]);

        let sections = code_sections(&tables, "ban");

        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].title, "b.txt");
    }
}
