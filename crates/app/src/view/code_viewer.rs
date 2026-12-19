use rune::{El, ScrollSpec, Shadow, Span, Tx, col, el, row, text};
use rune_kit::TextInput;

use crate::metadata::{CodeRow, CodeSection, ranges_ignoring_case};
use crate::state::{CodeViewer, State, code_cell_key};
use crate::theme::{colors, field_kit, size, space, type_};

pub(super) fn code_viewer_dialog(state: &State, viewer: &CodeViewer) -> El {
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
    match state.metadata_tools.has_code_files() {
        true => dialog
            .child(search_field(viewer))
            .child(sections(state, viewer)),
        false => dialog.child(
            text("No code replacement files")
                .key("no-code-files")
                .font(type_::BODY)
                .color(colors().dim),
        ),
    }
}

fn search_field(viewer: &CodeViewer) -> El {
    TextInput::new(&viewer.search)
        .label("Search codes")
        .placeholder("Search codes or text…")
        .width(None)
        .on_edit_opt(|state: &mut State| state.code_search_mut())
        .on_change(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.code_search_changed();
        })
        .build(field_kit())
        .key("code-search")
}

fn sections(state: &State, viewer: &CodeViewer) -> El {
    let shown = viewer.shown_codes(state.metadata_tools.codes());
    let search = viewer.search.text.as_str();
    let mut first_row = 0;
    let mut blocks = Vec::new();
    for section in &shown.sections {
        blocks.push(section_block(viewer, section, first_row, search));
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

fn section_block(viewer: &CodeViewer, section: &CodeSection, first_row: usize, search: &str) -> El {
    let code_width = code_column_width(section);
    let rows = section.rows.iter().enumerate().map(|(position, code_row)| {
        let line = TableLine {
            code_width,
            position: first_row + position,
        };
        body_row(viewer, section, code_row, line, search)
    });
    let table = col()
        .w_full()
        .gap(0.0)
        .child(header_row(section, code_width))
        .children(rows);
    let sideways = row()
        .w_full()
        .scroll_x()
        .scroll_margin(code_width)
        .child(table);
    col()
        .w_full()
        .gap(space::S)
        .child(heading(section, search))
        .child(sideways)
}

fn code_column_width(section: &CodeSection) -> f32 {
    let (widest, _) = rune::text::measure(&section.widest_code, &[], type_::MONO, None);
    let (narrowest, broadest) = size::CODE_COLUMN;
    (widest.ceil() + 2.0 * space::L).clamp(narrowest, broadest)
}

#[derive(Clone, Copy)]
struct TableLine {
    code_width: f32,
    position: usize,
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

fn header_row(section: &CodeSection, code_width: f32) -> El {
    let title = |title: String| text(title).font(type_::SMALL).color(colors().dim);
    let code = pinned(
        cell_frame(0, code_width, title("Code".to_owned())),
        colors().sheet,
    );
    let variations = (1..=section.columns)
        .map(|number| cell_frame(number, code_width, title(format!("#{number}"))));
    let titles = row()
        .w_full()
        .h(size::CODE_ROW)
        .center_y()
        .child(code)
        .children(variations);
    col().w_full().child(titles).child(rule())
}

fn rule() -> El {
    el().w_full().h(size::HAIRLINE).fill(colors().line_strong)
}

fn body_row(
    viewer: &CodeViewer,
    section: &CodeSection,
    code_row: &CodeRow,
    line: TableLine,
    search: &str,
) -> El {
    let chosen_row = viewer.row == line.position;
    let row_fill = match chosen_row {
        true => colors().raised,
        false => colors().sheet,
    };
    let cells = (0..=section.columns).map(|column| {
        let selected = chosen_row && viewer.column == column;
        let framed = cell(code_row, column, line, selected, search);
        match column {
            0 => pinned(framed, row_fill),
            _ => framed,
        }
    });
    let shown_line = row()
        .key(format!("code-row-{}", line.position))
        .w_full()
        .h(size::CODE_ROW)
        .center_y()
        .fill(row_fill)
        .children(cells);
    col().w_full().child(shown_line).child(rule())
}

fn pinned(code_cell: El, fill: rune::Color) -> El {
    code_cell.sticky_left(0.0).fill(fill).stuck_shadow(Shadow {
        x: size::HAIRLINE,
        color: colors().line_strong,
        ..Shadow::default()
    })
}

fn cell(code_row: &CodeRow, column: usize, line: TableLine, selected: bool, search: &str) -> El {
    let position = line.position;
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
    let framed = cell_frame(column, line.code_width, content)
        .key(code_cell_key(position, column))
        .radius(size::CODE_CELL_RADIUS)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.select_code_cell(position, column);
        })
        .on_double_press(move |state: &mut State, transaction: &mut Tx| {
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

fn cell_frame(column: usize, code_width: f32, content: El) -> El {
    let frame = row().h(size::CODE_ROW).px(space::L).center_y();
    match column {
        0 => frame.w(code_width).min_w(code_width).child(content),
        _ => frame
            .w(size::CODE_VARIATION)
            .min_w(size::CODE_VARIATION)
            .grow(1.0)
            .child(column_divider())
            .child(el().w(space::L))
            .child(content),
    }
}

fn column_divider() -> El {
    el().w(size::HAIRLINE)
        .h(size::CODE_ROW - 8.0)
        .fill(colors().line)
}
