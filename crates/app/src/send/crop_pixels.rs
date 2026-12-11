use photorig_preview::RgbaImage;

use crate::crop_geometry::CropRectangle;

const STRAIGHT_WITHIN_DEGREES: f32 = 0.001;
const BYTES_PER_PIXEL: usize = 4;

pub(crate) fn cut_out(picture: &RgbaImage, rectangle: CropRectangle) -> Option<RgbaImage> {
    let width = rectangle.width.round().max(1.0) as u32;
    let height = rectangle.height.round().max(1.0) as u32;
    let is_inside_picture = rectangle.center_x.is_finite()
        && rectangle.center_y.is_finite()
        && picture.width > 0
        && picture.height > 0;
    if !is_inside_picture {
        return None;
    }
    match rectangle.clockwise_degrees.abs() < STRAIGHT_WITHIN_DEGREES {
        true => Some(cut_straight(picture, rectangle, width, height)),
        false => Some(cut_rotated(picture, rectangle, width, height)),
    }
}

fn cut_straight(
    picture: &RgbaImage,
    rectangle: CropRectangle,
    width: u32,
    height: u32,
) -> RgbaImage {
    let width = width.min(picture.width);
    let height = height.min(picture.height);
    let left = first_pixel(rectangle.center_x, width, picture.width);
    let top = first_pixel(rectangle.center_y, height, picture.height);
    let row_bytes = width as usize * BYTES_PER_PIXEL;
    let mut pixels = Vec::with_capacity(row_bytes * height as usize);
    for row in top..top + height {
        let start = (row as usize * picture.width as usize + left as usize) * BYTES_PER_PIXEL;
        pixels.extend_from_slice(&picture.pixels[start..start + row_bytes]);
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

fn first_pixel(center: f32, length: u32, picture_length: u32) -> u32 {
    let first = (center - length as f32 / 2.0).round().max(0.0) as u32;
    first.min(picture_length - length)
}

fn cut_rotated(
    picture: &RgbaImage,
    rectangle: CropRectangle,
    width: u32,
    height: u32,
) -> RgbaImage {
    let (width, height) = within_diagonal(picture, width, height);
    let (sin, cos) = rectangle.clockwise_degrees.to_radians().sin_cos();
    let mut pixels = Vec::with_capacity(width as usize * height as usize * BYTES_PER_PIXEL);
    for row in 0..height {
        for column in 0..width {
            let local_x = column as f32 + 0.5 - width as f32 / 2.0;
            let local_y = row as f32 + 0.5 - height as f32 / 2.0;
            let source_x = rectangle.center_x + local_x * cos - local_y * sin - 0.5;
            let source_y = rectangle.center_y + local_x * sin + local_y * cos - 0.5;
            pixels.extend_from_slice(&bilinear_pixel(picture, source_x, source_y));
        }
    }
    RgbaImage {
        width,
        height,
        pixels,
    }
}

fn within_diagonal(picture: &RgbaImage, width: u32, height: u32) -> (u32, u32) {
    let diagonal = (picture.width as f32).hypot(picture.height as f32).ceil() as u32;
    (width.min(diagonal), height.min(diagonal))
}

fn bilinear_pixel(picture: &RgbaImage, x: f32, y: f32) -> [u8; BYTES_PER_PIXEL] {
    let x = x.clamp(0.0, (picture.width - 1) as f32);
    let y = y.clamp(0.0, (picture.height - 1) as f32);
    let (left, top) = (x.floor() as u32, y.floor() as u32);
    let right = (left + 1).min(picture.width - 1);
    let bottom = (top + 1).min(picture.height - 1);
    let (across, down) = (x - left as f32, y - top as f32);
    let mut blended = [0u8; BYTES_PER_PIXEL];
    for (channel, value) in blended.iter_mut().enumerate() {
        let at = |column: u32, row: u32| {
            let offset = (row as usize * picture.width as usize + column as usize)
                * BYTES_PER_PIXEL
                + channel;
            f32::from(picture.pixels[offset])
        };
        let upper = at(left, top) * (1.0 - across) + at(right, top) * across;
        let lower = at(left, bottom) * (1.0 - across) + at(right, bottom) * across;
        *value = (upper * (1.0 - down) + lower * down).round() as u8;
    }
    blended
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture_where_each_pixel_is_its_position(width: u32, height: u32) -> RgbaImage {
        let mut pixels = Vec::new();
        for row in 0..height {
            for column in 0..width {
                pixels.extend_from_slice(&[column as u8, row as u8, 0, 255]);
            }
        }
        RgbaImage {
            width,
            height,
            pixels,
        }
    }

    fn rectangle(center: (f32, f32), size: (f32, f32), clockwise_degrees: f32) -> CropRectangle {
        CropRectangle {
            center_x: center.0,
            center_y: center.1,
            width: size.0,
            height: size.1,
            clockwise_degrees,
        }
    }

    #[test]
    fn a_straight_crop_keeps_exactly_the_pixels_inside_the_rectangle() {
        let picture = picture_where_each_pixel_is_its_position(20, 10);

        let cut = cut_out(&picture, rectangle((10.0, 5.0), (8.0, 4.0), 0.0)).unwrap();

        assert_eq!((cut.width, cut.height), (8, 4));
        assert_eq!(&cut.pixels[..2], &[6, 3]);
        assert_eq!(&cut.pixels[cut.pixels.len() - 4..][..2], &[13, 6]);
    }

    #[test]
    fn a_crop_hanging_over_the_edge_is_pulled_back_inside_the_picture() {
        let picture = picture_where_each_pixel_is_its_position(20, 10);

        let cut = cut_out(&picture, rectangle((19.0, 9.0), (8.0, 4.0), 0.0)).unwrap();

        assert_eq!((cut.width, cut.height), (8, 4));
        assert_eq!(&cut.pixels[..2], &[12, 6]);
    }

    #[test]
    fn a_straightened_crop_has_the_rectangles_size_and_samples_along_its_tilt() {
        let picture = picture_where_each_pixel_is_its_position(100, 100);

        let cut = cut_out(&picture, rectangle((50.0, 50.0), (40.0, 20.0), 90.0)).unwrap();

        assert_eq!((cut.width, cut.height), (40, 20));
        let first_row_last_pixel = &cut.pixels[(cut.width as usize - 1) * 4..][..4];
        assert!(first_row_last_pixel[0] <= 60 && first_row_last_pixel[0] >= 58);
        assert!(first_row_last_pixel[1] >= 69);
    }

    #[test]
    fn a_rotated_crop_far_larger_than_the_picture_is_limited_to_the_pictures_diagonal() {
        let picture = picture_where_each_pixel_is_its_position(20, 10);
        let diagonal = 20.0_f32.hypot(10.0).ceil() as u32;

        let cut = cut_out(&picture, rectangle((10.0, 5.0), (4.3e9, 4.3e9), 1.0)).unwrap();

        assert!(cut.width <= diagonal && cut.height <= diagonal);
        assert_eq!(
            cut.pixels.len(),
            cut.width as usize * cut.height as usize * 4
        );
    }
}
