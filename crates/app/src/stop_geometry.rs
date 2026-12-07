#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Stop {
    pub(crate) key: String,
    pub(crate) rect: [f32; 4],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageStep {
    To(String),
    BackToTheTabs,
    Stay,
}

pub(crate) fn first_stop(stops: &[Stop]) -> Option<&Stop> {
    rows_of(stops).first().and_then(|row| row.first().copied())
}

pub(crate) fn step_from(stops: &[Stop], current: &str, arrow: Arrow) -> PageStep {
    let rows = rows_of(stops);
    let Some((row, column)) = place_of(&rows, current) else {
        return PageStep::BackToTheTabs;
    };
    let from = rows[row][column];
    let target = match arrow {
        Arrow::Left if column == 0 => return PageStep::BackToTheTabs,
        Arrow::Left => Some(rows[row][column - 1]),
        Arrow::Right => rows[row].get(column + 1).copied(),
        Arrow::Up => row
            .checked_sub(1)
            .and_then(|above| nearest_across(&rows[above], center_x(from))),
        Arrow::Down => rows
            .get(row + 1)
            .and_then(|below| nearest_across(below, center_x(from))),
    };
    target.map_or(PageStep::Stay, |stop| PageStep::To(stop.key.clone()))
}

pub(crate) fn nearest_on_the_same_or_an_earlier_row(
    stops: &[Stop],
    gone: [f32; 4],
) -> Option<&Stop> {
    let [_, top, _, height] = gone;
    let bottom = top + height;
    let rows = rows_of(stops);
    let same_or_earlier = rows
        .iter()
        .rev()
        .find(|row| center_y(row[0]) <= bottom)
        .or_else(|| rows.first())?;
    nearest_across(same_or_earlier, gone[0] + gone[2] / 2.0)
}

fn rows_of(stops: &[Stop]) -> Vec<Vec<&Stop>> {
    let mut top_down: Vec<&Stop> = stops.iter().collect();
    top_down.sort_by(|one, other| center_y(one).total_cmp(&center_y(other)));
    let mut rows: Vec<Vec<&Stop>> = Vec::new();
    for stop in top_down {
        match rows.last_mut() {
            Some(row) if shares_the_row(row[0], stop) => row.push(stop),
            _ => rows.push(vec![stop]),
        }
    }
    for row in &mut rows {
        row.sort_by(|one, other| one.rect[0].total_cmp(&other.rect[0]));
    }
    rows
}

fn shares_the_row(first: &Stop, stop: &Stop) -> bool {
    let [_, top, _, height] = first.rect;
    (top..=top + height).contains(&center_y(stop))
}

fn place_of(rows: &[Vec<&Stop>], key: &str) -> Option<(usize, usize)> {
    rows.iter().enumerate().find_map(|(row, stops)| {
        let column = stops.iter().position(|stop| stop.key == key)?;
        Some((row, column))
    })
}

fn nearest_across<'a>(row: &[&'a Stop], x: f32) -> Option<&'a Stop> {
    row.iter()
        .copied()
        .min_by(|one, other| distance_across(one, x).total_cmp(&distance_across(other, x)))
}

fn distance_across(stop: &Stop, x: f32) -> f32 {
    let [left, _, width, _] = stop.rect;
    match x {
        x if x < left => left - x,
        x if x > left + width => x - (left + width),
        _ => 0.0,
    }
}

fn center_x(stop: &Stop) -> f32 {
    stop.rect[0] + stop.rect[2] / 2.0
}

fn center_y(stop: &Stop) -> f32 {
    stop.rect[1] + stop.rect[3] / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stop(key: &str, x: f32, y: f32, width: f32) -> Stop {
        Stop {
            key: key.to_owned(),
            rect: [x, y, width, 24.0],
        }
    }

    fn template_and_rule_rows() -> Vec<Stop> {
        vec![
            stop("browse", 500.0, 0.0, 60.0),
            stop("clear", 400.0, 0.0, 24.0),
            stop("edit", 430.0, 0.0, 60.0),
            stop("add", 500.0, 40.0, 60.0),
            stop("text", 180.0, 80.0, 50.0),
            stop("pattern", 230.0, 80.0, 60.0),
            stop("value", 300.0, 76.0, 200.0),
            stop("remove", 520.0, 80.0, 24.0),
        ]
    }

    #[test]
    fn the_first_stop_is_the_leftmost_on_the_top_row() {
        let stops = template_and_rule_rows();

        assert_eq!(
            first_stop(&stops).map(|stop| stop.key.as_str()),
            Some("clear")
        );
    }

    #[test]
    fn left_and_right_go_between_the_stops_on_a_row() {
        let stops = template_and_rule_rows();

        assert_eq!(
            step_from(&stops, "pattern", Arrow::Right),
            PageStep::To("value".into())
        );
        assert_eq!(
            step_from(&stops, "pattern", Arrow::Left),
            PageStep::To("text".into())
        );
        assert_eq!(step_from(&stops, "remove", Arrow::Right), PageStep::Stay);
    }

    #[test]
    fn left_from_the_first_stop_of_a_row_goes_back_to_the_tabs() {
        let stops = template_and_rule_rows();

        assert_eq!(
            step_from(&stops, "text", Arrow::Left),
            PageStep::BackToTheTabs
        );
    }

    #[test]
    fn up_and_down_land_on_the_stop_nearest_across() {
        let stops = template_and_rule_rows();

        assert_eq!(
            step_from(&stops, "add", Arrow::Down),
            PageStep::To("remove".into())
        );
        assert_eq!(
            step_from(&stops, "pattern", Arrow::Up),
            PageStep::To("add".into())
        );
        assert_eq!(
            step_from(&stops, "add", Arrow::Up),
            PageStep::To("browse".into())
        );
        assert_eq!(step_from(&stops, "browse", Arrow::Up), PageStep::Stay);
        assert_eq!(step_from(&stops, "remove", Arrow::Down), PageStep::Stay);
    }

    #[test]
    fn a_gone_stop_gives_way_to_the_nearest_on_the_same_row_or_the_one_above() {
        let stops = template_and_rule_rows();

        let same_row = nearest_on_the_same_or_an_earlier_row(&stops, [520.0, 80.0, 24.0, 24.0]);
        let row_above = nearest_on_the_same_or_an_earlier_row(&stops, [520.0, 120.0, 24.0, 24.0]);

        assert_eq!(same_row.map(|stop| stop.key.as_str()), Some("remove"));
        assert_eq!(row_above.map(|stop| stop.key.as_str()), Some("remove"));
        let above_everything =
            nearest_on_the_same_or_an_earlier_row(&stops[3..], [400.0, 0.0, 24.0, 24.0]);
        assert_eq!(above_everything.map(|stop| stop.key.as_str()), Some("add"));
    }
}
