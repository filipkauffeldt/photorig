//! One photo fitted to the stage (or at 100%), with a filmstrip below.

use rune::{Color, El, SurfaceFit, Tx, col, el, row};

use super::cover;
use crate::state::State;
use crate::theme::{colors, size, space};

pub fn single(s: &State, scale: f32) -> El {
    col()
        .key("single")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(stage(s, scale))
        .child(filmstrip(s))
}

fn stage(s: &State, scale: f32) -> El {
    let image = s.loupe.get(&s.cursor);
    let full_size = image.and_then(|i| i.size);

    let content = match (image, full_size) {
        // One image pixel per device pixel; scroll to pan.
        (Some(image), Some((width, height))) if s.zoomed => cover().key("zoom").scroll_xy().child(
            el().size(width as f32 / scale, height as f32 / scale)
                .pixels(&image.slot.full),
        ),
        _ => {
            let mut layers = el().pin(
                Some(size::SHEET_PAD),
                Some(space::XS),
                Some(size::SHEET_PAD),
                Some(space::L),
            );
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
        .child(content)
}

/// The images around the current one. Rune has no horizontal virtual list, so this builds just
/// the ones that fit, with the cursor in the middle.
fn filmstrip(s: &State) -> El {
    let (width, height) = size::STRIP_THUMB;
    let room = s.stage_size[0] - 2.0 * size::SHEET_PAD;
    let fits = (((room + size::STRIP_GAP) / (width + size::STRIP_GAP)) as usize).max(1);
    let first = s
        .cursor
        .saturating_sub(fits / 2)
        .min(s.len().saturating_sub(fits));
    let c = colors();

    // One more than fits, cut off by the edge, so the strip reads as continuing.
    let thumbs = (first..(first + fits + 1).min(s.len())).map(|i| {
        let current = i == s.cursor;
        let mut thumb = el()
            .key(format!("s{i}"))
            .size(width, height)
            .radius(size::IMAGE_RADIUS);
        thumb = if s.copying.contains(&i) {
            thumb.fill(c.raised)
        } else {
            thumb.child(cover().pixels_fit(&s.thumbs.get(i, &s.loader), SurfaceFit::Fit))
        };
        if s.records[i].tagged {
            thumb = thumb.child(
                el().size(size::DOT, size::DOT)
                    .radius(size::IMAGE_RADIUS)
                    .fill(c.text)
                    .pin(None, Some(space::XS), Some(space::XS), None),
            );
        }
        thumb
            .outline(
                size::OUTLINE,
                size::OUTLINE_OFFSET,
                if current { c.text } else { Color::TRANSPARENT },
            )
            .opacity(if current { 1.0 } else { size::STRIP_DIMMED })
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                tx.instant();
                s.select(i);
            })
    });

    row()
        .key("filmstrip")
        .w_full()
        // A frame can precede the stage's measured width.
        .clip_rounded(0.0)
        .h(size::STRIP)
        .px(size::SHEET_PAD)
        .gap(size::STRIP_GAP)
        .center_y()
        .children(thumbs)
}
