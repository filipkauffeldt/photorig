//! The contact sheet. Rune virtualizes rows, not a 2D grid, so a row of cells is the unit.

use rune::{Color, El, GrowthSpec, ScrollSpec, SurfaceFit, Tx, col, el, row, text};

use super::{cover, label_dot, stars, tag_square};
use crate::state::{Layout, State};
use crate::theme::{colors, size, space, type_};

pub fn grid(s: &State) -> El {
    if s.records.is_empty() {
        return el().grow(1.0).h_full().center().child(
            text("No images in this folder")
                .font(type_::CRUMB)
                .color(colors().muted),
        );
    }
    let layout = s.layout();
    let rows = s.len().div_ceil(layout.columns);
    let offset = s.grid_offset.clone();
    col()
        .key("grid")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |position| offset.set(position.offset[1]))
        .on_layout_tx(|s: &mut State, rect, tx: &mut Tx| {
            let columns = s.layout().columns;
            s.grid_width = rect[2];
            // Tab or a resize reflowed the rows: keep the cursor in view.
            if s.layout().columns != columns {
                tx.instant();
                s.reveal_cursor(tx);
            }
        })
        .child(
            col()
                .key("rows")
                .w_full()
                .pt(size::GRID_TOP)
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

fn grid_row(s: &State, index: usize) -> El {
    let layout = s.layout();
    let first = index * layout.columns;
    let end = (first + layout.columns).min(s.len());
    row()
        .w_full()
        .h(layout.row_height)
        .px(size::SHEET_PAD)
        .gap(size::GAP_X)
        .children((first..end).map(|i| cell(s, i, layout)))
}

/// A bare picture on the sheet with its caption line; selection is a white outline.
fn cell(s: &State, i: usize, layout: Layout) -> El {
    let c = colors();
    let record = &s.records[i];
    let selected = i == s.cursor;
    let copying = s.copying.contains(&i);

    let frame = el().w_full().h(layout.frame_height);
    let mut frame = if copying {
        frame.fill(c.raised).radius(size::PLACEHOLDER_RADIUS)
    } else {
        // The thumbnail lands on top of the placeholder without a commit.
        frame
            .radius(size::IMAGE_RADIUS)
            .child(
                cover().center().child(
                    el().size(size::PLACEHOLDER, size::PLACEHOLDER)
                        .radius(size::PLACEHOLDER_RADIUS)
                        .fill(c.raised),
                ),
            )
            .child(cover().pixels_fit(&s.thumbs.get(i, &s.loader), SurfaceFit::Fit))
    };
    frame = frame.outline(
        size::OUTLINE,
        size::OUTLINE_OFFSET,
        if selected { c.text } else { Color::TRANSPARENT },
    );

    let mut caption = row()
        .w_full()
        .h(size::CAPTION)
        .gap(space::S)
        .center_y()
        .child(
            text(s.name(i))
                .grow(1.0)
                .truncate()
                .font(type_::MONO)
                .color(if selected { c.text } else { c.dim })
                .group_color(c.text),
        );
    if copying {
        caption = caption.child(text("copying").font(type_::SMALL).color(c.dim));
    } else {
        if record.rating.0 > 0 {
            caption = caption.child(stars(record.rating.0));
        }
        if let Some(label) = record.label {
            caption = caption.child(label_dot(label));
        }
        caption = caption.child(tag_square(record.tagged));
    }

    col()
        .key(format!("c{i}"))
        .w(layout.cell_width)
        .gap(size::CAPTION_GAP)
        .child(frame)
        .child(caption)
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
