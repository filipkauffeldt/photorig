use super::focus::{FocusArea, FocusPoints, area_in_image};
use super::maker_note::MakerNote;
use crate::Result;
use crate::tiff::{ByteOrder, Source};

// https://exiftool.org/TagNames/Canon.html#AFInfo2
const AF_INFO_2: u16 = 0x0026;
const AF_INFO_3: u16 = 0x003C;
const BITS_PER_WORD: usize = 16;
// Width, height, x and y.
const WORDS_PER_POINT: usize = 4;
// The 1053-point bodies write under 9 KiB.
const LONGEST_AF_INFO: u64 = 64 * 1024;

struct PointInFocus {
    // AF image pixels from the middle, y downwards.
    offset: (f32, f32),
    area: FocusArea,
}

#[derive(Debug, Clone, Copy)]
enum PositiveY {
    Up,
    Down,
}

pub(super) fn read_focus_points(
    source: &mut impl Source,
    note: &MakerNote,
    camera_model: Option<&str>,
) -> Result<FocusPoints> {
    let Some(af_info) = read_af_info_words(source, note)? else {
        return Ok(FocusPoints::default());
    };
    Ok(focus_points_in_af_info(
        &af_info,
        positive_y_of(camera_model),
    ))
}

fn focus_points_in_af_info(af_info: &[u16], positive_y: PositiveY) -> FocusPoints {
    with_the_most_central_as_primary(points_in_focus(af_info, positive_y))
}

fn read_af_info_words(source: &mut impl Source, note: &MakerNote) -> Result<Option<Vec<u16>>> {
    let tag = match note.ifd.entry(AF_INFO_2) {
        Some(_) => AF_INFO_2,
        None => AF_INFO_3,
    };
    let bytes = note
        .tiff
        .read_bytes(source, &note.ifd, tag, LONGEST_AF_INFO)?;
    Ok(bytes.map(|bytes| words_of(&bytes, note.tiff.byte_order)))
}

fn words_of(bytes: &[u8], byte_order: ByteOrder) -> Vec<u16> {
    let pairs = bytes.as_chunks().0;
    pairs.iter().map(|&pair| byte_order.u16(pair)).collect()
}

// https://exiftool.org/TagNames/Canon.html#AFInfo: up on EOS bodies (also seen in the EOS R7 and
// R6 Mark II samples), down on PowerShot bodies.
fn positive_y_of(camera_model: Option<&str>) -> PositiveY {
    match camera_model.is_some_and(|model| model.contains("PowerShot")) {
        true => PositiveY::Down,
        false => PositiveY::Up,
    }
}

fn points_in_focus(af_info: &[u16], positive_y: PositiveY) -> Vec<PointInFocus> {
    let [
        _size,
        _area_mode,
        point_count,
        valid_count,
        _picture_width,
        _picture_height,
        image_width,
        image_height,
        point_words @ ..,
    ] = af_info
    else {
        return Vec::new();
    };
    let point_count = usize::from(*point_count);
    let geometry_length = WORDS_PER_POINT * point_count;
    let used_length = geometry_length + point_count.div_ceil(BITS_PER_WORD);
    let Some(point_words) = point_words.get(..used_length) else {
        return Vec::new();
    };
    let (geometry, in_focus_bits) = point_words.split_at(geometry_length);
    let image = (f32::from(*image_width), f32::from(*image_height));
    (0..point_count.min(usize::from(*valid_count)))
        .filter(|point| in_focus_bits[point / BITS_PER_WORD] & (1 << (point % BITS_PER_WORD)) != 0)
        .filter_map(|point| {
            let signed = |column: usize| f32::from(geometry[column * point_count + point] as i16);
            let (width, height, x, y) = (signed(0), signed(1), signed(2), signed(3));
            let down = match positive_y {
                PositiveY::Up => -y,
                PositiveY::Down => y,
            };
            let center = (image.0 / 2.0 + x, image.1 / 2.0 + down);
            let area = area_in_image(image, center, (width, height))?;
            Some(PointInFocus {
                offset: (x, down),
                area,
            })
        })
        .collect()
}

