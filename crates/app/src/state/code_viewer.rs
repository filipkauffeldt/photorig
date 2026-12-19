use std::cell::RefCell;
use std::sync::Arc;

use rune::{TextEdit, Tx};

use super::{Overlay, State};
use crate::metadata::{CodeSection, CodeTables, Field, ShownCodes};

pub(crate) const COPIED_NOTICE: &str = "Copied";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeStep {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub(crate) struct CodeViewer {
    pub(crate) search: TextEdit,
    pub(crate) row: usize,
    pub(crate) column: usize,
    paste_into: Option<Field>,
    shown: RefCell<Option<Arc<ShownCodes>>>,
}

impl Default for CodeViewer {
    fn default() -> Self {
        Self {
            search: TextEdit::new(""),
            row: 0,
            column: FIRST_VARIATION,
            paste_into: None,
            shown: RefCell::new(None),
        }
    }
}

const FIRST_VARIATION: usize = 1;

impl CodeViewer {
    fn opened_from(field: Option<Field>) -> Self {
        let mut viewer = Self {
            paste_into: field,
            ..Self::default()
        };
        viewer.search.focused = true;
        viewer
    }

    pub(crate) fn shown_codes(&self, tables: &CodeTables) -> Arc<ShownCodes> {
        let mut cached = self.shown.borrow_mut();
        let shown = match cached.as_ref() {
            Some(shown) if shown.answers(tables, &self.search.text) => Arc::clone(shown),
            _ => Arc::new(ShownCodes::filtered(tables, &self.search.text)),
        };
        *cached = Some(Arc::clone(&shown));
        shown
    }
}

impl State {
    pub(crate) fn open_code_replacements(&mut self) -> bool {
        if matches!(self.overlay, Overlay::CodeViewer(_)) {
            return true;
        }
        let typing_in = self.focused_field();
        self.reload_code_tables();
        self.overlay = Overlay::CodeViewer(Box::new(CodeViewer::opened_from(typing_in)));
        true
    }

    pub(crate) fn code_viewer(&self) -> Option<&CodeViewer> {
        match &self.overlay {
            Overlay::CodeViewer(viewer) => Some(viewer),
            _ => None,
        }
    }

    pub(crate) fn code_search_mut(&mut self) -> Option<&mut TextEdit> {
        match &mut self.overlay {
            Overlay::CodeViewer(viewer) => Some(&mut viewer.search),
            _ => None,
        }
    }

    pub(crate) fn code_viewer_keeps_the_draft_of(&self, field: Field) -> bool {
        self.code_viewer()
            .is_some_and(|viewer| field == Field::Keywords && viewer.paste_into == Some(field))
    }

    pub(crate) fn code_sections_shown(&self) -> Option<Arc<ShownCodes>> {
        let viewer = self.code_viewer()?;
        Some(viewer.shown_codes(self.metadata_tools.codes()))
    }

    pub(crate) fn code_search_changed(&mut self) {
        if let Overlay::CodeViewer(viewer) = &mut self.overlay {
            viewer.row = 0;
            viewer.column = FIRST_VARIATION;
        }
    }

    pub(crate) fn select_code_cell(&mut self, row: usize, column: usize) {
        if let Overlay::CodeViewer(viewer) = &mut self.overlay {
            viewer.row = row;
            viewer.column = column;
        }
    }

    pub(crate) fn move_code_selection(&mut self, step: CodeStep, transaction: &mut Tx) {
        let Some(shown) = self.code_sections_shown() else {
            return;
        };
        let rows = flat_rows(&shown.sections);
        if rows.is_empty() {
            return;
        }
        let Overlay::CodeViewer(viewer) = &mut self.overlay else {
            return;
        };
        let last_row = rows.len() - 1;
        viewer.row = viewer.row.min(last_row);
        match step {
            CodeStep::Up => viewer.row = viewer.row.saturating_sub(1),
            CodeStep::Down => viewer.row = (viewer.row + 1).min(last_row),
            CodeStep::Left => viewer.column = viewer.column.saturating_sub(1),
            CodeStep::Right => viewer.column += 1,
        }
        viewer.column = viewer.column.min(rows[viewer.row].columns);
        transaction.scroll_into_view(code_cell_key(viewer.row, viewer.column));
    }

    pub(crate) fn paste_selected_code_cell(&mut self, transaction: &mut Tx) {
        let Overlay::CodeViewer(viewer) = &self.overlay else {
            return;
        };
        let Some(shown) = self.code_sections_shown() else {
            return;
        };
        let rows = flat_rows(&shown.sections);
        let Some(chosen) = rows.get(viewer.row) else {
            return;
        };
        let Some(text) = chosen.row.cell(viewer.column).map(str::to_owned) else {
            return;
        };
        let target = viewer.paste_into;
        self.close_overlay();
        match target {
            Some(field) => self.paste_into_field(field, &text),
            None => {
                transaction.copy(text);
                self.notices.show_notice(COPIED_NOTICE.to_owned());
            }
        }
    }

    pub(super) fn return_focus_from_code_viewer(&mut self) {
        let Overlay::CodeViewer(viewer) = &self.overlay else {
            return;
        };
        let Some(field) = viewer.paste_into else {
            return;
        };
        self.inspector.editor_mut(field).text.focused = true;
    }

    fn paste_into_field(&mut self, field: Field, text: &str) {
        self.inspector.editor_mut(field).text.insert(text);
        self.field_typed(field, None);
        self.inspector.editor_mut(field).text.focused = true;
    }
}

pub(crate) fn code_cell_key(row: usize, column: usize) -> String {
    format!("code-cell-{row}-{column}")
}

struct FlatRow<'sections> {
    row: &'sections crate::metadata::CodeRow,
    columns: usize,
}

fn flat_rows(sections: &[CodeSection]) -> Vec<FlatRow<'_>> {
    sections
        .iter()
        .flat_map(|section| {
            section.rows.iter().map(|row| FlatRow {
                row,
                columns: section.columns,
            })
        })
        .collect()
}
