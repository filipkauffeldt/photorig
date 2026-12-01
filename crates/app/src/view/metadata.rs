use cull_core::{Action, ImageRecord};
use rune::{El, col, el, row, spacer, text};

use super::marks::{label_dot, rating_stars, shortcut_chip, tag_square};
use crate::sample::{self, Details};
use crate::state::State;
use crate::theme::{colors, size, space, type_};

pub(super) fn metadata_sidebar(state: &State) -> El {
    let panel = col()
        .key("inspector")
        .w(size::INSPECTOR)
        .h_full()
        .px(space::XL)
        .pt(space::S)
        .gap(space::XXL);
    let Some(record) = state.records.get(state.cursor) else {
        return panel;
    };
    let details = state.shows_sample_content.then_some(&sample::DETAILS);
    panel
        .child(summary(state, record, details))
        .child(caption_field(state, details))
        .child(keyword_chips(state, details))
        .child(iptc_fields(details))
}

fn summary(state: &State, record: &ImageRecord, details: Option<&Details>) -> El {
    col()
        .w_full()
        .gap(space::S)
        .child(el().w_full().pb(space::XS).child(file_line(state, record)))
        .child(fact("Taken", details.map(|details| details.taken), true))
        .child(fact("Camera", details.map(|details| details.camera), false))
        .child(fact(
            "Exposure",
            details.map(|details| details.exposure),
            true,
        ))
}

fn file_line(state: &State, record: &ImageRecord) -> El {
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(
            text(state.image_name(state.cursor))
                .font(type_::MONO_BODY)
                .color(colors().text)
                .truncate(),
        )
        .child(spacer())
        .child(rating_stars(record.rating.0))
        .children(record.label.map(label_dot))
        .child(tag_square(record.tagged))
}

fn fact(name: &'static str, value: Option<&str>, monospaced: bool) -> El {
    let style = if monospaced {
        type_::MONO
    } else {
        type_::SECONDARY
    };
    row()
        .w_full()
        .gap(space::L)
        .child(
            el().w(size::KV_KEY)
                .child(text(name).font(type_::SECONDARY).color(colors().dim)),
        )
        .child(
            text(value.unwrap_or("—").to_owned())
                .font(style)
                .color(colors().text),
        )
}

fn section_heading(title: &'static str, trailing: Option<El>) -> El {
    row()
        .w_full()
        .center_y()
        .child(text(title).font(type_::SECONDARY).color(colors().muted))
        .child(spacer())
        .children(trailing)
}

fn caption_field(state: &State, details: Option<&Details>) -> El {
    let caption = details.map_or(" ", |details| details.caption);
    col()
        .w_full()
        .gap(space::S)
        .child(section_heading(
            "Caption",
            shortcut_chip(state, Action::FocusCaption),
        ))
        .child(
            col()
                .w_full()
                .px(space::L)
                .py(space::M)
                .radius(size::BOX_RADIUS)
                .fill(colors().raised)
                .child(
                    text(caption)
                        .font(type_::CAPTION_BOX)
                        .color(colors().text)
                        .w_full()
                        .wrap(),
                ),
        )
}

fn keyword_chips(state: &State, details: Option<&Details>) -> El {
    let keywords = details.map_or(&[][..], |details| details.keywords);
    col()
        .w_full()
        .gap(space::S)
        .child(section_heading(
            "Keywords",
            shortcut_chip(state, Action::FocusKeywords),
        ))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(space::S)
                .center_y()
                .children(keywords.iter().map(|keyword| keyword_chip(keyword)))
                .child(keyword_input()),
        )
}

fn keyword_chip(keyword: &'static str) -> El {
    row()
        .h(size::CHIP)
        .px(space::M)
        .gap(space::S)
        .radius(size::CHIP_RADIUS)
        .fill(colors().hover)
        .center_y()
        .child(text(keyword).font(type_::SECONDARY).color(colors().text))
        .child(text("✕").font(type_::STARS).color(colors().dim))
}

fn keyword_input() -> El {
    row()
        .h(size::CHIP)
        .px(space::XS)
        .center_y()
        .child(text("Add…").font(type_::SECONDARY).color(colors().dim))
}

fn iptc_fields(details: Option<&Details>) -> El {
    let template = details.map(|details| {
        text(details.template)
            .font(type_::SECONDARY)
            .color(colors().dim)
    });
    let headline = labelled_field("Headline", details.map(|details| details.headline));
    let place = row()
        .w_full()
        .gap(space::L)
        .child(labelled_field("City", details.map(|details| details.city)))
        .child(labelled_field(
            "Country",
            details.map(|details| details.country),
        ));
    col()
        .w_full()
        .gap(space::L)
        .child(section_heading("IPTC", template))
        .child(row().w_full().child(headline))
        .child(place)
}

fn labelled_field(name: &'static str, value: Option<&str>) -> El {
    let input = row()
        .w_full()
        .h(size::FIELD)
        .px(space::L)
        .radius(size::FIELD_RADIUS)
        .fill(colors().raised)
        .center_y()
        .child(
            text(value.unwrap_or_default().to_owned())
                .font(type_::SECONDARY)
                .color(colors().text)
                .truncate(),
        );
    col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::XS)
        .child(text(name).font(type_::SMALL).color(colors().dim))
        .child(input)
}
