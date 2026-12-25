mod batch_jobs;
mod cards;
mod chips;
mod close_all;
mod code_viewer;
mod compare;
mod context_menu;
mod copy_fields;
mod crop;
mod crop_tool;
mod detail_filters;
mod export;
pub(crate) mod field_menu;
mod file_ops;
mod files_not_shown;
mod filmstrip;
mod find_replace;
mod focus;
mod folded_filters;
mod folder_switcher;
mod footer;
mod glyphs;
mod grid;
mod header;
mod ingest;
mod mark_filters;
mod marks;
mod metadata;
mod name_cut;
mod no_picture;
mod overlay_scroll;
mod peaking;
mod photo_name;
mod picture;
mod problem;
mod quit;
mod release_notes;
mod resize_control;
mod resize_handle;
pub(crate) mod send_options;
mod settings;
mod shortcuts;
mod sidebar;
mod single;
mod source_type_choice;
pub(crate) mod stops;
mod template_editor;
mod template_picker;
mod toast;
mod turn_cursor;
mod unsaved_notice;
mod update_notice;
mod update_question;
pub(crate) mod update_status;
mod upload_dialog;
mod uploads_list;
mod video;
mod watermark_control;

use rune::{El, Tx, col, el, row, spacer, text};
use rune_kit::{IconButton, IconButtonVariant};
use rune_theme_opencode::icons;

use resize_handle::resize_handle;

use crate::panels::{PanelEdge, Panels};
use crate::state::{Browsing, Overlay, Photos, State, ViewMode};
use crate::theme::{colors, kit, size, type_};

pub(crate) fn window(state: &State, display_scale: f32) -> El {
    let mut popups = Vec::new();
    let overlay = overlay(state, &mut popups);
    let backdrop = row()
        .w_full()
        .h_full()
        .fill(colors().base)
        .py(size::INSET)
        .pr(size::INSET);
    let backdrop = match state.window.panels.sidebar {
        true => backdrop.child(sidebar::sidebar(state)),
        false => backdrop.pl(size::INSET),
    };
    el().w_full()
        .h_full()
        .on_layout_tx(|state: &mut State, rect, transaction: &mut Tx| {
            state
                .window
                .resize_window(rect[2], rect[3], transaction.scale());
        })
        .on_button(State::step_through_photos_by_mouse_button)
        .child(backdrop.child(sheet(state, display_scale, &mut popups)))
        .children(sidebar_handle(&state.window.panels))
        .children(overlay)
        .children(context_menu::photo_menu_layer(state))
        .children(context_menu::folder_menu_layer(
            &state.folder_list,
            &state.menus,
        ))
        .children(context_menu::template_menu_layer(&state.metadata_tools))
        .children(context_menu::sort_menu_layer(&state.settings, &state.menus))
        .children(metadata::keyword_suggestions(state))
        .children(popups)
        .children(field_menu::field_menu_layer(&state.menus))
        .children(toast::toast(state))
        .children(problem::problem_details_layer(state))
}

fn greyed_out_without_photos(control: El, photos: &Photos) -> El {
    match photos.has_photos() {
        true => control,
        false => control.inert().opacity(size::DISABLED),
    }
}

fn giving_way_first(leading: impl IntoIterator<Item = El>, kept: El, gap: f32) -> El {
    let gap_closing_with_the_leading_parts = el();
    let leading = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(gap)
        .center_y()
        .clip_rounded(0.0)
        .children(leading)
        .child(gap_closing_with_the_leading_parts);
    row().shrink().center_y().child(leading).child(kept)
}

fn sidebar_handle(panels: &Panels) -> Option<El> {
    let seam = panels.length_of(PanelEdge::Sidebar);
    let handle = resize_handle(PanelEdge::Sidebar).pin(
        Some(seam - size::HANDLE / 2.0),
        Some(size::INSET),
        None,
        Some(size::INSET),
    );
    panels.sidebar.then_some(handle)
}

