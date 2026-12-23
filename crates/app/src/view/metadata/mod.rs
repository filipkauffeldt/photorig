mod actions;
mod fields;
mod group;
mod histogram;
mod info;
mod info_sample;
mod keywords;
mod marks_row;

pub(super) use actions::ACTION_ROWS;
pub(super) use info::info_preview;
pub(super) use keywords::keyword_suggestions;

use photorig_core::{ImageId, MetadataFields};
use rune::{El, ScrollSpec, col};

use crate::info_rows::HiddenInfoRows;
use crate::metadata::{
    ALWAYS_SHOWN, EditedPhotos, Field, FoldedGroup, Shared, field_text, shared, shown_value,
};
use crate::panels::PanelEdge;
use crate::settings::{NameKind, NameTruncation};
use crate::sidebar_layout::SidebarLayout;
use crate::spelling::SpellCheck;
use crate::state::{Browsing, Histograms, Inspector, Photos, State, selected_photos};
use crate::theme::space;
use crate::view::overlay_scroll::overlay_scrolled;
use crate::voice_memo::VoiceMemos;

struct Panel<'state> {
    photos: Vec<(ImageId, &'state MetadataFields)>,
    browsing: &'state Browsing,
    inspector: &'state Inspector,
    sidebar_layout: &'state SidebarLayout,
    spelling: SpellCheck<'state>,
}

impl Panel<'_> {
    fn edits_one_photo(&self) -> bool {
        !self.browsing.has_several_selected()
    }

    fn shared_text(&self, field: Field) -> Shared<String> {
        shared(
            self.photos
                .iter()
                .map(|(_, fields)| shown_value(field, &field_text(field, fields)).to_owned()),
        )
    }
}

struct InspectorParts<'a> {
    photos: &'a Photos,
    browsing: &'a Browsing,
    metadata: &'a EditedPhotos,
    inspector: &'a Inspector,
    sidebar_layout: &'a SidebarLayout,
    histograms: &'a Histograms,
    hidden_info_rows: &'a HiddenInfoRows,
    voice_memos: &'a VoiceMemos,
    file_name_truncation: NameTruncation,
    spelling: SpellCheck<'a>,
}

impl<'a> InspectorParts<'a> {
    fn of(state: &'a State) -> Self {
        Self {
            photos: &state.photos,
            browsing: &state.browsing,
            metadata: &state.metadata,
            inspector: &state.inspector,
            sidebar_layout: &state.sidebar_layout,
            histograms: &state.histograms,
            hidden_info_rows: &state.settings.general.hidden_info_rows,
            voice_memos: &state.voice_memos,
            file_name_truncation: state.settings.general.truncation_of(NameKind::File),
            spelling: SpellCheck {
                on: state.settings.general.check_spelling,
                codes: state.metadata_tools.codes().set(),
            },
        }
    }
}

pub(super) fn metadata_sidebar(state: &State, popups: &mut Vec<El>) -> El {
    let parts = InspectorParts::of(state);
    col()
        .key("inspector")
        .w(state.window.panels.length_of(PanelEdge::Metadata))
        .h_full()
        .child(overlay_scrolled(scrolling_panel(&parts, popups)))
        .child(actions::action_bar(
            &state.metadata_tools,
            state.metadata_tools.active_template_file.as_deref(),
        ))
}

fn scrolling_panel(parts: &InspectorParts, popups: &mut Vec<El>) -> El {
    let sidebar = col()
        .key("inspector-scroll")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .px(space::XL)
        .pt(space::S)
        .pb(space::XL)
        .gap(space::XXL);
    if parts.photos.records().is_empty() {
        return sidebar;
    }
    if parts.browsing.has_too_many_selected_to_summarize() {
        return sidebar.child(info::selection_count(parts));
    }
    let selected = selected_photos(parts.photos, parts.browsing);
    let opened: Vec<_> = (selected.iter())
        .filter_map(|&photo| Some((photo, parts.metadata.fields(photo)?)))
        .collect();
    let every_selected_photo_is_open = opened.len() == selected.len();
    let panel = Panel {
        photos: if every_selected_photo_is_open {
            opened
        } else {
            Vec::new()
        },
        browsing: parts.browsing,
        inspector: parts.inspector,
        sidebar_layout: parts.sidebar_layout,
        spelling: parts.spelling,
    };
    let sidebar = sidebar.child(info::info_rows(parts));
    if panel.photos.is_empty() {
        return sidebar;
    }
    sidebar
        .child(always_shown_fields(&panel, popups))
        .child(folded_groups(&panel, popups))
}

fn folded_groups(panel: &Panel, popups: &mut Vec<El>) -> El {
    col()
        .w_full()
        .gap(space::XXS)
        .children(FoldedGroup::ALL.map(|group| group::folded_group(panel, group, popups)))
}

fn always_shown_fields(panel: &Panel, popups: &mut Vec<El>) -> El {
    col()
        .w_full()
        .gap(space::L)
        .children(ALWAYS_SHOWN.map(|field| fields::labelled_field(panel, field, popups)))
}
