mod actions;
mod fields;
mod group;
mod histogram;
mod info;
mod info_sample;
mod keywords;
mod marks_row;

pub(super) use info::info_preview;

use photorig_core::{ImageId, MetadataFields};
use rune::{El, ScrollSpec, col};

use crate::metadata::{ALWAYS_SHOWN, Field, FoldedGroup, Shared, field_text, shared};
use crate::settings::PanelEdge;
use crate::state::State;
use crate::theme::space;

struct Panel<'state> {
    state: &'state State,
    photos: Vec<(ImageId, &'state MetadataFields)>,
}

impl Panel<'_> {
    fn edits_one_photo(&self) -> bool {
        !self.state.browsing.has_several_selected()
    }

    fn shared_text(&self, field: Field) -> Shared<String> {
        shared(
            self.photos
                .iter()
                .map(|(_, fields)| field_text(field, fields)),
        )
    }
}

pub(super) fn metadata_sidebar(state: &State) -> El {
    col()
        .key("inspector")
        .w(state.panel_length(PanelEdge::Metadata))
        .h_full()
        .child(scrolling_panel(state))
        .child(actions::action_bar(state))
}

fn scrolling_panel(state: &State) -> El {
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
    if state.photos.records().is_empty() {
        return sidebar;
    }
    if state.browsing.has_too_many_selected_to_summarize() {
        return sidebar.child(info::selection_count(state));
    }
    let panel = Panel {
        state,
        photos: state
            .selected_photos()
            .into_iter()
            .filter_map(|photo| Some((photo, state.metadata.fields(photo)?)))
            .collect(),
    };
    let sidebar = sidebar.child(info::info_rows(state));
    if panel.photos.is_empty() {
        return sidebar;
    }
    sidebar
        .child(always_shown_fields(&panel))
        .child(folded_groups(&panel))
}

fn folded_groups(panel: &Panel) -> El {
    col()
        .w_full()
        .gap(space::XXS)
        .children(FoldedGroup::ALL.map(|group| group::folded_group(panel, group)))
}

fn always_shown_fields(panel: &Panel) -> El {
    col()
        .w_full()
        .gap(space::L)
        .children(ALWAYS_SHOWN.map(|field| fields::labelled_field(panel, field)))
}