fn overlay(state: &State, popups: &mut Vec<El>) -> Option<El> {
    let dialog = match &state.overlay.top {
        Overlay::None => return None,
        Overlay::CopyFields => return Some(copy_fields::copy_fields_popover(&state.settings)),
        Overlay::BatchJobs => return Some(batch_jobs::batch_jobs_popover(&state.batch_jobs)),
        Overlay::Filters => return Some(folded_filters::filter_popover(state)),
        Overlay::FindReplace(dialog) => {
            return Some(find_replace::find_replace_sheet(state, dialog));
        }
        Overlay::Shortcuts => shortcuts::shortcut_list(&state.keys),
        Overlay::Settings(window) => settings::settings_dialog(state, window, popups),
        Overlay::Ingest => ingest::ingest_dialog(state),
        Overlay::QuitConfirmation => quit::quit_dialog(state),
        Overlay::ConfirmDelete => file_ops::delete_dialog(&state.photos, &state.browsing),
        Overlay::ConfirmCloseAll => close_all::close_all_dialog(&state.folder_list),
        Overlay::ConfirmDiscard(question) => unsaved_notice::discard_dialog(question),
        Overlay::Rename(window) => file_ops::rename_dialog(state, window),
        Overlay::ShiftTime(window) => {
            file_ops::shift_time_dialog(&state.photos, &state.browsing, window)
        }
        Overlay::CodeViewer(viewer) => {
            code_viewer::code_viewer_dialog(&state.metadata_tools, viewer)
        }
        Overlay::UploadDialog(dialog) => upload_dialog::upload_dialog(state, dialog, popups),
        Overlay::Export(dialog) => {
            let targets = state.browsing.action_targets();
            let is_resized = dialog.resize.pixels().is_some();
            let cropped_count = match dialog.apply_crop {
                true => (targets.iter())
                    .filter(|&&photo| state.photos.crop_to_export(photo, is_resized).is_some())
                    .count(),
                false => 0,
            };
            let selects_a_video = state.photos.holds_a_video_among(targets);
            export::export_dialog(
                dialog,
                selects_a_video,
                cropped_count,
                state.small_preview_line(),
            )
        }
        Overlay::TemplatePicker => template_picker::template_dialog(&state.metadata_tools),
        Overlay::TemplateEditor(editor) => template_editor::editor_dialog(state, editor, popups),
        Overlay::FolderSwitcher => folder_switcher::switcher_panel(state),
        Overlay::UpdateQuestion => update_question::update_question(),
        Overlay::ReleaseNotes => release_notes::release_notes_sheet(&state.updates),
    };
    let scrim = el()
        .key("scrim")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(colors().scrim)
        .padding(size::INSET)
        .center()
        .child(
            dialog
                .max_h_full()
                .child(dialog_corner())
                .modal_tx(true, dismiss_dialog),
        );
    Some(scrim)
}

fn dismiss_dialog(state: &mut State, transaction: &mut Tx) {
    match &state.overlay.top {
        Overlay::TemplateEditor(_) => state.close_template_editor_asking_about_changes(transaction),
        _ => state.close_overlay(),
    }
}

pub(crate) const FIND_SHEET: &str = find_replace::FIND_SHEET;
pub(crate) const CROP_ANGLE: &str = crop_tool::ANGLE;
pub(crate) const CROP_ANGLE_FIELD: &str = crop_tool::ANGLE_FIELD;
pub(crate) const CROP_BAR: &str = crop_tool::BAR;
pub(crate) const CROP_RATIO: &str = crop_tool::RATIO;

const DIALOG_CORNER: &str = "dialog-corner";

fn dialog_corner() -> El {
    el().key(DIALOG_CORNER)
        .pin(None, None, Some(0.0), Some(0.0))
}

fn sheet(state: &State, display_scale: f32, popups: &mut Vec<El>) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line)
        .radius(size::SHEET_RADIUS)
        .child(header::sheet_header(state))
        .child(sheet_body(state, display_scale, popups))
        .child(footer::sheet_footer(state))
}

fn sheet_body(state: &State, display_scale: f32, popups: &mut Vec<El>) -> El {
    let photos = match state.browsing.view_mode() {
        ViewMode::Grid => grid::thumbnail_grid(state),
        ViewMode::Single { zoomed } => single::single_view(state, zoomed, display_scale),
        ViewMode::Compare { .. } => compare::compare_view(state, display_scale),
    };
    let body = row().w_full().grow(1.0).min_h(0.0).child(photos);
    if !shows_the_metadata_panel(&state.browsing, &state.window.panels) {
        return body;
    }
    body.child(resize_handle(PanelEdge::Metadata))
        .child(metadata::metadata_sidebar(state, popups))
}

fn shows_the_metadata_panel(browsing: &Browsing, panels: &Panels) -> bool {
    panels.metadata && browsing.focused_index().is_some()
}

pub(super) fn dialog_header(title: &'static str, close_key: &'static str) -> El {
    let close = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Close dialog")
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.close_overlay();
        })
        .build(kit())
        .key(close_key);
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .center_y()
        .child(
            text(title.to_owned())
                .font(type_::TITLE)
                .color(colors().text),
        )
        .child(spacer())
        .child(close)
}
