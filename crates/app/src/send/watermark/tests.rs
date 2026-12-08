use std::path::Path;

use super::*;

fn flat_photo(width: u32, height: u32, grey: u8) -> RgbaImage {
    RgbaImage {
        width,
        height,
        pixels: [grey, grey, grey, 255].repeat((width * height) as usize),
    }
}

fn white_logo_file(folder: &Path, width: u32, height: u32) -> PathBuf {
    let file = folder.join("logo.png");
    let writer = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[255, 255, 255, 255].repeat((width * height) as usize))
        .unwrap();
    writer.finish().unwrap();
    file
}

fn logo_watermark(file: PathBuf, position: GridPosition, size: u8, opacity: u8) -> Watermark {
    Watermark {
        mark: WatermarkMark::Logo { file },
        position,
        size_percent: size,
        opacity_percent: opacity,
    }
}

fn grey_at(image: &RgbaImage, column: u32, row: u32) -> u8 {
    image.pixels[((row * image.width + column) * 4) as usize]
}

fn changed_pixels(before: &RgbaImage, after: &RgbaImage) -> Vec<(u32, u32)> {
    (0..before.height)
        .flat_map(|row| (0..before.width).map(move |column| (column, row)))
        .filter(|&(column, row)| grey_at(before, column, row) != grey_at(after, column, row))
        .collect()
}

#[test]
fn a_logo_lands_in_the_chosen_grid_cell() {
    let folder = tempfile::tempdir().unwrap();
    let logo = white_logo_file(folder.path(), 40, 20);
    let photo = flat_photo(400, 300, 0);

    for position in GridPosition::ALL {
        let marked = apply_watermark(
            photo.clone(),
            &logo_watermark(logo.clone(), position, 20, 100),
        )
        .unwrap();

        let touched = changed_pixels(&photo, &marked);
        let (left, right) = (
            touched.iter().map(|p| p.0).min().unwrap(),
            touched.iter().map(|p| p.0).max().unwrap(),
        );
        let (top, bottom) = (
            touched.iter().map(|p| p.1).min().unwrap(),
            touched.iter().map(|p| p.1).max().unwrap(),
        );
        let centre = ((left + right) / 2, (top + bottom) / 2);
        let expected = (
            [48, 200, 352][position.column() as usize],
            [28, 150, 272][position.row() as usize],
        );
        assert!(
            centre.0.abs_diff(expected.0) <= 4,
            "{position:?}: {centre:?}"
        );
        assert!(
            centre.1.abs_diff(expected.1) <= 4,
            "{position:?}: {centre:?}"
        );
    }
}

#[test]
fn the_size_is_a_percent_of_the_photos_long_edge() {
    let folder = tempfile::tempdir().unwrap();
    let logo = white_logo_file(folder.path(), 100, 50);
    let photo = flat_photo(1000, 500, 0);

    let marked = apply_watermark(
        photo.clone(),
        &logo_watermark(logo, GridPosition::TopLeft, 10, 100),
    )
    .unwrap();

    let touched = changed_pixels(&photo, &marked);
    let width =
        touched.iter().map(|p| p.0).max().unwrap() - touched.iter().map(|p| p.0).min().unwrap() + 1;
    assert!(width.abs_diff(100) <= 2, "{width}");
}

#[test]
fn opacity_mixes_the_mark_into_the_photo() {
    let folder = tempfile::tempdir().unwrap();
    let logo = white_logo_file(folder.path(), 40, 40);
    let photo = flat_photo(100, 100, 0);

    let marked =
        apply_watermark(photo, &logo_watermark(logo, GridPosition::Center, 100, 40)).unwrap();

    assert_eq!(grey_at(&marked, 50, 50), 102);
    assert_eq!(marked.pixels[3], 255);
}

#[test]
fn a_transparent_logo_leaves_the_photo_alone() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("clear.png");
    let writer = std::io::BufWriter::new(std::fs::File::create(&file).unwrap());
    let mut encoder = png::Encoder::new(writer, 8, 8);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer
        .write_image_data(&[255, 255, 255, 0].repeat(64))
        .unwrap();
    writer.finish().unwrap();
    let photo = flat_photo(100, 100, 30);

    let marked = apply_watermark(
        photo.clone(),
        &logo_watermark(file, GridPosition::Center, 50, 100),
    )
    .unwrap();

    assert_eq!(marked, photo);
}

