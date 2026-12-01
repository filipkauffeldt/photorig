//! The grid (contact sheet) and the loupe.

use cull_core::ColorLabel;
use rune::tok::{self, type_};
use rune::{
    Color, Cx, El, GrowthSpec, ScrollSpec, SurfaceFit, TextStyle, col, el, oklch, row, text,
};

use crate::state::{GRID_PAD, Layout, State};

const BAR_HEIGHT: f32 = 28.0;

fn theme() -> tok::Theme {
    tok::theme(true)
}

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let body = if s.loupe_open {
        loupe(s, cx.env().scale)
    } else {
        grid(s)
    };
    col()
        .w_full()
        .h_full()
        .fill(theme().bg)
        .child(body)
        .child(status_bar(s))
}

fn grid(s: &State) -> El {
    if s.records.is_empty() {
        return el()
            .w_full()
            .grow(1.0)
            .center()
            .child(text("No images").color(theme().text_secondary));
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
                .growth(GrowthSpec::default())
                .virtual_rows(
                    rows,
                    layout.row_height,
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
        .h(layout.row_height)
        .px(GRID_PAD)
        .children((first..end).map(|i| cell(s, i, layout)))
}

fn cell(s: &State, i: usize, layout: Layout) -> El {
    let t = theme();
    let record = &s.records[i];
    let pixels = s.thumbs.get(i, &s.loader);
    let border = if i == s.cursor {
        tok::accent(0, true)
    } else {
        Color::TRANSPARENT
    };

    let mut picture = el()
        .w_full()
        .h(layout.picture_height)
        .radius(3.0)
        .fill(t.control_off)
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .pixels_fit(&pixels, SurfaceFit::Fit),
        );
    if record.tagged {
        picture = picture.child(tag_badge().absolute(5.0, 5.0));
    }

    let mut info = row()
        .w_full()
        .h(18.0)
        .px(4.0)
        .gap(4.0)
        .radius(3.0)
        .center_y()
        .child(
            text(s.name(i))
                .grow(1.0)
                .truncate()
                .font(TextStyle::new(11.0, 500.0))
                .color(match record.label {
                    Some(_) => Color::WHITE,
                    None => t.text_secondary,
                }),
        );
    if record.rating.0 > 0 {
        info = info.child(stars(record.rating.0, 11.0));
    }
    if let Some(label) = record.label {
        info = info.fill(label_color(label));
    }

    el().key(format!("c{i}"))
        .w(layout.cell_width)
        .h(layout.row_height)
        .padding(3.0)
        .child(
            col()
                .w_full()
                .h_full()
                .padding(2.0)
                .radius(6.0)
                .border(2.0, border)
                .child(el().w_full().px(2.0).pt(2.0).child(picture))
                .child(el().w_full().pt(2.0).child(info)),
        )
        .on_press(move |s: &mut State| s.select(i))
        .on_double_press(|s: &mut State| s.open_loupe())
}

fn loupe(s: &State, scale: f32) -> El {
    let fill = || el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    let image = s.loupe.get(&s.cursor);
    let full_size = image.and_then(|i| i.size);

    let content = match (image, full_size) {
        // One image pixel per device pixel; scroll to pan.
        (Some(image), Some((width, height))) if s.zoomed => col()
            .key("zoom")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .scroll_xy()
            .child(
                el().size(width as f32 / scale, height as f32 / scale)
                    .pixels(&image.pixels),
            ),
        _ => {
            let mut layers = fill();
            // The grid's thumbnail stands in until the preview arrives.
            if let Some(thumb) = s.thumbs.peek(s.cursor) {
                layers = layers.child(fill().pixels_fit(&thumb, SurfaceFit::Fit));
            }
            if let Some(image) = image {
                layers = layers.child(
                    fill()
                        .key("picture")
                        .pixels_fit(&image.pixels, SurfaceFit::Fit),
                );
            }
            layers
        }
    };

    el().key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .fill(oklch(0.12, 0.0, 0.0))
        .on_layout(|s: &mut State, rect| s.stage_size = [rect[2], rect[3]])
        .child(content)
}

fn status_bar(s: &State) -> El {
    let t = theme();
    let word = |value: String| text(value).font(type_::LABEL).color(t.text_secondary);
    let mut bar = row()
        .key("status")
        .w_full()
        .h(BAR_HEIGHT)
        .px(12.0)
        .gap(14.0)
        .center_y();
    if let Some(record) = s.records.get(s.cursor) {
        bar = bar
            .child(word(s.name(s.cursor)).color(t.text))
            .child(word(format!("{} of {}", s.cursor + 1, s.len())));
        if record.tagged {
            bar = bar.child(tag_badge());
        }
        if record.rating.0 > 0 {
            bar = bar.child(stars(record.rating.0, 12.0));
        }
        if let Some(label) = record.label {
            bar = bar.child(el().size(24.0, 10.0).radius(3.0).fill(label_color(label)));
        }
        if s.loupe_open {
            bar = bar.child(word(if s.zoomed { "100%" } else { "Fit" }.into()));
        }
    }
    for warning in &s.keys.warnings {
        bar = bar.child(word(format!("keymap: {warning}")).color(label_color(ColorLabel::Yellow)));
    }
    bar
}

fn tag_badge() -> El {
    el().size(18.0, 18.0)
        .radius(9.0)
        .fill(oklch(0.65, 0.18, 145.0))
        .center()
        .child(
            text("✓")
                .font(TextStyle::new(12.0, 700.0))
                .color(Color::WHITE),
        )
}

fn stars(rating: u8, size: f32) -> El {
    text("★".repeat(rating as usize))
        .font(TextStyle::new(size, 500.0))
        .color(oklch(0.85, 0.15, 90.0))
}

fn label_color(label: ColorLabel) -> Color {
    let hue = match label {
        ColorLabel::Red => 27.0,
        ColorLabel::Yellow => 85.0,
        ColorLabel::Green => 145.0,
        ColorLabel::Blue => 250.0,
        ColorLabel::Purple => 310.0,
    };
    oklch(0.55, 0.16, hue)
}
