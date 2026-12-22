use super::focus_labels::{AF_POINT_LABELS_51, AF_POINT_LABELS_105, AF_POINT_LABELS_153};
use crate::Result;
use crate::raw::{MakerNote, tag};
use crate::tiff::{ByteOrder, Source, none_if_damaged};

const LONGEST_AF_INFO: u64 = 512;
const VERSION_LENGTH: usize = 4;
const SAMPLE_BYTES: usize = 2;
const DETECTION_METHOD_BYTE: usize = 4;
const CONTRAST_DETECT: u8 = 1;
const POINT_SCHEMA_BYTE: usize = 6;
const COORDINATES_AVAILABLE_BYTE: usize = 7;
const COORDINATES_AVAILABLE: u8 = 1;
const NO_PRIMARY_POINT: u8 = 0;
const UNKNOWN_AREA_SIZE_FRACTION: f32 = 0.05;
const SENSOR_ASPECT: f32 = 1.5;
// https://exiftool.org/TagNames/Nikon.html: CropHiSpeed
const CROP_HI_SPEED_TAG: u16 = 0x001B;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FocusArea {
    pub center_x: f32,
    pub center_y: f32,
    pub width: f32,
    pub height: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FocusPoints {
    pub primary: Option<FocusArea>,
    pub others: Vec<FocusArea>,
}

impl FocusPoints {
    pub fn is_known(&self) -> bool {
        self.primary.is_some()
    }
}

#[derive(Debug, Clone, Copy)]
struct ImageSpaceOffsets {
    image_width: usize,
    image_height: usize,
    center_x: usize,
    center_y: usize,
    area_width: usize,
    area_height: usize,
}

// Nikon Z 6 NEF samples.
const EXPEED_6_AREA: ImageSpaceOffsets = ImageSpaceOffsets {
    image_width: 0x2A,
    image_height: 0x2C,
    center_x: 0x2E,
    center_y: 0x30,
    area_width: 0x32,
    area_height: 0x34,
};

// https://exiftool.org/TagNames/Nikon.html#AFInfo2V0400
const EXPEED_7_AREA: ImageSpaceOffsets = ImageSpaceOffsets {
    image_width: 0x3E,
    image_height: 0x40,
    center_x: 0x42,
    center_y: 0x44,
    area_width: 0x46,
    area_height: 0x48,
};

// The camera enlarges a DX crop to fill the AF image, but only masks the edges for 1:1 and 16:9.
fn largest_area_with_picture_proportions(
    (af_width, af_height): (f32, f32),
    picture_size: Option<(u32, u32)>,
) -> (f32, f32) {
    let Some((picture_width, picture_height)) =
        picture_size.filter(|&(width, height)| width > 0 && height > 0)
    else {
        return (af_width, af_height);
    };
    let picture_aspect = picture_width as f32 / picture_height as f32;
    match picture_aspect > af_width / af_height {
        true => (af_width, af_width / picture_aspect),
        false => (af_height * picture_aspect, af_height),
    }
}

#[derive(Debug, Clone, Copy)]
struct CropFrame {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

fn read_crop_frame(source: &mut impl Source, note: &MakerNote) -> Result<Option<CropFrame>> {
    let Some(entry) = note.ifd.entry(CROP_HI_SPEED_TAG) else {
        return Ok(None);
    };
    let values = none_if_damaged(note.tiff.read_unsigned_values(source, entry))?;
    Ok(values.and_then(|values| crop_frame_from_values(&values)))
}

fn crop_frame_from_values(values: &[u32]) -> Option<CropFrame> {
    let [
        _,
        full_width,
        full_height,
        crop_width,
        crop_height,
        crop_left,
        crop_top,
    ] = <[u32; 7]>::try_from(values).ok()?;
    let has_area = crop_width > 0 && crop_height > 0;
    let is_inside_full_frame = crop_left.checked_add(crop_width)? <= full_width
        && crop_top.checked_add(crop_height)? <= full_height;
    (has_area && is_inside_full_frame).then_some(CropFrame {
        left: crop_left as f32 / full_width as f32,
        top: crop_top as f32 / full_height as f32,
        width: crop_width as f32 / full_width as f32,
        height: crop_height as f32 / full_height as f32,
    })
}

fn viewfinder_point_in_crop(area: FocusArea, crop: Option<CropFrame>) -> Option<FocusArea> {
    let Some(crop) = crop else {
        return Some(area);
    };
    let center_x = (area.center_x - crop.left) / crop.width;
    let center_y = (area.center_y - crop.top) / crop.height;
    if !(0.0..=1.0).contains(&center_x) || !(0.0..=1.0).contains(&center_y) {
        return None;
    }
    Some(FocusArea {
        center_x,
        center_y,
        width: area.width / crop.width,
        height: area.height / crop.height,
    })
}

#[derive(Debug, Clone, Copy)]
struct ViewfinderLayout {
    primary_point_byte: usize,
    live_view_area: ImageSpaceOffsets,
    grids: &'static [PointGrid],
}

const AF_INFO_0100: ViewfinderLayout = ViewfinderLayout {
    primary_point_byte: 7,
    live_view_area: ImageSpaceOffsets {
        image_width: 0x10,
        image_height: 0x12,
        center_x: 0x14,
        center_y: 0x16,
        area_width: 0x18,
        area_height: 0x1A,
    },
    grids: &[GRID_51],
};

const AF_INFO_0101: ViewfinderLayout = ViewfinderLayout {
    primary_point_byte: 0x44,
    live_view_area: ImageSpaceOffsets {
        image_width: 0x46,
        image_height: 0x48,
        center_x: 0x4A,
        center_y: 0x4C,
        area_width: 0x4E,
        area_height: 0x50,
    },
    grids: &[GRID_51, GRID_153],
};

const AF_INFO_0301: ViewfinderLayout = ViewfinderLayout {
    primary_point_byte: 0x38,
    live_view_area: EXPEED_6_AREA,
    grids: &[GRID_105],
};

#[derive(Debug, Clone, Copy)]
struct PointGrid {
    labels: &'static [&'static str],
    schema: u8,
    columns: usize,
    rows: usize,
    shortened_rows: &'static [usize],
    column_step: f32,
    side_columns: usize,
    side_gap: f32,
    row_step: f32,
    point_width: f32,
    first_used_byte: usize,
    used_bytes: usize,
}

const GRID_51: PointGrid = PointGrid {
    labels: &AF_POINT_LABELS_51,
    schema: 1,
    columns: 11,
    rows: 5,
    shortened_rows: &[0, 4],
    column_step: 0.062,
    side_columns: 0,
    side_gap: 0.0,
    row_step: 0.09,
    point_width: 0.026,
    first_used_byte: 0x08,
    used_bytes: 7,
};

const GRID_153: PointGrid = PointGrid {
    labels: &AF_POINT_LABELS_153,
    schema: 7,
    columns: 17,
    rows: 9,
    shortened_rows: &[],
    column_step: 0.043,
    side_columns: 0,
    side_gap: 0.0,
    row_step: 0.056,
    point_width: 0.02,
    first_used_byte: 0x08,
    used_bytes: 20,
};

// Nikon D6 map of https://github.com/musselwhizzle/Focus-Points, in pixels of its 5568 x 3712 picture.
const GRID_105: PointGrid = PointGrid {
    labels: &AF_POINT_LABELS_105,
    schema: 9,
    columns: 15,
    rows: 7,
    shortened_rows: &[],
    column_step: 200.0 / 5568.0,
    side_columns: 5,
    side_gap: 138.0 / 5568.0,
    row_step: 196.0 / 3712.0,
    point_width: 138.0 / 5568.0,
    first_used_byte: 0x0A,
    used_bytes: 14,
};

pub(in crate::raw) fn read_focus_points(
    source: &mut impl Source,
    maker_note: Option<&MakerNote>,
    picture_size: Option<(u32, u32)>,
) -> Result<FocusPoints> {
    let Some(note) = maker_note else {
        return Ok(FocusPoints::default());
    };
    let af_info = note
        .tiff
        .read_bytes(source, &note.ifd, tag::NIKON_AF_INFO_2, LONGEST_AF_INFO)?;
    let crop = read_crop_frame(source, note)?;
    Ok(af_info.map_or_else(FocusPoints::default, |af_info| {
        focus_points_in_af_info(&af_info, note.tiff.byte_order, picture_size, crop)
    }))
}

fn focus_points_in_af_info(
    af_info: &[u8],
    byte_order: ByteOrder,
    picture_size: Option<(u32, u32)>,
    crop: Option<CropFrame>,
) -> FocusPoints {
    match af_info.get(..VERSION_LENGTH) {
        Some(b"0300") => image_space_focus(af_info, byte_order, EXPEED_6_AREA, picture_size),
        Some(b"0301") => match af_info.get(COORDINATES_AVAILABLE_BYTE) {
            Some(&COORDINATES_AVAILABLE) => {
                image_space_focus(af_info, byte_order, EXPEED_6_AREA, picture_size)
            }
            _ => viewfinder_focus(af_info, byte_order, AF_INFO_0301, picture_size, crop),
        },
        Some(b"0400" | b"0401" | b"0402") => {
            image_space_focus(af_info, byte_order, EXPEED_7_AREA, picture_size)
        }
        Some(b"0100") => viewfinder_focus(af_info, byte_order, AF_INFO_0100, picture_size, crop),
        Some(b"0101") => viewfinder_focus(af_info, byte_order, AF_INFO_0101, picture_size, crop),
        _ => FocusPoints::default(),
    }
}

fn image_space_focus(
    af_info: &[u8],
    byte_order: ByteOrder,
    offsets: ImageSpaceOffsets,
    picture_size: Option<(u32, u32)>,
) -> FocusPoints {
    let has_coordinates = af_info.get(COORDINATES_AVAILABLE_BYTE) == Some(&COORDINATES_AVAILABLE);
    let primary = has_coordinates
        .then(|| area_in_image_space(af_info, byte_order, offsets, picture_size))
        .flatten();
    FocusPoints {
        primary,
        others: Vec::new(),
    }
}

fn viewfinder_focus(
    af_info: &[u8],
    byte_order: ByteOrder,
    layout: ViewfinderLayout,
    picture_size: Option<(u32, u32)>,
    crop: Option<CropFrame>,
) -> FocusPoints {
    if af_info.get(DETECTION_METHOD_BYTE) == Some(&CONTRAST_DETECT) {
        return FocusPoints {
            primary: area_in_image_space(af_info, byte_order, layout.live_view_area, picture_size),
            others: Vec::new(),
        };
    }
    let Some(grid) = grid_of(af_info, layout) else {
        return FocusPoints::default();
    };
    let primary_label_number = af_info
        .get(layout.primary_point_byte)
        .copied()
        .filter(|&number| number != NO_PRIMARY_POINT)
        .map(usize::from);
    let primary = primary_label_number
        .and_then(|number| point_in_grid(grid, number))
        .and_then(|area| viewfinder_point_in_crop(area, crop));
    let others = points_used_other_than(af_info, grid, primary_label_number)
        .into_iter()
        .filter_map(|area| viewfinder_point_in_crop(area, crop))
        .collect();
    FocusPoints { primary, others }
}

fn grid_of(af_info: &[u8], layout: ViewfinderLayout) -> Option<PointGrid> {
    let schema = *af_info.get(POINT_SCHEMA_BYTE)?;
    layout
        .grids
        .iter()
        .copied()
        .find(|grid| grid.schema == schema)
}

fn points_used_other_than(
    af_info: &[u8],
    grid: PointGrid,
    primary_label_number: Option<usize>,
) -> Vec<FocusArea> {
    let used_bits = af_info
        .get(grid.first_used_byte..grid.first_used_byte + grid.used_bytes)
        .unwrap_or_default();
    used_bits
        .iter()
        .enumerate()
        .flat_map(|(byte_index, byte)| {
            (0..8)
                .filter(move |bit| byte & (1 << bit) != 0)
                .map(move |bit| byte_index * 8 + bit + 1)
        })
        .filter(|&number| Some(number) != primary_label_number)
        .filter_map(|number| point_in_grid(grid, number))
        .collect()
}

fn point_in_grid(grid: PointGrid, label_number: usize) -> Option<FocusArea> {
    let label = grid.labels.get(label_number.checked_sub(1)?)?;
    let (row_letter, column_digits) = label.split_at(1);
    let row = usize::from(row_letter.as_bytes()[0].checked_sub(b'A')?);
    let column_number: usize = column_digits.parse().ok()?;
    let shift = usize::from(grid.shortened_rows.contains(&row));
    let column = column_number.checked_sub(1)? + shift;
    let offset_from_middle = |index: usize, count: usize| index as f32 - (count as f32 - 1.0) / 2.0;
    let column_offset = offset_from_middle(column, grid.columns);
    let side_gap = match column < grid.side_columns || column + grid.side_columns >= grid.columns {
        true => column_offset.signum() * grid.side_gap,
        false => 0.0,
    };
    Some(FocusArea {
        center_x: 0.5 + column_offset * grid.column_step + side_gap,
        center_y: 0.5 + offset_from_middle(row, grid.rows) * grid.row_step,
        width: grid.point_width,
        height: grid.point_width * SENSOR_ASPECT,
    })
}

fn area_in_image_space(
    af_info: &[u8],
    byte_order: ByteOrder,
    offsets: ImageSpaceOffsets,
    picture_size: Option<(u32, u32)>,
) -> Option<FocusArea> {
    let read = |offset: usize| -> Option<f32> {
        let bytes = af_info.get(offset..offset + SAMPLE_BYTES)?;
        Some(f32::from(byte_order.u16([bytes[0], bytes[1]])))
    };
    let (image_width, image_height) = (read(offsets.image_width)?, read(offsets.image_height)?);
    let (center_x, center_y) = (read(offsets.center_x)?, read(offsets.center_y)?);
    if image_width <= 0.0 || image_height <= 0.0 {
        return None;
    }
    let (width, height) =
        largest_area_with_picture_proportions((image_width, image_height), picture_size);
    let center_x = center_x - (image_width - width) / 2.0;
    let center_y = center_y - (image_height - height) / 2.0;
    if center_x < 0.0 || center_y < 0.0 || center_x > width || center_y > height {
        return None;
    }
    let side = |size: Option<f32>, picture: f32, unknown: f32| match size {
        Some(size) if size > 0.0 => (size / picture).min(1.0),
        _ => unknown,
    };
    Some(FocusArea {
        center_x: center_x / width,
        center_y: center_y / height,
        width: side(read(offsets.area_width), width, UNKNOWN_AREA_SIZE_FRACTION),
        height: side(
            read(offsets.area_height),
            height,
            UNKNOWN_AREA_SIZE_FRACTION * SENSOR_ASPECT,
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 0.001;

    fn near(actual: f32, expected: f32) -> bool {
        (actual - expected).abs() < TOLERANCE
    }

    fn focus_points_in_af_info(af_info: &[u8], byte_order: ByteOrder) -> FocusPoints {
        super::focus_points_in_af_info(af_info, byte_order, None, None)
    }

    fn expeed_6_af_info(coordinates_available: u8, centre: (u16, u16)) -> Vec<u8> {
        let mut af_info = vec![0; 0x40];
        af_info[..4].copy_from_slice(b"0300");
        af_info[4] = 2;
        af_info[6] = 0;
        af_info[COORDINATES_AVAILABLE_BYTE] = coordinates_available;
        for (offset, value) in [
            (0x2A, 6048u16),
            (0x2C, 4024),
            (0x2E, centre.0),
            (0x30, centre.1),
            (0x32, 285),
            (0x34, 308),
        ] {
            af_info[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        af_info
    }

    fn viewfinder_af_info(
        version: &[u8; 4],
        schema: u8,
        primary_byte: usize,
        primary: u8,
    ) -> Vec<u8> {
        let mut af_info = vec![0; 0x60];
        af_info[..4].copy_from_slice(version);
        af_info[DETECTION_METHOD_BYTE] = 0;
        af_info[POINT_SCHEMA_BYTE] = schema;
        af_info[primary_byte] = primary;
        af_info
    }

    fn expeed_7_af_info(
        version: &[u8; 4],
        byte_order: ByteOrder,
        image: (u16, u16),
        centre: (u16, u16),
    ) -> Vec<u8> {
        let mut af_info = version.to_vec();
        af_info.resize(EXPEED_7_AREA.image_width, 0);
        af_info[COORDINATES_AVAILABLE_BYTE] = COORDINATES_AVAILABLE;
        for value in [image.0, image.1, centre.0, centre.1, 24, 32] {
            af_info.extend(match byte_order {
                ByteOrder::Little => value.to_le_bytes(),
                ByteOrder::Big => value.to_be_bytes(),
            });
        }
        af_info
    }

    #[test]
    fn a_z_6_area_is_the_centre_and_size_of_the_af_rectangle_in_the_frame() {
        let focus = focus_points_in_af_info(&expeed_6_af_info(1, (3024, 2012)), ByteOrder::Little);

        let area = focus.primary.unwrap();
        assert!(near(area.center_x, 0.5) && near(area.center_y, 0.5));
        assert!(near(area.width, 285.0 / 6048.0) && near(area.height, 308.0 / 4024.0));
        assert!(focus.others.is_empty());
    }

    #[test]
    fn a_z_6_area_off_centre_lands_off_centre() {
        let focus = focus_points_in_af_info(&expeed_6_af_info(1, (1512, 2296)), ByteOrder::Little);

        let area = focus.primary.unwrap();
        assert!(near(area.center_x, 0.25));
        assert!(near(area.center_y, 2296.0 / 4024.0));
    }

    #[test]
    fn a_z_6_that_wrote_no_coordinates_has_no_focus_point() {
        let focus = focus_points_in_af_info(&expeed_6_af_info(0, (0, 0)), ByteOrder::Little);

        assert!(!focus.is_known());
    }

    #[test]
    fn an_area_outside_the_af_image_is_not_a_focus_point() {
        let focus = focus_points_in_af_info(&expeed_6_af_info(1, (7000, 100)), ByteOrder::Little);

        assert!(!focus.is_known());
    }

    #[test]
    fn a_d750_primary_point_c6_is_the_middle_of_the_frame() {
        let mut af_info = viewfinder_af_info(b"0100", 1, 7, 1);
        af_info[8] = 0b0000_0011;

        let focus = focus_points_in_af_info(&af_info, ByteOrder::Little);

        let primary = focus.primary.unwrap();
        assert!(near(primary.center_x, 0.5) && near(primary.center_y, 0.5));
        assert_eq!(focus.others.len(), 1);
        assert!(
            focus.others[0].center_y < primary.center_y,
            "B6 is above C6"
        );
    }

    #[test]
    fn a_d750_outer_rows_sit_between_the_outer_columns_of_the_inner_rows() {
        let top_left =
            focus_points_in_af_info(&viewfinder_af_info(b"0100", 1, 7, 46), ByteOrder::Little)
                .primary
                .unwrap();
        let middle_left =
            focus_points_in_af_info(&viewfinder_af_info(b"0100", 1, 7, 49), ByteOrder::Little)
                .primary
                .unwrap();

        assert!(top_left.center_x > middle_left.center_x);
        assert!(top_left.center_y < middle_left.center_y);
        assert!(near(middle_left.center_x, 0.5 - 5.0 * 0.062));
    }

    #[test]
    fn a_d750_without_a_primary_point_still_shows_the_points_in_use() {
        let mut af_info = viewfinder_af_info(b"0100", 1, 7, 0);
        af_info[8] = 0b0000_0001;

        let focus = focus_points_in_af_info(&af_info, ByteOrder::Little);

        assert!(focus.primary.is_none());
        assert_eq!(focus.others.len(), 1);
    }

    #[test]
    fn a_d5_153_point_primary_e9_is_the_middle_of_the_frame() {
        let mut af_info = viewfinder_af_info(b"0101", 7, 0x44, 1);
        af_info[8] = 0b0000_0011;

        let focus = focus_points_in_af_info(&af_info, ByteOrder::Little);

        let primary = focus.primary.unwrap();
        assert!(near(primary.center_x, 0.5) && near(primary.center_y, 0.5));
        assert_eq!(focus.others.len(), 1);
        assert!(
            focus.others[0].center_y < primary.center_y,
            "D9 is above E9"
        );
    }

    #[test]
    fn a_d5_corner_point_stays_inside_the_frame() {
        let top_left = focus_points_in_af_info(
            &viewfinder_af_info(b"0101", 7, 0x44, 149),
            ByteOrder::Little,
        )
        .primary
        .unwrap();
        let bottom_right =
            focus_points_in_af_info(&viewfinder_af_info(b"0101", 7, 0x44, 99), ByteOrder::Little)
                .primary
                .unwrap();

        assert!(top_left.center_x > 0.0 && top_left.center_y > 0.0);
        assert!(bottom_right.center_x < 1.0 && bottom_right.center_y < 1.0);
        assert!(top_left.center_x < 0.5 && bottom_right.center_x > 0.5);
    }

    #[test]
    fn live_view_contrast_detect_uses_the_rectangle_the_body_wrote() {
        let mut af_info = vec![0; 0x60];
        af_info[..4].copy_from_slice(b"0101");
        af_info[DETECTION_METHOD_BYTE] = CONTRAST_DETECT;
        for (offset, value) in [
            (0x46, 5568u16),
            (0x48, 3712),
            (0x4A, 2784),
            (0x4C, 928),
            (0x4E, 400),
            (0x50, 300),
        ] {
            af_info[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
        }

        let focus = focus_points_in_af_info(&af_info, ByteOrder::Big);

        let area = focus.primary.unwrap();
        assert!(near(area.center_x, 0.5) && near(area.center_y, 0.25));
    }

    #[test]
    fn an_expeed_7_area_is_known_once_its_centre_is_complete_and_coordinates_are_available() {
        for version in [b"0400", b"0401", b"0402"] {
            for byte_order in [ByteOrder::Little, ByteOrder::Big] {
                let mut af_info = expeed_7_af_info(version, byte_order, (480, 320), (120, 80));
                for length in 0..=af_info.len() {
                    assert_eq!(
                        focus_points_in_af_info(&af_info[..length], byte_order).is_known(),
                        length >= EXPEED_7_AREA.center_y + SAMPLE_BYTES,
                        "{version:?} {byte_order:?} {length}"
                    );
                }
                af_info[COORDINATES_AVAILABLE_BYTE] = 0;
                assert!(!focus_points_in_af_info(&af_info, byte_order).is_known());
            }
        }
    }

    #[test]
    fn an_area_is_placed_in_the_part_of_the_af_image_the_picture_shows() {
        let whole = (480, 320);
        for (image, centre, picture, expected) in [
            (whole, (120, 80), None, Some([0.25, 0.25, 0.05, 0.1])),
            (
                whole,
                (120, 80),
                Some((240, 160)),
                Some([0.25, 0.25, 0.05, 0.1]),
            ),
            (
                whole,
                (160, 80),
                Some((320, 320)),
                Some([0.25, 0.25, 0.075, 0.1]),
            ),
            (
                whole,
                (120, 95),
                Some((480, 270)),
                Some([0.25, 0.2593, 0.05, 0.1185]),
            ),
            (whole, (40, 160), Some((320, 320)), None),
            (whole, (240, 10), Some((480, 270)), None),
            (whole, (481, 160), None, None),
            (whole, (240, 321), None, None),
            ((0, 320), (0, 0), None, None),
            ((480, 0), (0, 0), None, None),
        ] {
            let af_info = expeed_7_af_info(b"0400", ByteOrder::Little, image, centre);
            let area =
                super::focus_points_in_af_info(&af_info, ByteOrder::Little, picture, None).primary;

            let placed = area.map(|area| [area.center_x, area.center_y, area.width, area.height]);
            assert_eq!(
                placed.is_some(),
                expected.is_some(),
                "{centre:?} {picture:?}"
            );
            for (actual, expected) in placed.iter().flatten().zip(expected.iter().flatten()) {
                assert!(
                    near(*actual, *expected),
                    "{centre:?} {picture:?}: {placed:?}"
                );
            }
        }
    }

    #[test]
    fn a_d6_names_and_places_its_105_viewfinder_points() {
        let mut af_info = viewfinder_af_info(b"0301", 9, 0x38, 0);
        for (number, label, x, y) in [
            (102, "A1", 1246.0, 1268.0),
            (105, "G1", 1246.0, 2444.0),
            (67, "A15", 4322.0, 1268.0),
            (70, "G15", 4322.0, 2444.0),
            (1, "D8", 2784.0, 1856.0),
            (71, "D5", 2046.0, 1856.0),
            (29, "D6", 2384.0, 1856.0),
        ] {
            assert_eq!(AF_POINT_LABELS_105[number - 1], label);
            af_info[0x38] = number as u8;
            let area = focus_points_in_af_info(&af_info, ByteOrder::Little)
                .primary
                .unwrap();
            assert!(
                near(area.center_x, x / 5568.0) && near(area.center_y, y / 3712.0),
                "{label}: {area:?}"
            );
            assert!(near(area.width, 138.0 / 5568.0) && near(area.height, 138.0 / 3712.0));
        }
        let z_body = viewfinder_af_info(b"0300", 0, 0x38, 43);
        assert!(!focus_points_in_af_info(&z_body, ByteOrder::Little).is_known());
    }

    #[test]
    fn viewfinder_points_are_moved_into_the_centred_crop_and_outside_points_are_dropped() {
        let half = crop_frame_from_values(&[2, 6000, 4000, 3000, 2000, 1500, 1000]);
        let square = crop_frame_from_values(&[17, 5568, 3712, 3712, 3712, 928, 0]);
        let d6_center = viewfinder_af_info(b"0301", 9, 0x38, 1);
        let d5_corner = viewfinder_af_info(b"0101", 7, 0x44, 149);
        for (block, crop, expected) in [
            (&d6_center, half, Some([0.5, 0.5, 0.0496, 0.0744])),
            (&d5_corner, square, None),
            (&d5_corner, None, Some([0.156, 0.276, 0.02, 0.03])),
        ] {
            let area = super::focus_points_in_af_info(block, ByteOrder::Little, None, crop).primary;
            let placed = area.map(|area| [area.center_x, area.center_y, area.width, area.height]);
            assert_eq!(placed.is_some(), expected.is_some());
            for (actual, expected) in placed.iter().flatten().zip(expected.iter().flatten()) {
                assert!(near(*actual, *expected), "{placed:?} != {expected:?}");
            }
        }
        for values in [
            &[2, 6000, 4000, 3000, 2000, 1500][..],
            &[2, 6000, 4000, 0, 2000, 1500, 1000],
            &[2, 6000, 4000, 6001, 2000, 0, 0],
            &[2, 6000, 4000, 3000, 2000, 4000, 0],
        ] {
            assert!(crop_frame_from_values(values).is_none());
        }
    }

    #[test]
    fn versions_and_schemas_it_does_not_know_have_no_focus_point() {
        assert!(!focus_points_in_af_info(b"0500", ByteOrder::Little).is_known());
        assert!(
            !focus_points_in_af_info(&viewfinder_af_info(b"0100", 2, 7, 1), ByteOrder::Little)
                .is_known()
        );
        assert!(
            !focus_points_in_af_info(&viewfinder_af_info(b"0100", 7, 7, 1), ByteOrder::Little)
                .is_known()
        );
        assert!(!focus_points_in_af_info(b"03", ByteOrder::Little).is_known());
    }
}