#[test]
fn text_is_drawn_light_on_the_photo() {
    let photo = flat_photo(600, 400, 20);
    let watermark = Watermark {
        mark: WatermarkMark::Text {
            text: "Alex Photo".into(),
        },
        position: GridPosition::BottomRight,
        size_percent: 30,
        opacity_percent: 100,
    };

    let marked = apply_watermark(photo.clone(), &watermark).unwrap();

    let touched = changed_pixels(&photo, &marked);
    let brightest = touched
        .iter()
        .map(|&(column, row)| grey_at(&marked, column, row))
        .max()
        .unwrap();
    assert!(brightest > 200);
    assert!(
        touched
            .iter()
            .all(|&(column, row)| column > 300 && row > 200)
    );
}

#[test]
fn a_mark_larger_than_the_photo_is_scaled_to_fit() {
    let folder = tempfile::tempdir().unwrap();
    let logo = white_logo_file(folder.path(), 400, 400);
    let photo = flat_photo(200, 100, 0);

    let marked =
        apply_watermark(photo, &logo_watermark(logo, GridPosition::Center, 100, 100)).unwrap();

    assert_eq!((marked.width, marked.height), (200, 100));
}

#[test]
fn a_missing_or_broken_logo_is_an_error() {
    let folder = tempfile::tempdir().unwrap();
    let broken = folder.path().join("broken.png");
    std::fs::write(&broken, b"not a png").unwrap();
    let photo = flat_photo(50, 50, 0);

    let missing = apply_watermark(
        photo.clone(),
        &logo_watermark(folder.path().join("none.png"), GridPosition::Center, 20, 50),
    );
    let undecodable = apply_watermark(photo, &logo_watermark(broken, GridPosition::Center, 20, 50));

    assert!(matches!(
        missing,
        Err(WatermarkError::LogoUnreadable { .. })
    ));
    assert!(matches!(
        undecodable,
        Err(WatermarkError::LogoUndecodable { .. })
    ));
}

#[test]
fn blank_text_has_nothing_to_draw() {
    let watermark = Watermark {
        mark: WatermarkMark::Text { text: "  ".into() },
        position: GridPosition::Center,
        size_percent: 20,
        opacity_percent: 50,
    };

    let failure = apply_watermark(flat_photo(50, 50, 0), &watermark);

    assert!(matches!(failure, Err(WatermarkError::NothingToDraw)));
}

#[test]
#[ignore = "a measurement, run with --release or CARGO_PROFILE_DEV_OPT_LEVEL=3 and --nocapture"]
fn measures_the_cost_on_a_24_megapixel_photo() {
    let folder = tempfile::tempdir().unwrap();
    let logo = white_logo_file(folder.path(), 800, 400);
    let photo = flat_photo(6048, 4024, 40);
    let text = Watermark {
        mark: WatermarkMark::Text {
            text: "Alex Photo".into(),
        },
        position: GridPosition::BottomRight,
        size_percent: 20,
        opacity_percent: 60,
    };
    let timed = |label: &str, watermark: &Watermark| {
        let started = std::time::Instant::now();
        let marked = apply_watermark(photo.clone(), watermark).unwrap();
        println!("{label}: {:?} (including a 24 MP clone)", started.elapsed());
        marked
    };
    let clone_only = std::time::Instant::now();
    let _ = photo.clone();
    println!("clone alone: {:?}", clone_only.elapsed());

    timed(
        "logo 800x400 at 20%",
        &logo_watermark(logo, GridPosition::BottomRight, 20, 60),
    );
    timed("text at 20%", &text);
    let encoding = std::time::Instant::now();
    photorig_preview::encode_jpeg(&photo, 90).unwrap();
    println!("JPEG encode of the same photo: {:?}", encoding.elapsed());
}
