//! The metadata sidebar. Its fields are drawn, not editable: caption and keyword editing is a
//! later package.

use cull_core::Action;
use rune::{El, col, el, row, spacer, text};

use super::{chord_chip, label_dot, stars, tag_square};
use crate::sample::{self, Details};
use crate::state::State;
use crate::theme::{colors, size, space, type_};

pub fn inspector(s: &State) -> El {
    let panel = col()
        .key("inspector")
        .w(size::INSPECTOR)
        .h_full()
        .px(space::XL)
        .pt(space::S)
        .gap(space::XXL);
    if s.records.is_empty() {
        return panel;
    }
    let details = s.sample.then_some(&sample::DETAILS);
    panel
        .child(summary(s, details))
        .child(caption(s, details))
        .child(keywords(s, details))
        .child(iptc(details))
}

fn summary(s: &State, details: Option<&Details>) -> El {
    let c = colors();
    let record = &s.records[s.cursor];
    let mut head = row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(
            text(s.name(s.cursor))
                .font(type_::MONO_BODY)
                .color(c.text)
                .truncate(),
        )
        .child(spacer())
        .child(stars(record.rating.0));
    if let Some(label) = record.label {
        head = head.child(label_dot(label));
    }
    head = head.child(tag_square(record.tagged));

    let line = |key: &str, value: Option<&str>, mono: bool| {
        row()
            .w_full()
            .gap(space::L)
            .child(
                el().w(size::KV_KEY)
                    .child(text(key.to_owned()).font(type_::SECONDARY).color(c.dim)),
            )
            .child(
                text(value.unwrap_or("—").to_owned())
                    .font(if mono { type_::MONO } else { type_::SECONDARY })
                    .color(c.text),
            )
    };
    col()
        .w_full()
        .gap(space::S)
        .child(el().w_full().pb(space::XS).child(head))
        .child(line("Taken", details.map(|d| d.taken), true))
        .child(line("Camera", details.map(|d| d.camera), false))
        .child(line("Exposure", details.map(|d| d.exposure), true))
}

/// A section's title with the chord that focuses it.
fn heading(title: &str, trailing: Option<El>) -> El {
    let mut heading = row()
        .w_full()
        .center_y()
        .child(
            text(title.to_owned())
                .font(type_::SECONDARY)
                .color(colors().muted),
        )
        .child(spacer());
    if let Some(trailing) = trailing {
        heading = heading.child(trailing);
    }
    heading
}

fn caption(s: &State, details: Option<&Details>) -> El {
    let c = colors();
    let body = match details {
        Some(d) => text(format!("{} {}", d.caption_date, d.caption)).color(c.text),
        None => text("Add a caption…").color(c.dim),
    };
    col()
        .w_full()
        .gap(space::S)
        .child(heading("Caption", chord_chip(s, Action::FocusCaption)))
        .child(
            col()
                .w_full()
                .px(space::L)
                .py(space::M)
                .radius(size::BOX_RADIUS)
                .fill(c.raised)
                .child(body.font(type_::CAPTION_BOX).w_full().wrap()),
        )
}

fn keywords(s: &State, details: Option<&Details>) -> El {
    let c = colors();
    let chips = details.map_or(&[][..], |d| d.keywords).iter().map(|word| {
        row()
            .h(size::CHIP)
            .px(space::M)
            .gap(space::S)
            .radius(size::CHIP_RADIUS)
            .fill(c.hover)
            .center_y()
            .child(text(*word).font(type_::SECONDARY).color(c.text))
            .child(text("✕").font(type_::STARS).color(c.dim))
    });
    col()
        .w_full()
        .gap(space::S)
        .child(heading("Keywords", chord_chip(s, Action::FocusKeywords)))
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(space::S)
                .center_y()
                .children(chips)
                .child(
                    row()
                        .h(size::CHIP)
                        .px(space::XS)
                        .center_y()
                        .child(text("Add keyword…").font(type_::SECONDARY).color(c.dim)),
                ),
        )
}

fn iptc(details: Option<&Details>) -> El {
    let c = colors();
    let field = |label: &str, value: Option<&str>| {
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(space::XS)
            .child(text(label.to_owned()).font(type_::SMALL).color(c.dim))
            .child(
                row()
                    .w_full()
                    .h(size::FIELD)
                    .px(space::L)
                    .radius(size::FIELD_RADIUS)
                    .fill(c.raised)
                    .center_y()
                    .child(
                        text(value.unwrap_or_default().to_owned())
                            .font(type_::SECONDARY)
                            .color(c.text)
                            .truncate(),
                    ),
            )
    };
    let template = details.map_or("No template", |d| d.template);
    col()
        .w_full()
        .gap(space::L)
        .child(heading(
            "IPTC",
            Some(text(template).font(type_::SECONDARY).color(c.dim)),
        ))
        .child(
            row()
                .w_full()
                .child(field("Headline", details.map(|d| d.headline))),
        )
        .child(
            row()
                .w_full()
                .gap(space::L)
                .child(field("City", details.map(|d| d.city)))
                .child(field("Country", details.map(|d| d.country))),
        )
}
