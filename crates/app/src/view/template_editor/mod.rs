mod footer;
mod list;
mod marks;
mod prompt;
mod rows;
mod tokens;

use rune::{El, ScrollSpec, Tx, col, row, text};
use rune_kit::{IconButton, IconButtonVariant, SegmentedControl};
use rune_theme_opencode::icons;

use crate::state::{State, TemplateEditor};
use crate::template_draft::EditorTab;
use crate::theme::{self, colors, kit, size, space, type_};
use crate::view::overlay_scroll::overlay_scrolled;

const TABS_IN_A_ROW: usize = 5;

pub(super) fn editor_dialog(state: &State, editor: &TemplateEditor, popups: &mut Vec<El>) -> El {
    let (width, height) = size::TEMPLATE_EDITOR;
    row()
        .key("template-editor")
        .w(width)
        .h(height)
        .items_stretch()
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .clip_rounded(size::SHEET_RADIUS)
        .child(list::template_list(editor))
        .child(edited_template(state, editor, popups))
        .children(prompt::unsaved_changes_prompt(editor))
}

fn edited_template(state: &State, editor: &TemplateEditor, popups: &mut Vec<El>) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(space::XXL)
        .py(space::L)
        .gap(space::L)
        .child(header(editor))
        .child(tabs(editor))
        .child(overlay_scrolled(tab_page(state, editor, popups)))
        .child(footer::editor_footer(state, editor))
}

fn header(editor: &TemplateEditor) -> El {
    let path = editor
        .file
        .as_ref()
        .map(|file| photorig_core::path::display_path(&file.path));
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close template editor")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_template_editor_asking_about_changes(transaction);
        })
        .build(kit())
        .key("editor-close");
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::M)
        .center_y()
        .child(
            text(editor.title())
                .key("editor-name")
                .font(type_::TITLE)
                .color(colors().text),
        )
        .child(
            text(path.unwrap_or_default())
                .key("editor-path")
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                .font(type_::MONO)
                .color(colors().dim),
        )
        .child(close)
}

fn tabs(editor: &TemplateEditor) -> El {
    let rows = (const { &EditorTab::ALL }.chunks(TABS_IN_A_ROW).enumerate())
        .map(|(position, tabs)| tab_row(editor, position, tabs));
    col()
        .key("editor-tabs")
        .w_full()
        .gap(space::XS)
        .children(rows)
}

fn tab_row(editor: &TemplateEditor, position: usize, tabs: &'static [EditorTab]) -> El {
    let titles: Vec<&str> = tabs.iter().map(|tab| tab.title()).collect();
    let shown = tabs.iter().position(|&tab| tab == editor.tab);
    let sections = SegmentedControl::new(&titles, shown)
        .label("Section")
        .fit()
        .on_pick(move |state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            if let Some(&tab) = tabs.get(picked) {
                state.show_editor_tab(tab);
            }
        })
        .build(theme::segmented_kit())
        .key(format!("editor-tabs-{position}"));
    row().w_full().child(sections)
}

fn tab_page(state: &State, editor: &TemplateEditor, popups: &mut Vec<El>) -> El {
    let tab = editor.tab;
    let page = col()
        .key(format!("editor-page-{}", tab.title()))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(space::S)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    match tab {
        EditorTab::Marks => page.children(marks::mark_rows(&editor.draft)),
        _ => page.children(rows::field_rows(state, editor, tab.fields(), popups)),
    }
}

fn editor_row(included: El, label: &'static str, dimmed: bool, value: El, mode: Option<El>) -> El {
    let ink = match dimmed {
        true => colors().dim,
        false => colors().muted,
    };
    let label = row()
        .w(size::TEMPLATE_LABEL)
        .h(size::FIELD)
        .center_y()
        .child(text(label).font(type_::SECONDARY).color(ink));
    let mode_column = row()
        .w(size::TEMPLATE_MODE)
        .h(size::FIELD)
        .center_y()
        .children(mode);
    row()
        .w_full()
        .gap(space::M)
        .child(
            row()
                .w(size::TEMPLATE_CHECKBOX)
                .h(size::FIELD)
                .center_y()
                .child(included),
        )
        .child(label)
        .child(value)
        .child(mode_column)
}
