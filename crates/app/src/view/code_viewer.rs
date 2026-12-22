use std::borrow::Cow;
use std::rc::Rc;
use std::sync::Arc;

use rune::{El, GrowthSpec, Shadow, Span, Tx, col, el, row, text};
use rune_kit::TextInput;

use crate::metadata::{
    CodeLine, CodeRow, CodeSection, SectionKind, ShownCodes, ranges_ignoring_case,
};
use crate::state::{CodeViewer, MetadataTools, OverlayStack, State, code_cell_key, code_row_key};
use crate::theme::{colors, field_kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

pub(super) fn code_viewer_dialog(metadata_tools: &MetadataTools, viewer: &CodeViewer) -> El {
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
    match metadata_tools.has_code_files() {
        true => dialog
            .child(search_field(viewer))
            .child(sections(metadata_tools, viewer)),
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

struct CodeTable {
    shown: Arc<ShownCodes>,
    code_widths: Vec<f32>,
    search: String,
}

impl CodeTable {
    fn measured(shown: Arc<ShownCodes>, search: &str) -> Self {
        let code_widths = shown.sections.iter().map(code_column_width).collect();
        Self {
            shown,
            code_widths,
            search: search.to_owned(),
        }
    }

    fn min_width_of(&self, section: usize) -> f32 {
        let variations = self.shown.sections[section].columns as f32;
        self.code_widths[section] + variations * size::CODE_VARIATION
    }

    fn width_of_the_rows(&self) -> f32 {
        (0..self.code_widths.len())
            .map(|section| self.min_width_of(section))
            .fold(dialog_content_width(), f32::max)
    }

    fn widest_code_column(&self) -> f32 {
        self.code_widths.iter().copied().fold(0.0, f32::max)
    }

    fn height_of(&self, line: usize) -> f32 {
        match self.shown.lines[line] {
            CodeLine::Heading(section) => size::CODE_ROW + self.gap_above(section),
            CodeLine::ColumnTitles(_) | CodeLine::Row(_) => size::CODE_ROW + size::HAIRLINE,
        }
    }

    fn gap_above(&self, section: usize) -> f32 {
        match section {
            0 => 0.0,
            _ => space::M,
        }
    }

    fn key_of(&self, line: usize) -> Cow<'static, str> {
        match self.shown.lines[line] {
            CodeLine::Heading(section) => format!("code-heading-{section}").into(),
            CodeLine::ColumnTitles(section) => format!("code-titles-{section}").into(),
            CodeLine::Row(position) => code_row_key(position).into(),
        }
    }
}

fn dialog_content_width() -> f32 {
    size::CODE_DIALOG.0 - 2.0 * space::XXL
}

fn sections(metadata_tools: &MetadataTools, viewer: &CodeViewer) -> El {
    let shown = viewer.shown_codes(metadata_tools.codes());
    let list = col()
        .key("code-list")
        .w_full()
        .max_h(size::CODE_DIALOG.1 - size::CODE_CHROME)
        .scroll_xy();
    if shown.lines.is_empty() {
        return overlay_scrolled(
            list.child(text("No matches").font(type_::BODY).color(colors().dim)),
        );
    }
    let table = Rc::new(CodeTable::measured(shown, &viewer.search.text));
    overlay_scrolled(
        list.scroll_margin(table.widest_code_column())
            .child(virtual_lines(table)),
    )
}

fn virtual_lines(table: Rc<CodeTable>) -> El {
    let for_keys = Rc::clone(&table);
    let for_heights = Rc::clone(&table);
    let for_lines = Rc::clone(&table);
    col()
        .key("code-lines")
        .w_full()
        .min_w(table.width_of_the_rows())
        .growth(GrowthSpec::default())
        .virtual_rows(
            table.shown.lines.len(),
            size::CODE_ROW + size::HAIRLINE,
            move |_: &State, line| for_keys.key_of(line),
            move |state: &State, line| line_at(&state.overlay, &for_lines, line),
        )
        .virtual_row_heights(move |_: &State, line| for_heights.height_of(line))
        .virtual_rows_version(table.shown.generation())
        .virtual_row_heights_version(table.shown.generation())
}

fn line_at(overlay: &OverlayStack, table: &CodeTable, line: usize) -> El {
    let Some(viewer) = overlay.code_viewer() else {
        return el();
    };
    match table.shown.lines[line] {
        CodeLine::Heading(section) => heading_line(table, section),
        CodeLine::ColumnTitles(section) => {
            header_row(&table.shown.sections[section], table.code_widths[section])
                .min_w(table.min_width_of(section))
        }
        CodeLine::Row(position) => body_line(viewer, table, position),
    }
}

fn body_line(viewer: &CodeViewer, table: &CodeTable, position: usize) -> El {
    let Some(shown_row) = table.shown.row_at(position) else {
        return el();
    };
    let section = shown_row.section_position;
    let line = TableLine {
        code_width: table.code_widths[section],
        position,
    };
    body_row(
        viewer,
        shown_row.section,
        shown_row.row,
        line,
        &table.search,
    )
    .min_w(table.min_width_of(section))
}

fn heading_line(table: &CodeTable, section: usize) -> El {
    let gap_above = table.gap_above(section);
    col()
        .w_full()
        .h(size::CODE_ROW + gap_above)
        .justify_end()
        .child(heading(&table.shown.sections[section], &table.search).sticky_left(0.0))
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
    let (singular, delimiter) = match section.kind {
        SectionKind::CodeFile { delimiter } => ("code", format!(" · delimiter {delimiter}")),
        SectionKind::HotCodes => ("name", String::new()),
    };
    let count = match search.is_empty() {
        true if section.total == 1 => format!("1 {singular}"),
        true => format!("{} {singular}s", section.total),
        false => format!("{} of {} {singular}s", section.rows.len(), section.total),
    };
    row()
        .gap(space::S)
        .center_y()
        .child(
            text(section.title.clone())
                .font(type_::MONO)
                .color(colors().muted),
        )
        .child(
            text(format!("· {count}{delimiter}"))
                .font(type_::MONO)
                .color(colors().dim),
        )
}

fn header_row(section: &CodeSection, code_width: f32) -> El {
    let title = |title: String| text(title).font(type_::SMALL).color(colors().dim);
    let code_title = match section.kind {
        SectionKind::CodeFile { .. } => "Code",
        SectionKind::HotCodes => "Name",
    };
    let code = pinned(
        cell_frame(0, code_width, title(code_title.to_owned())),
        colors().sheet,
    );
    let variations = (1..=section.columns).map(|number| {
        let column_title = match section.kind {
            SectionKind::CodeFile { .. } => format!("#{number}"),
            SectionKind::HotCodes => "Value".to_owned(),
        };
        cell_frame(number, code_width, title(column_title))
    });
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
