use rune::{El, ScrollSpec, Span, Tx, col, el, row, text};
use rune_kit::TextInput;

use crate::metadata::{CodeRow, CodeSection, ranges_ignoring_case};
use crate::state::{State, code_cell_key};
use crate::theme::{colors, field_kit, size, space, type_};

pub(super) fn code_viewer_dialog(state: &State) -> El {
    let dialog = col()
        .key("code-sheet")
        .w(size::CODE_DIALOG.0)
        .px(space::XXL)
        .py(space::L)
        .gap(space::M)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .child(super::dialog_header("Code replacements", "close-codes"));
    match state.has_code_files() {
        true => dialog.child(search_field(state)).child(sections(state)),
        false => dialog.child(
            text("No code replacement files")
                .key("no-code-files")
                .font(type_::BODY)
                .color(colors().dim),
        ),
    }
}

fn search_field(state: &State) -> El {
    TextInput::new(&state.code_viewer.search)
        .label("Search codes")
        .placeholder("Search codes or text…")
        .width(None)
        .on_edit(|state: &mut State| &mut state.code_viewer.search)
        .on_change(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.code_search_changed();
        })
        .build(field_kit())
        .key("code-search")
}

fn sections(state: &State) -> El {
    let shown = state.code_sections_shown();
    let search = state.code_viewer.search.text.as_str();
    let mut first_row = 0;
    let mut blocks = Vec::new();
    for section in &shown {
        blocks.push(section_block(state, section, first_row, search));
        first_row += section.rows.len();
    }
    let list = col()
        .key("code-list")
        .w_full()
        .max_h(size::CODE_DIALOG.1 - size::CODE_CHROME)
        .gap(space::M)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    match blocks.is_empty() {
        true => list.child(text("No matches").font(type_::BODY).color(colors().dim)),
        false => list.children(blocks),
    }
}

fn section_block(state: &State, section: &CodeSection, first_row: usize, search: &str) -> El {
    let rows = section.rows.iter().enumerate().map(|(position, code_row)| {
        body_row(state, section, code_row, first_row + position, search)
    });
    let table = col().gap(0.0).child(header_row(section)).children(rows);
    col()
        .w_full()
        .gap(space::S)
        .child(heading(section, search))
        .child(row().w_full().scroll_x().child(table))
}

fn heading(section: &CodeSection, search: &str) -> El {
    let count = match search.is_empty() {
        true if section.total == 1 => "1 code".to_owned(),
        true => format!("{} codes", section.total),
        false => format!("{} of {} codes", section.rows.len(), section.total),
    };
    row()
        .gap(space::S)
        .center_y()
        .child(
            text(section.file_name.clone())
                .font(type_::MONO)
                .color(colors().muted),
        )
        .child(
            text(format!("· {count} · delimiter {}", section.delimiter))
                .font(type_::MONO)
                .color(colors().dim),
        )
}

fn header_row(section: &CodeSection) -> El {
    let titles = (1..=section.columns).map(|number| format!("#{number}"));
    let cells = std::iter::once("Code".to_owned())
        .chain(titles)
        .enumerate()
        .map(|(column, title)| {
            cell_frame(column, text(title).font(type_::SMALL).color(colors().dim))
        });
    let titles = row().h(size::CODE_ROW).center_y().children(cells);
    col().child(titles).child(rule())
}

fn rule() -> El {
    el().w_full().h(size::HAIRLINE).fill(colors().line_strong)
}

fn body_row(
    state: &State,
    section: &CodeSection,
    code_row: &CodeRow,
    position: usize,
    search: &str,
) -> El {
    let chosen_row = state.code_viewer.row == position;
    let cells = (0..=section.columns).map(|column| {
        let selected = chosen_row && state.code_viewer.column == column;
        cell(code_row, column, position, selected, search)
    });
    let line = row()
        .key(format!("code-row-{position}"))
        .h(size::CODE_ROW)
        .center_y()
        .children(cells);
    let line = match chosen_row {
        true => line.fill(colors().raised),
        false => line,
    };
    col().child(line).child(rule())
}

fn cell(code_row: &CodeRow, column: usize, position: usize, selected: bool, search: &str) -> El {
    let shown = match column {
        0 => code_row.shown_code.clone(),
        column => code_row.cell(column).unwrap_or_default().to_owned(),
    };
    let content = match column {
        0 => text(shown.clone()).font(type_::MONO).color(colors().text),
        _ => text(shown.clone())
            .font(type_::SECONDARY)
            .color(colors().muted),
    };
    let highlights: Vec<Span> = ranges_ignoring_case(&shown, search)
        .into_iter()
        .map(|range| {
            Span::new(range.start, range.end)
                .bg(colors().found, 1.5)
                .color(colors().text)
        })
        .collect();
    let content = content.grow(1.0).min_w(0.0).truncate().spans(highlights);
    let framed = cell_frame(column, content)
        .key(code_cell_key(position, column))
        .radius(size::CODE_CELL_RADIUS)
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.select_code_cell(position, column);
        })
        .on_double_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.select_code_cell(position, column);
            state.paste_selected_code_cell(transaction);
        })
        .help(shown);
    match selected {
        true => framed.outline(size::CODE_CELL_RING, -size::CODE_CELL_RING, colors().text),
        false => framed,
    }
}

fn cell_frame(column: usize, content: El) -> El {
    let width = match column {
        0 => size::CODE_COLUMN,
        _ => size::CODE_VARIATION,
    };
    let divider = el()
        .w(size::HAIRLINE)
        .h(size::CODE_ROW - 8.0)
        .fill(colors().line);
    let frame = row().w(width).h(size::CODE_ROW).px(space::L).center_y();
    match column {
        0 => frame.child(content),
        _ => frame.child(divider).child(el().w(space::L)).child(content),
    }
}
