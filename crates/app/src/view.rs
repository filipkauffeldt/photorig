//! The top bar, the grid (contact sheet) and the loupe.

use cull_core::ColorLabel;
use rune::{Color, Cx, El, GrowthSpec, ScrollSpec, SurfaceFit, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Keybind, SegmentedControl};

use crate::state::{Layout, State};
use crate::theme::{self, kit, size, space, type_};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let body = if s.loupe_open {
        loupe(s, cx.env().scale)
    } else {
        grid(s)
    };
    col()
        .w_full()
        .h_full()
        .fill(kit().c.bg_base)
        .child(top_bar(s))
        .child(el().w_full().h(size::HAIRLINE).fill(kit().c.border_muted))
        .child(body)
}

/// An element covering its parent.
fn cover() -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

fn top_bar(s: &State) -> El {
    let k = kit();
    let mut bar = row()
        .key("top-bar")
        .w_full()
        .h(size::TOP_BAR)
        .px(space::M)
        .gap(space::M)
        .center_y();
    bar = if s.loupe_open {
        loupe_bar(s, bar)
    } else {
        grid_bar(s, bar)
    };
    for warning in &s.keys.warnings {
        bar = bar.child(
            text(format!("Keymap: {warning}"))
                .font(type_::LABEL)
                .color(k.c.warning.fg)
                .truncate(),
        );
    }
    bar
}

fn grid_bar(s: &State, bar: El) -> El {
    let k = kit();
    let tagged = s.records.iter().filter(|r| r.tagged).count();
    let counts = [
        format!("{} images", thousands(s.len())),
        format!("{} tagged", thousands(tagged)),
    ];
    // Placeholders: sorting and filtering belong to a later package.
    let sort = SegmentedControl::new(&["Capture time", "Filename"], Some(0))
        .label("Sort")
        .fit()
        .build(k);
    let filter = SegmentedControl::new(&["All", "Tagged", "Rated"], Some(0))
        .label("Filter")
        .fit()
        .build(k);
    bar.child(
        text(s.title.clone())
            .font(type_::TITLE)
            .color(k.c.text_base),
    )
    .children(counts.map(|c| text(c).font(type_::LABEL).color(k.c.text_muted)))
    .child(spacer())
    .child(sort)
    .child(filter)
}

fn loupe_bar(s: &State, bar: El) -> El {
    let k = kit();
    let Some(record) = s.records.get(s.cursor) else {
        return bar;
    };
    let back = Button::new("‹  Grid")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .on_press_tx(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.close_loupe(tx);
        })
        .build(k);
    let position = format!("{} of {}", thousands(s.cursor + 1), thousands(s.len()));
    let zoom = SegmentedControl::new(&["Fit", "100%"], Some(usize::from(s.zoomed)))
        .label("Zoom")
        .fit()
        .on_pick(|s: &mut State, picked, tx: &mut Tx| {
            tx.instant();
            s.set_zoom(picked == 1, tx);
        })
        .build(k);

    let mut bar = bar
        .child(back)
        .child(
            text(s.name(s.cursor))
                .font(type_::TITLE)
                .color(k.c.text_base),
        )
        .child(text(position).font(type_::LABEL).color(k.c.text_muted));
    if record.tagged {
        bar = bar.child(tag_badge());
    }
    if record.rating.0 > 0 {
        bar = bar.child(stars(record.rating.0).color(k.c.text_base));
    }
    if let Some(label) = record.label {
        bar = bar.child(
            row()
                .gap(space::XS)
                .center_y()
                .child(label_dot(label))
                .child(
                    text(theme::label_name(label))
                        .font(type_::LABEL)
                        .color(k.c.text_muted),
                ),
        );
    }
    bar.child(spacer())
        .child(Keybind::new(&["Z"]).build(k))
        .child(zoom)
}

fn grid(s: &State) -> El {
    if s.records.is_empty() {
        return el().w_full().grow(1.0).center().child(
            text("No images in this folder")
                .font(type_::HEADING)
                .color(kit().c.text_muted),
        );
    }
    let layout = s.layout();
    let rows = s.len().div_ceil(layout.columns);
    let offset = s.grid_offset.clone();
    col()
        .key("grid")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| offset.set(position.offset[1]))
        .on_layout(|s: &mut State, rect| s.grid_width = rect[2])
        .child(
            col()
                .key("rows")
                .w_full()
                .py(space::XS)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    rows,
                    layout.cell,
                    |_: &State, row| format!("r{row}").into(),
                    grid_row,
                )
                // Keys depend only on these, so a commit need not ask for all of them.
                .virtual_rows_version((layout.columns, s.len()))
                .on_visible_rows(|s: &mut State, rows| {
                    s.show_rows(rows);
                    false
                }),
        )
}