// Offsets stay whole pixels so that equally central points tie exactly and the first one wins.
fn with_the_most_central_as_primary(mut points: Vec<PointInFocus>) -> FocusPoints {
    let count = points.len() as f32;
    let middle_x = points.iter().map(|point| point.offset.0).sum::<f32>() / count;
    let middle_y = points.iter().map(|point| point.offset.1).sum::<f32>() / count;
    let squared_distance_to_middle = |point: &PointInFocus| {
        (point.offset.0 - middle_x).powi(2) + (point.offset.1 - middle_y).powi(2)
    };
    let most_central = points
        .iter()
        .enumerate()
        .min_by(|(_, one), (_, other)| {
            squared_distance_to_middle(one).total_cmp(&squared_distance_to_middle(other))
        })
        .map(|(position, _)| position);
    let primary = most_central.map(|position| points.remove(position).area);
    FocusPoints {
        primary,
        others: points.into_iter().map(|point| point.area).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 0.001;
    const IMAGE: (u16, u16) = (600, 400);

    fn af_info(
        (image_width, image_height): (u16, u16),
        valid_count: u16,
        points: &[(i16, i16)],
        in_focus: &[usize],
    ) -> Vec<u16> {
        let count = points.len() as u16;
        let mut words = vec![0, 2, count, valid_count, 0, 0, image_width, image_height];
        words.extend(points.iter().map(|_| 60));
        words.extend(points.iter().map(|_| 40));
        words.extend(points.iter().map(|&(x, _)| x as u16));
        words.extend(points.iter().map(|&(_, y)| y as u16));
        let mut bits = vec![0u16; points.len().div_ceil(BITS_PER_WORD)];
        for &point in in_focus {
            bits[point / BITS_PER_WORD] |= 1 << (point % BITS_PER_WORD);
        }
        words.extend(bits);
        words
    }

    fn centres(focus: &FocusPoints) -> Vec<(f32, f32)> {
        let areas = focus.primary.iter().chain(&focus.others);
        areas.map(|area| (area.center_x, area.center_y)).collect()
    }

    #[test]
    fn only_the_points_in_focus_are_shown_with_the_most_central_first() {
        let row = [(-60, 100), (0, 100), (60, 100), (0, -100)];
        let many: Vec<(i16, i16)> = (0..40).map(|number| (number * 5 - 100, 0)).collect();
        let mut more_points_than_data = af_info(IMAGE, 1, &[(0, 0)], &[0]);
        more_points_than_data[2] = u16::MAX;
        let mut truncated = af_info(IMAGE, 1, &[(0, 0)], &[0]);
        truncated.pop();
        for (name, words, expected) in [
            (
                "several",
                af_info(IMAGE, 4, &row, &[0, 1, 2]),
                vec![(0.5, 0.25), (0.4, 0.25), (0.6, 0.25)],
            ),
            (
                "bits past the first word",
                af_info(IMAGE, 40, &many, &[35]),
                vec![(0.625, 0.5)],
            ),
            (
                "beyond the valid points",
                af_info(IMAGE, 0, &[(0, 0)], &[0]),
                vec![],
            ),
            (
                "outside the picture",
                af_info(IMAGE, 2, &[(301, 0), (0, -201)], &[0, 1]),
                vec![],
            ),
            ("no image size", af_info((0, 0), 1, &[(0, 0)], &[0]), vec![]),
            ("more points than data", more_points_than_data, vec![]),
            ("truncated", truncated, vec![]),
            ("cut in the header", vec![0; 7], vec![]),
        ] {
            let shown = centres(&focus_points_in_af_info(&words, PositiveY::Up));

            assert_eq!(shown.len(), expected.len(), "{name}: {shown:?}");
            for (actual, expected) in shown.iter().zip(&expected) {
                let off = (actual.0 - expected.0).hypot(actual.1 - expected.1);
                assert!(off < TOLERANCE, "{name}: {shown:?}");
            }
        }
    }

    #[test]
    fn y_counts_upwards_on_eos_bodies_and_downwards_on_powershot_bodies() {
        let words = af_info(IMAGE, 1, &[(150, 100)], &[0]);
        for (model, expected) in [
            ("Canon EOS R5", (0.75, 0.25)),
            ("Canon PowerShot G1 X", (0.75, 0.75)),
        ] {
            let focus = focus_points_in_af_info(&words, positive_y_of(Some(model)));

            assert_eq!(centres(&focus), [expected], "{model}");
        }
    }
}
