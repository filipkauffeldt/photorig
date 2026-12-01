use rune::{Color, El, SurfaceFit, Tx, col, el, row};

use super::marks::cover;
use crate::state::State;
use crate::theme::{colors, size, space};

pub(super) fn single_view(state: &State, zoomed: bool, display_scale: f32) -> El {
    col()
        .key("single")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(stage(state, zoomed, display_scale))
        .child(filmstrip(state))
}

fn stage(state: &State, zoomed: bool, display_scale: f32) -> El {
    let picture = match zoomed {
        true => actual_pixels(state, display_scale),
        false => None,
    };
    el().key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_layout(|state: &mut State, rect| state.stage_size = [rect[2], rect[3]])
        .child(picture.unwrap_or_else(|| fitted_picture(state)))
}

fn actual_pixels(state: &State, display_scale: f32) -> Option<El> {
    let image = state.loupe.images.get(&state.cursor)?;
    let (width, height) = image.full_size?;
    let one_to_one = el()
        .size(width as f32 / display_scale, height as f32 / display_scale)
        .pixels(&image.textures.full);
    Some(cover().key("zoom").scroll_xy().child(one_to_one))
}

fn fitted_picture(state: &State) -> El {
    let area = el().pin(
        Some(size::SHEET_PAD),
        Some(space::XS),
        Some(size::SHEET_PAD),
        Some(space::L),
    );
    let thumbnail_underlay = state
        .thumbnails
        .peek(state.cursor)
        .map(|thumbnail| cover().pixels_fit(&thumbnail, SurfaceFit::Fit));
    let loaded_picture = state.loupe.images.get(&state.cursor).map(|image| {
        cover()
            .key("picture")
            .pixels_fit(&image.textures.screen, SurfaceFit::Fit)
    });
    area.children(thumbnail_underlay.into_iter().chain(loaded_picture))
}

// Rune has no horizontal virtual list, so only the thumbnails that fit are built.
fn filmstrip(state: &State) -> El {
    row()
        .key("filmstrip")
        .w_full()
        .h(size::STRIP)
        .px(size::SHEET_PAD)
        .gap(size::STRIP_GAP)
        .center_y()
        .clip_rounded(0.0)
        .children(filmstrip_window(state).map(|index| filmstrip_thumbnail(state, index)))
}

fn filmstrip_window(state: &State) -> std::ops::Range<usize> {
    let (width, _) = size::STRIP_THUMB;
    let room = state.stage_size[0] - 2.0 * size::SHEET_PAD;
    let fits = (((room + size::STRIP_GAP) / (width + size::STRIP_GAP)) as usize).max(1);
    let first = state
        .cursor
        .saturating_sub(fits / 2)
        .min(state.image_count().saturating_sub(fits));
    first..(first + fits + 1).min(state.image_count())
}

fn filmstrip_thumbnail(state: &State, index: usize) -> El {
    let (width, height) = size::STRIP_THUMB;
    let current = index == state.cursor;
    let frame = el()
        .key(format!("s{index}"))
        .size(width, height)
        .radius(size::IMAGE_RADIUS);
    let frame = match state.copying.contains(&index) {
        true => frame.fill(colors().raised),
        false => frame.child(cover().pixels_fit(
            &state.thumbnails.texture(index, &state.loader),
            SurfaceFit::Fit,
        )),
    };
    let tag_mark = state
        .records
        .get(index)
        .filter(|record| record.tagged)
        .map(|_| filmstrip_tag_mark());
    frame
        .children(tag_mark)
        .outline(
            size::OUTLINE,
            size::OUTLINE_OFFSET,
            if current {
                colors().text
            } else {
                Color::TRANSPARENT
            },
        )
        .opacity(if current { 1.0 } else { size::STRIP_DIMMED })
        .on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.select(index);
        })
}

fn filmstrip_tag_mark() -> El {
    el().size(size::DOT, size::DOT)
        .radius(size::IMAGE_RADIUS)
        .fill(colors().text)
        .pin(None, Some(space::XS), Some(space::XS), None)
}