/// One row of the grid. Rune virtualizes rows, not a 2D grid, so a row is the unit.
fn grid_row(s: &State, index: usize) -> El {
    let layout = s.layout();
    let first = index * layout.columns;
    let end = (first + layout.columns).min(s.len());
    row()
        .w_full()
        .h(layout.cell)
        .px(size::GRID_PAD)
        .children((first..end).map(|i| cell(s, i, layout)))
}

fn cell(s: &State, i: usize, layout: Layout) -> El {
    let k = kit();
    let record = &s.records[i];
    let selected = i == s.cursor;
    let pixels = s.thumbs.get(i, &s.loader);

    // The thumbnail lands on top of the placeholder without a commit.
    let mut picture = el()
        .w_full()
        .h(layout.picture_height)
        .child(
            cover().center().child(
                el().size(size::PLACEHOLDER, size::PLACEHOLDER)
                    .radius(k.radius.sm)
                    .fill(k.c.layer_03),
            ),
        )
        .child(cover().pixels_fit(&pixels, SurfaceFit::Fit));
    if record.tagged {
        picture = picture.child(tag_badge().pin(None, Some(0.0), Some(0.0), None));
    }

    let ink = if selected {
        k.c.text_base
    } else {
        k.c.text_muted
    };
    let mut caption = row()
        .w_full()
        .h(size::CAPTION)
        .px(space::XS)
        .gap(space::XS)
        .center_y();
    if let Some(label) = record.label {
        caption = caption.child(label_dot(label));
    }
    caption = caption.child(
        text(s.name(i))
            .grow(1.0)
            .truncate()
            .font(type_::CAPTION)
            .color(ink)
            .group_color(k.c.text_base),
    );
    if record.rating.0 > 0 {
        caption = caption.child(stars(record.rating.0).color(ink).group_color(k.c.text_base));
    }

    el().key(format!("c{i}"))
        .w(layout.cell)
        .h(layout.cell)
        .padding(space::XS)
        .child(
            col()
                .w_full()
                .h_full()
                .padding(space::XS)
                .radius(k.radius.md)
                .fill(k.c.layer_01)
                .border(
                    size::RING,
                    if selected {
                        k.c.bg_accent
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .child(picture)
                .child(caption),
        )
        .hover_group()
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.select(i);
        })
        .on_double_press_tx(|s: &mut State, tx: &mut Tx| {
            tx.instant();
            s.open_loupe();
        })
}

fn loupe(s: &State, scale: f32) -> El {
    let image = s.loupe.get(&s.cursor);
    let full_size = image.and_then(|i| i.size);

    let content = match (image, full_size) {
        // One image pixel per device pixel; scroll to pan.
        (Some(image), Some((width, height))) if s.zoomed => cover().key("zoom").scroll_xy().child(
            el().size(width as f32 / scale, height as f32 / scale)
                .pixels(&image.slot.full),
        ),
        _ => {
            let mut layers = cover();
            // The grid's thumbnail stands in until the preview arrives.
            if let Some(thumb) = s.thumbs.peek(s.cursor) {
                layers = layers.child(cover().pixels_fit(&thumb, SurfaceFit::Fit));
            }
            if let Some(image) = image {
                layers = layers.child(
                    cover()
                        .key("picture")
                        .pixels_fit(&image.slot.fit, SurfaceFit::Fit),
                );
            }
            layers
        }
    };

    el().key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout(|s: &mut State, rect| s.stage_size = [rect[2], rect[3]])
        // A margin around the fitted picture; 100% uses the whole stage.
        .child(if s.zoomed {
            content
        } else {
            el().pin(
                Some(space::L),
                Some(space::L),
                Some(space::L),
                Some(space::L),
            )
            .child(content)
        })
}

/// A quiet white disc with a check: unmistakable, and no hue that a label could be.
fn tag_badge() -> El {
    let k = kit();
    el().size(size::TAG, size::TAG)
        .radius(size::TAG / 2.0)
        .fill(k.c.text_base)
        .center()
        .child(text("✓").font(type_::CAPTION).color(k.c.bg_base))
}

fn label_dot(label: ColorLabel) -> El {
    el().size(size::LABEL_DOT, size::LABEL_DOT)
        .radius(size::LABEL_DOT / 2.0)
        .fill(theme::label(label))
}

fn stars(rating: u8) -> El {
    text("★".repeat(usize::from(rating))).font(type_::CAPTION)
}

/// `12345` as `12,345`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_group_by_thousands() {
        assert_eq!(
            [0, 999, 1000, 10_000, 1_234_567].map(thousands),
            ["0", "999", "1,000", "10,000", "1,234,567"]
        );
    }
}
