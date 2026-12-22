use chrono::{NaiveDate, NaiveDateTime, NaiveTime, TimeDelta};
use photorig_core::ImageRecord;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DetailFilters {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) lens: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) iso_from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) iso_to: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) taken_from: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) taken_to: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) no_caption: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RangeBound {
    IsoFrom,
    IsoTo,
    TakenFrom,
    TakenTo,
}

impl RangeBound {
    pub(crate) const ALL: [RangeBound; 4] = [
        RangeBound::IsoFrom,
        RangeBound::IsoTo,
        RangeBound::TakenFrom,
        RangeBound::TakenTo,
    ];

    pub(crate) fn can_read(self, typed: &str) -> bool {
        typed.trim().is_empty()
            || match self {
                RangeBound::IsoFrom | RangeBound::IsoTo => iso(typed).is_some(),
                RangeBound::TakenFrom | RangeBound::TakenTo => moment(typed).is_some(),
            }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct PreparedDetails<'filter> {
    lens: Option<&'filter str>,
    iso: Range<u32>,
    taken: TakenRange,
    no_caption: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Range<Value> {
    from: Option<Value>,
    last: Option<Value>,
}

impl<Value> Default for Range<Value> {
    fn default() -> Self {
        Self {
            from: None,
            last: None,
        }
    }
}

impl<Value: PartialOrd> Range<Value> {
    fn is_open(&self) -> bool {
        self.from.is_none() && self.last.is_none()
    }

    fn includes(&self, value: Option<Value>) -> bool {
        self.is_open()
            || value.is_some_and(|value| {
                self.from.as_ref().is_none_or(|from| value >= *from)
                    && self.last.as_ref().is_none_or(|last| value <= *last)
            })
    }
}

#[derive(Debug, PartialEq, Eq)]
enum TakenRange {
    OnAnyDay(Range<NaiveTime>),
    PastMidnight { from: NaiveTime, last: NaiveTime },
    Between(Range<NaiveDateTime>),
}

impl Default for TakenRange {
    fn default() -> Self {
        TakenRange::OnAnyDay(Range::default())
    }
}

impl TakenRange {
    fn of(from: &str, to: &str) -> Self {
        let (from, to) = (moment(from), moment(to));
        let stated_day = [from, to].into_iter().flatten().find_map(|bound| bound.day);
        match stated_day {
            Some(day) => TakenRange::between(from, to, day),
            None => TakenRange::on_any_day(from.map(Moment::first_time), to.map(Moment::last_time)),
        }
    }

    fn on_any_day(from: Option<NaiveTime>, last: Option<NaiveTime>) -> Self {
        match (from, last) {
            (Some(from), Some(last)) if from > last => TakenRange::PastMidnight { from, last },
            _ => TakenRange::OnAnyDay(Range { from, last }),
        }
    }

    // A bound typed without a day takes the day of the other one, or the day next to it when
    // the range would otherwise end before it starts.
    fn between(from: Option<Moment>, to: Option<Moment>, stated_day: NaiveDate) -> Self {
        let day_of = |bound: Moment| bound.day.unwrap_or(stated_day);
        let mut instants = Range {
            from: from.map(|bound| day_of(bound).and_time(bound.first_time())),
            last: to.map(|bound| day_of(bound).and_time(bound.last_time())),
        };
        if let (Some(first), Some(last)) = (instants.from, instants.last)
            && first > last
        {
            if from.is_some_and(|bound| bound.day.is_none()) {
                instants.from = first.checked_sub_signed(TimeDelta::days(1));
            }
            if to.is_some_and(|bound| bound.day.is_none()) {
                instants.last = last.checked_add_signed(TimeDelta::days(1));
            }
        }
        TakenRange::Between(instants)
    }

    fn includes(&self, taken: Option<NaiveDateTime>) -> bool {
        match self {
            TakenRange::OnAnyDay(times) => times.includes(taken.map(|taken| taken.time())),
            TakenRange::PastMidnight { from, last } => {
                taken.is_some_and(|taken| taken.time() >= *from || taken.time() <= *last)
            }
            TakenRange::Between(instants) => instants.includes(taken),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Moment {
    day: Option<NaiveDate>,
    time: Option<TypedTime>,
}

#[derive(Debug, Clone, Copy)]
struct TypedTime {
    start: NaiveTime,
    span: TimeDelta,
}

impl Moment {
    fn first_time(self) -> NaiveTime {
        self.time.map_or(NaiveTime::MIN, |time| time.start)
    }

    fn last_time(self) -> NaiveTime {
        let (start, span) = self
            .time
            .map_or((NaiveTime::MIN, TimeDelta::days(1)), |time| {
                (time.start, time.span)
            });
        start
            .overflowing_add_signed(span - TimeDelta::nanoseconds(1))
            .0
    }
}

// `YYYY-MM-DD HH:MM:SS.f` as the inspector writes it, or its day alone, or its time alone.
fn moment(typed: &str) -> Option<Moment> {
    let typed = typed.trim();
    let (day, time) = match typed.split_once(' ') {
        Some((day, time)) => (Some(day), Some(time.trim_start())),
        None if typed.contains(':') => (None, Some(typed)),
        None => (Some(typed), None),
    };
    let day = match day {
        Some(day) => Some(NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?),
        None => None,
    };
    let time = match time {
        Some(time) => Some(typed_time(time)?),
        None => None,
    };
    Some(Moment { day, time })
}

fn typed_time(typed: &str) -> Option<TypedTime> {
    let (format, span) = match (typed.matches(':').count(), typed.contains('.')) {
        (1, _) => ("%H:%M", TimeDelta::minutes(1)),
        (_, false) => ("%H:%M:%S", TimeDelta::seconds(1)),
        (_, true) => ("%H:%M:%S%.f", TimeDelta::nanoseconds(1)),
    };
    let start = NaiveTime::parse_from_str(typed, format).ok()?;
    Some(TypedTime { start, span })
}

fn iso(typed: &str) -> Option<u32> {
    typed.trim().parse().ok()
}

impl DetailFilters {
    pub(crate) fn is_unused(&self) -> bool {
        *self == Self::default()
    }

    pub(crate) fn groups_hiding_something(&self) -> usize {
        let prepared = self.prepared();
        [
            prepared.lens.is_some(),
            !prepared.iso.is_open(),
            prepared.taken != TakenRange::default(),
            prepared.no_caption,
        ]
        .into_iter()
        .filter(|&hides| hides)
        .count()
    }

    pub(crate) fn same_effect(&self, other: &Self) -> bool {
        self.prepared() == other.prepared()
    }

    pub(crate) fn prepared(&self) -> PreparedDetails<'_> {
        PreparedDetails {
            lens: self.lens.as_deref(),
            iso: Range {
                from: iso(&self.iso_from),
                last: iso(&self.iso_to),
            },
            taken: TakenRange::of(&self.taken_from, &self.taken_to),
            no_caption: self.no_caption,
        }
    }

    pub(crate) fn toggle_lens(&mut self, lens: &str) {
        self.lens = match self.lens.as_deref() == Some(lens) {
            true => None,
            false => Some(lens.to_owned()),
        };
    }

    pub(crate) fn text(&self, bound: RangeBound) -> &str {
        match bound {
            RangeBound::IsoFrom => &self.iso_from,
            RangeBound::IsoTo => &self.iso_to,
            RangeBound::TakenFrom => &self.taken_from,
            RangeBound::TakenTo => &self.taken_to,
        }
    }

    pub(crate) fn set_text(&mut self, bound: RangeBound, typed: String) {
        let text = match bound {
            RangeBound::IsoFrom => &mut self.iso_from,
            RangeBound::IsoTo => &mut self.iso_to,
            RangeBound::TakenFrom => &mut self.taken_from,
            RangeBound::TakenTo => &mut self.taken_to,
        };
        *text = typed;
    }

    pub(crate) fn summary_parts(&self) -> Vec<String> {
        let iso = self
            .range_summary(RangeBound::IsoFrom, RangeBound::IsoTo)
            .map(|range| format!("ISO {range}"));
        let taken = self.range_summary(RangeBound::TakenFrom, RangeBound::TakenTo);
        let no_caption = self.no_caption.then(|| "No caption".to_owned());
        [self.lens.clone(), iso, taken, no_caption]
            .into_iter()
            .flatten()
            .collect()
    }

    fn range_summary(&self, from: RangeBound, to: RangeBound) -> Option<String> {
        let shown = |bound: RangeBound| {
            let typed = self.text(bound).trim();
            match bound.can_read(typed) {
                true => typed,
                false => "",
            }
        };
        let (from, to) = (shown(from), shown(to));
        (!from.is_empty() || !to.is_empty()).then(|| format!("{from}–{to}"))
    }
}

impl PreparedDetails<'_> {
    pub(crate) fn includes(
        &self,
        record: &ImageRecord,
        is_captionless: impl FnOnce() -> bool,
    ) -> bool {
        self.lens
            .is_none_or(|lens| record.shooting.lens.as_deref() == Some(lens))
            && self.iso.includes(record.shooting.iso)
            && self.taken.includes(record.capture_time)
            && (!self.no_caption || is_captionless())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::record_named;

    fn taken(text: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f").unwrap()
    }

    #[test]
    fn a_range_includes_both_of_its_bounds_as_far_as_they_are_typed() {
        const FIRST_DAY: &str = "2026-12-01 14:30:59.99";
        const NEXT_DAY: &str = "2026-12-02 14:30:00";
        let table = [
            ("", "", [true, true], true),
            ("14:30", "14:30", [true, true], true),
            ("14:31", "", [false, false], true),
            ("", "14:29", [false, false], true),
            ("", "14:30:59", [true, true], true),
            ("", "14:30:58", [false, true], true),
            ("14:30:59.99", "14:30:59.99", [true, false], true),
            ("2026-12-02", "", [false, true], true),
            ("", "2026-12-01", [true, false], true),
            ("2026-12-01 14:00", "15:00", [true, false], true),
            ("14:00", "2026-12-02 15:00", [false, true], true),
            ("2026-12-01 14:30", "2026-12-02 14:30", [true, true], true),
            ("14:30:30", "14:30:00", [true, true], true),
            ("14:30:30", "14:29", [true, false], true),
            ("22:00", "02:00", [false, false], true),
            ("2026-12-01 22:00", "14:30", [false, true], true),
            ("14:30:30", "2026-12-02 02:00", [true, false], true),
            ("2026-12-02 14:00", "2026-12-01 15:00", [false, false], true),
            ("  9:00  ", "", [true, true], true),
            ("half past two", "", [true, true], false),
            ("2026-12", "", [true, true], false),
            ("14", "", [true, true], false),
            ("25:00", "", [true, true], false),
        ];
        for (from, to, expected, readable) in table {
            let range = TakenRange::of(from, to);

            let included = [FIRST_DAY, NEXT_DAY].map(|at| range.includes(Some(taken(at))));

            assert_eq!(included, expected, "{from:?} to {to:?}");
            assert_eq!(
                RangeBound::TakenFrom.can_read(from) && RangeBound::TakenTo.can_read(to),
                readable,
                "{from:?} to {to:?}"
            );
        }
    }

    #[test]
    fn iso_and_time_hide_a_photo_without_the_value_only_when_bounded() {
        let mut shot = record_named("a.NEF");
        shot.shooting.iso = Some(800);
        shot.capture_time = Some(taken("2026-12-01 14:30:00"));
        let blank = record_named("b.NEF");
        let table = [
            (("", ""), [true, true]),
            (("800", "800"), [true, false]),
            (("801", ""), [false, false]),
            (("900", "700"), [false, false]),
            (("", "799"), [false, false]),
            (("x", ""), [true, true]),
        ];
        for ((from, to), expected) in table {
            let filters = DetailFilters {
                iso_from: from.into(),
                iso_to: to.into(),
                ..DetailFilters::default()
            };

            let included =
                [&shot, &blank].map(|record| filters.prepared().includes(record, || true));

            assert_eq!(included, expected, "ISO {from:?} to {to:?}");
        }
        let by_time = DetailFilters {
            taken_to: "23:59".into(),
            ..DetailFilters::default()
        };
        assert!(by_time.prepared().includes(&shot, || true));
        assert!(!by_time.prepared().includes(&blank, || true));
    }
}
