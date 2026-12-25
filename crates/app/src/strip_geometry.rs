use photorig_core::Rating;

use crate::theme::{size, type_};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StripMetrics {
    pub(crate) frame_height: f32,
    pub(crate) frame_gap: f32,
    pub(crate) marks_height: f32,
    pub(crate) marks_gap: f32,
    pub(crate) mark_spacing: f32,
    pub(crate) outline_offset: f32,
    pub(crate) dot: f32,
    pub(crate) tag: f32,
    pub(crate) memo: f32,
    pub(crate) upload: f32,
    pub(crate) stars_font: f32,
    pub(crate) rejected: f32,
    compact_stars: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StarsShown {
    None,
    Rejected,
    Spelled(u8),
    Compact(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MarksWanted {
    pub(crate) rating: Rating,
    pub(crate) label: bool,
    pub(crate) upload: bool,
    pub(crate) memo: bool,
    pub(crate) crop: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FittedMarks {
    pub(crate) shown: MarksShown,
    pub(crate) mark_spacing: f32,
    pub(crate) slot_width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MarksShown {
    pub(crate) stars: StarsShown,
    pub(crate) dot: bool,
    pub(crate) upload: bool,
    pub(crate) memo: bool,
    pub(crate) crop: bool,
}

impl StripMetrics {
    pub(crate) fn for_length(length: f32) -> Self {
        let crowding =
            progress_between(length, *size::STRIP_LENGTHS.start(), size::STRIP_ROOMY_FROM);
        let frame_height = (length - between(size::STRIP_OVERHEAD, crowding)).round();
        let frame_gap = between(size::STRIP_FRAME_GAP, frame_progress(frame_height)).round();
        Self {
            frame_height,
            frame_gap,
            marks_height: between(size::STRIP_MARKS, crowding),
            marks_gap: between(size::STRIP_MARKS_GAP, crowding),
            mark_spacing: between(size::STRIP_MARK_SPACING, crowding),
            outline_offset: between(size::STRIP_OUTLINE_OFFSET, crowding),
            dot: between(size::STRIP_DOT, crowding),
            tag: between(size::STRIP_TAG, crowding),
            memo: between(size::STRIP_MEMO_MARK, crowding),
            upload: between(size::STRIP_UPLOAD_MARK, crowding),
            stars_font: between(size::STRIP_STARS, crowding),
            rejected: between(size::STRIP_REJECTED_MARK, crowding),
            compact_stars: frame_height < size::STRIP_COMPACT_STARS_BELOW,
        }
    }

    pub(crate) fn frame_width(&self, aspect: f32) -> f32 {
        let aspect = aspect.clamp(size::STRIP_NARROWEST, size::STRIP_WIDEST);
        (self.frame_height * aspect).round()
    }
}

pub(crate) fn marks_that_fit(
    metrics: &StripMetrics,
    frame_width: f32,
    wanted: MarksWanted,
) -> FittedMarks {
    let roomy_spacing = metrics.mark_spacing;
    let tightest_spacing = size::STRIP_MARK_SPACING.0;
    let spelled = MarksShown {
        stars: stars_wanted(metrics, wanted.rating),
        dot: wanted.label,
        upload: wanted.upload,
        memo: wanted.memo,
        crop: wanted.crop,
    };
    let compact = MarksShown {
        stars: compacted(spelled.stars),
        ..spelled
    };
    let without_crop = MarksShown {
        crop: false,
        ..compact
    };
    let without_memo = MarksShown {
        memo: false,
        ..without_crop
    };
    let without_upload = MarksShown {
        upload: false,
        ..without_memo
    };
    let (shown, mark_spacing) = [
        (spelled, roomy_spacing),
        (compact, roomy_spacing),
        (compact, tightest_spacing),
        (without_crop, tightest_spacing),
        (without_memo, tightest_spacing),
    ]
    .into_iter()
    .find(|&(shown, spacing)| width_of(metrics, &shown, spacing) <= frame_width)
    .unwrap_or((without_upload, tightest_spacing));
    FittedMarks {
        shown,
        mark_spacing,
        slot_width: frame_width
            .max(width_of(metrics, &shown, mark_spacing))
            .ceil(),
    }
}

fn stars_wanted(metrics: &StripMetrics, rating: Rating) -> StarsShown {
    if rating.is_rejected() {
        return StarsShown::Rejected;
    }
    match (rating.stars(), metrics.compact_stars) {
        (0, _) => StarsShown::None,
        (stars, true) => StarsShown::Compact(stars),
        (stars, false) => StarsShown::Spelled(stars),
    }
}

fn compacted(stars: StarsShown) -> StarsShown {
    match stars {
        StarsShown::Spelled(rating) => StarsShown::Compact(rating),
        other => other,
    }
}

fn width_of(metrics: &StripMetrics, shown: &MarksShown, mark_spacing: f32) -> f32 {
    let widths = [
        Some(metrics.tag),
        shown.dot.then_some(metrics.dot),
        shown.upload.then_some(metrics.upload),
        shown.memo.then_some(metrics.memo),
        shown.crop.then_some(metrics.memo),
        stars_width(metrics, shown.stars),
    ];
    let present: Vec<f32> = widths.into_iter().flatten().collect();
    let gaps = mark_spacing * present.len().saturating_sub(1) as f32;
    present.iter().sum::<f32>() + gaps
}

pub(crate) fn stars_text(stars: StarsShown) -> Option<String> {
    match stars {
        StarsShown::None | StarsShown::Rejected => None,
        StarsShown::Spelled(count) => Some("★".repeat(usize::from(count))),
        StarsShown::Compact(count) => Some(format!("{count}★")),
    }
}

// Rune keeps symbol glyphs at least 1 px of ink apart, which an em ratio misses; scale 1 is the widest case.
fn stars_width(metrics: &StripMetrics, stars: StarsShown) -> Option<f32> {
    if stars == StarsShown::Rejected {
        return Some(metrics.rejected);
    }
    let content = stars_text(stars)?;
    let style = type_::strip_stars(metrics.stars_font);
    let (width, _) = rune::text::measure(&content, &[], style, None);
    Some(width)
}

fn between((smallest, largest): (f32, f32), progress: f32) -> f32 {
    smallest + (largest - smallest) * progress
}

fn frame_progress(frame_height: f32) -> f32 {
    progress_between(
        frame_height,
        size::STRIP_SMALLEST_FRAME,
        size::STRIP_ROOMY_FRAME,
    )
}

fn progress_between(value: f32, from: f32, to: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stars(count: u8) -> Rating {
        Rating::new(count).unwrap()
    }

    fn lengths() -> (f32, f32, f32) {
        (
            *size::STRIP_LENGTHS.start(),
            size::STRIP,
            *size::STRIP_LENGTHS.end(),
        )
    }

    #[test]
    fn the_smallest_default_and_largest_strips_hold_28_44_and_282_point_frames() {
        let (smallest, default, largest) = lengths();

        assert_eq!(StripMetrics::for_length(smallest).frame_height, 28.0);
        assert_eq!(StripMetrics::for_length(default).frame_height, 44.0);
        assert_eq!(StripMetrics::for_length(largest).frame_height, 282.0);
    }

    #[test]
    fn the_gap_between_frames_grows_from_5_to_10_with_the_frame() {
        let (smallest, _, largest) = lengths();

        assert_eq!(StripMetrics::for_length(smallest).frame_gap, 5.0);
        assert_eq!(StripMetrics::for_length(largest).frame_gap, 10.0);
        let gaps: Vec<f32> = (smallest as u32..=largest as u32)
            .map(|length| StripMetrics::for_length(length as f32).frame_gap)
            .collect();
        assert!(gaps.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn a_strip_as_tall_as_the_old_default_keeps_the_old_frame_and_spacing() {
        let old = StripMetrics::for_length(size::STRIP_BEFORE_DENSER);

        assert_eq!(old.frame_height, 84.0);
        assert_eq!(old.frame_gap, 10.0);
        assert_eq!(old.marks_height, 12.0);
        assert_eq!(old.marks_gap, 6.0);
    }

    #[test]
    fn frames_grow_with_every_point_of_strip_height() {
        let (smallest, _, largest) = lengths();
        let heights: Vec<f32> = (smallest as u32..=largest as u32)
            .map(|length| StripMetrics::for_length(length as f32).frame_height)
            .collect();

        assert!(heights.windows(2).all(|pair| pair[0] <= pair[1]));
        assert!(heights.windows(2).all(|pair| pair[1] - pair[0] <= 2.0));
    }

    #[test]
    fn stars_become_one_compact_text_below_36_point_frames() {
        let wanted = MarksWanted {
            rating: stars(3),
            label: false,
            upload: false,
            memo: false,
            crop: false,
        };
        let roomy = 200.0;
        let shown = |frame_height: f32| {
            let length = frame_height + 22.0;
            marks_that_fit(&StripMetrics::for_length(length), roomy, wanted)
                .shown
                .stars
        };

        assert_eq!(shown(35.0), StarsShown::Compact(3));
        assert_eq!(shown(40.0), StarsShown::Spelled(3));
    }

    #[test]
    fn unrated_photos_show_no_stars() {
        let wanted = MarksWanted {
            rating: stars(0),
            label: false,
            upload: false,
            memo: false,
            crop: false,
        };

        let fitted = marks_that_fit(&StripMetrics::for_length(70.0), 100.0, wanted);

        assert_eq!(fitted.shown.stars, StarsShown::None);
    }

    #[test]
    fn a_rejected_frame_has_its_mark_where_the_stars_were() {
        let wanted = MarksWanted {
            rating: Rating::REJECTED,
            label: true,
            upload: false,
            memo: false,
            crop: false,
        };

        let fitted = marks_that_fit(&StripMetrics::for_length(size::STRIP), 60.0, wanted);

        assert_eq!(fitted.shown.stars, StarsShown::Rejected);
    }

    #[test]
    fn crowded_marks_give_up_the_crop_the_memo_then_the_upload_but_never_the_stars_dot_or_tag() {
        let wanted = MarksWanted {
            rating: stars(5),
            label: true,
            upload: true,
            memo: true,
            crop: true,
        };
        let metrics = StripMetrics::for_length(*size::STRIP_LENGTHS.start());
        let narrowest = metrics.frame_width(0.0);
        let all_of_them = marks_that_fit(&metrics, 200.0, wanted).shown;

        let shown = marks_that_fit(&metrics, narrowest, wanted).shown;
        let one_short = width_of(&metrics, &all_of_them, size::STRIP_MARK_SPACING.0) - 1.0;
        let first_given_up = marks_that_fit(&metrics, one_short, wanted).shown;

        assert_eq!(shown.stars, StarsShown::Compact(5));
        assert!(shown.dot);
        assert!(!shown.crop);
        assert!(!shown.memo);
        assert!(!shown.upload);
        assert!(!first_given_up.crop);
        assert!(first_given_up.memo);
        assert!(first_given_up.upload);
    }

    #[test]
    fn the_slot_under_a_frame_only_grows_when_stars_dot_and_tag_cannot_fit_beneath_it() {
        let (smallest, _, largest) = lengths();
        for length in smallest as u32..=largest as u32 {
            let metrics = StripMetrics::for_length(length as f32);
            let narrowest = metrics.frame_width(0.0);
            for rating in 0..=5 {
                let wanted = MarksWanted {
                    rating: stars(rating),
                    label: true,
                    upload: true,
                    memo: true,
                    crop: true,
                };

                let fitted = marks_that_fit(&metrics, narrowest, wanted);

                assert!(
                    width_of(&metrics, &fitted.shown, fitted.mark_spacing) <= fitted.slot_width,
                    "length {length}, rating {rating}: {fitted:?}"
                );
                let essentials = MarksShown {
                    memo: false,
                    crop: false,
                    upload: false,
                    ..fitted.shown
                };
                let grew = fitted.slot_width > narrowest;
                assert_eq!(
                    grew,
                    width_of(&metrics, &essentials, fitted.mark_spacing) > narrowest,
                    "length {length}, rating {rating}: {fitted:?}"
                );
            }
        }
    }

    #[test]
    fn from_a_36_point_frame_up_the_narrowest_portrait_frame_holds_all_its_marks() {
        let wanted = MarksWanted {
            rating: stars(5),
            label: true,
            upload: false,
            memo: false,
            crop: false,
        };
        let metrics = StripMetrics::for_length(60.0);

        let fitted = marks_that_fit(&metrics, metrics.frame_width(0.0), wanted);

        assert_eq!(fitted.slot_width, metrics.frame_width(0.0));
    }

    #[test]
    fn at_every_strip_length_from_a_36_point_frame_the_narrowest_frame_holds_five_stars_dot_and_tag()
     {
        let wanted = MarksWanted {
            rating: stars(5),
            label: true,
            upload: false,
            memo: false,
            crop: false,
        };
        let lengths_with_36_point_frames = (*size::STRIP_LENGTHS.start() as u32
            ..=*size::STRIP_LENGTHS.end() as u32)
            .map(|length| length as f32)
            .filter(|&length| StripMetrics::for_length(length).frame_height >= 36.0);

        for length in lengths_with_36_point_frames {
            let metrics = StripMetrics::for_length(length);

            let fitted = marks_that_fit(&metrics, metrics.frame_width(0.0), wanted);

            assert_eq!(
                fitted.slot_width,
                metrics.frame_width(0.0),
                "length {length}"
            );
        }
    }

    #[test]
    fn the_marks_that_fit_never_measure_wider_than_the_slot_they_get() {
        let wanted = MarksWanted {
            rating: stars(5),
            label: true,
            upload: true,
            memo: true,
            crop: true,
        };
        for length in *size::STRIP_LENGTHS.start() as u32..=*size::STRIP_LENGTHS.end() as u32 {
            let metrics = StripMetrics::for_length(length as f32);
            for aspect in [0.0, 0.8, 1.5, 3.0] {
                let fitted = marks_that_fit(&metrics, metrics.frame_width(aspect), wanted);

                let measured = width_of(&metrics, &fitted.shown, fitted.mark_spacing);

                assert!(
                    measured <= fitted.slot_width,
                    "length {length}, aspect {aspect}: {measured} past {fitted:?}"
                );
            }
        }
    }

    #[test]
    fn roomy_frames_keep_every_mark_and_spell_the_stars() {
        let wanted = MarksWanted {
            rating: stars(4),
            label: true,
            upload: true,
            memo: true,
            crop: true,
        };

        let fitted = marks_that_fit(&StripMetrics::for_length(200.0), 150.0, wanted);

        assert_eq!(
            fitted.shown,
            MarksShown {
                stars: StarsShown::Spelled(4),
                dot: true,
                upload: true,
                memo: true,
                crop: true,
            }
        );
        assert_eq!(fitted.slot_width, 150.0);
    }
}
