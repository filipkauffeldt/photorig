use rune::{El, Shape, canvas_with, el};

use crate::histogram::{BIN_COUNT, Histogram};
use crate::state::{Browsing, Photos};
use crate::theme::{colors, size};

const TOP_MARGIN: f32 = 3.0;

pub(super) fn histogram_row(
    photos: &Photos,
    browsing: &Browsing,
    histogram: Option<&Histogram>,
) -> Option<El> {
    if browsing.has_several_selected() {
        return None;
    }
    photos.record(browsing.cursor())?;
    Some(histogram_area(histogram, size::HISTOGRAM).w_full())
}

pub(super) fn histogram_area(histogram: Option<&Histogram>, height: f32) -> El {
    let reserved = el().key("histogram").h(height);
    match histogram {
        Some(histogram) => drawn(histogram, reserved),
        None => reserved,
    }
}

fn drawn(histogram: &Histogram, area: El) -> El {
    let heights = histogram.heights();
    let (shadows, highlights) = (histogram.clips_shadows(), histogram.clips_highlights());
    area.child(
        canvas_with(move |[width, height], _| {
            curve_and_marks(&heights, shadows, highlights, width, height)
        })
        .w_full()
        .h_full(),
    )
}

fn curve_and_marks(
    heights: &[f32; BIN_COUNT],
    shadows_clip: bool,
    highlights_clip: bool,
    width: f32,
    height: f32,
) -> Shape {
    let baseline = height - size::HISTOGRAM_BASELINE / 2.0;
    let curve: Vec<[f32; 2]> = heights
        .iter()
        .enumerate()
        .map(|(bin, &level)| {
            let x = bin as f32 / (BIN_COUNT - 1) as f32 * width;
            [x, baseline - level * (baseline - TOP_MARGIN)]
        })
        .collect();
    let mut outline = vec![[0.0, baseline]];
    outline.extend(&curve);
    outline.push([width, baseline]);
    let shape = Shape::new()
        .fill(outline, colors().histogram_fill)
        .stroke(curve, size::HISTOGRAM_BASELINE, colors().histogram_edge)
        .stroke(
            [[0.0, baseline], [width, baseline]],
            size::HISTOGRAM_BASELINE,
            colors().line_strong,
        );
    [(shadows_clip, 0.0, 1.0), (highlights_clip, width, -1.0)]
        .into_iter()
        .filter(|&(clips, _, _)| clips)
        .fold(shape, |shape, (_, corner_x, inward)| {
            shape.fill(corner_mark(corner_x, inward), colors().text)
        })
}

fn corner_mark(corner_x: f32, inward: f32) -> Vec<[f32; 2]> {
    let side = size::HISTOGRAM_MARK;
    vec![
        [corner_x, 0.0],
        [corner_x + inward * side, 0.0],
        [corner_x, side],
    ]
}
