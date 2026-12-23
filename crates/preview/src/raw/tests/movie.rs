use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;

use super::canon_cr3::{CANON_METADATA_UUID, camera_tiff, exif_tiff, iso_box, uuid_box};
use super::*;

// 2026-12-01 09:30:00 in seconds since 1904-01-01.
const CREATED: u64 = 3_878_962_200;

fn time(text: &str) -> NaiveDateTime {
    text.parse().unwrap()
}

fn movie_header(version: u8, timescale: u32, length: u64) -> Vec<u8> {
    let mut body = vec![version, 0, 0, 0];
    match version {
        1 => {
            body.extend([CREATED, CREATED].map(u64::to_be_bytes).concat());
            body.extend(timescale.to_be_bytes());
            body.extend(length.to_be_bytes());
        }
        _ => {
            let narrow = [CREATED, CREATED, u64::from(timescale), length];
            body.extend(narrow.map(|value| (value as u32).to_be_bytes()).concat());
        }
    }
    iso_box(b"mvhd", &body)
}

fn movie_of(children: &[Vec<u8>]) -> Vec<u8> {
    let file_type = iso_box(b"ftyp", b"qt  \0\0\0\0qt  ");
    [file_type, iso_box(b"moov", &children.concat())].concat()
}

fn nikon_tags(records: &[(u32, &str)]) -> Vec<u8> {
    let records: Vec<u8> = (records.iter())
        .flat_map(|&(tag, text)| {
            let count = u16::try_from(text.len() + 1).unwrap();
            [
                &tag.to_be_bytes()[..],
                &2u16.to_be_bytes(),
                &count.to_be_bytes(),
                text.as_bytes(),
                &[0],
            ]
            .concat()
        })
        .collect();
    iso_box(b"udta", &iso_box(b"NCDT", &iso_box(b"NCTG", &records)))
}

fn read(bytes: &[u8]) -> MovieInfo {
    MovieInfo::from_reader(&mut Cursor::new(bytes)).unwrap()
}

#[test]
fn reads_the_length_and_time_from_either_movie_header() {
    for version in [0, 1] {
        let info = read(&movie_of(&[movie_header(version, 30_000, 2_265_000)]));

        assert_eq!(info.duration, Some(Duration::from_millis(75_500)));
        assert_eq!(info.utc_time, Some(time("2026-12-01T09:30:00")));
        assert_eq!(info.camera_time, None);
    }
}

#[test]
fn a_nikon_tag_gives_the_camera_and_its_own_clock() {
    let tags = nikon_tags(&[
        (0x0001, "NIKON CORPORATION"),
        (0x0002, "NIKON Z 6"),
        (0x0012, "2026:12:01 11:30:00"),
    ]);

    let info = read(&movie_of(&[movie_header(0, 1000, 4000), tags]));

    assert_eq!(info.camera.model.as_deref(), Some("NIKON Z 6"));
    assert_eq!(info.capture_time(), Some(time("2026-12-01T11:30:00")));
    assert_eq!(info.duration, Some(Duration::from_secs(4)));
}

#[test]
fn canon_tiff_blocks_give_the_camera_and_its_own_clock() {
    let blocks = [
        iso_box(b"CMT1", &camera_tiff(1)),
        iso_box(b"CMT2", &exif_tiff()),
    ];
    let canon = uuid_box(CANON_METADATA_UUID, &blocks.concat());

    let info = read(&movie_of(&[movie_header(0, 1000, 4000), canon]));

    assert_eq!(info.camera.model.as_deref(), Some("Canon EOS R6"));
    assert_eq!(info.capture_time(), Some(time("2026-10-03T18:13:16.420")));
}

const MAKERS_CLOCK: &str = "2026:12:01 11:30:00";

fn user_data(boxes: &[Vec<u8>]) -> Vec<u8> {
    iso_box(b"udta", &boxes.concat())
}

fn exif_jpeg(model: &'static str) -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let taken = vec![(tag::DATE_TIME_ORIGINAL, TagValue::Ascii(MAKERS_CLOCK))];
    let exif = writer.append_ifd(taken, 0);
    let camera = vec![
        (tag::MODEL, TagValue::Ascii(model)),
        (tag::EXIF_IFD, TagValue::IfdPointer(exif)),
    ];
    let main = writer.append_ifd(camera, 0);
    with_exif_segment(&solid_jpeg(8, 8), &writer.finish(main))
}

// A directory without a TIFF header, its offsets counted from its own start.
fn headerless_ifd() -> Vec<u8> {
    const MODEL_POSITION: u32 = 30;
    const EXIF_IFD_POSITION: u32 = 36;
    const TIME_POSITION: u32 = 54;
    let entry = |tag: u16, value_type: u16, count: u32, value: u32| {
        let head = [tag, value_type].map(u16::to_le_bytes).concat();
        [head, [count, value].map(u32::to_le_bytes).concat()].concat()
    };
    [
        &2u16.to_le_bytes()[..],
        &entry(tag::MODEL, 2, 6, MODEL_POSITION),
        &entry(tag::EXIF_IFD, 4, 1, EXIF_IFD_POSITION),
        &[0; 4],
        b"X100S\0",
        &1u16.to_le_bytes(),
        &entry(tag::DATE_TIME_ORIGINAL, 2, 20, TIME_POSITION),
        &[0; 4],
        MAKERS_CLOCK.as_bytes(),
        &[0],
    ]
    .concat()
}

fn sony_metadata() -> Vec<u8> {
    let xml = br#"<?xml version="1.0"?><NonRealTimeMeta>
        <CreationDate value="2026-12-01T11:30:00+02:00"/>
        <Device manufacturer="Sony" modelName="ILCE-7M3" serialNo="1"/></NonRealTimeMeta>"#;
    let xml_box = iso_box(b"xml ", &[&[0; 4][..], xml].concat());
    iso_box(b"meta", &[&[0; 4][..], &xml_box].concat())
}

#[test]
fn each_makers_boxes_give_the_camera_and_its_own_clock() {
    let header = movie_header(0, 1000, 4000);
    let canon_version = iso_box(b"CNCV", b"CanonAVC0010");
    let canon_thumbnail = iso_box(b"CNTH", &iso_box(b"CNDA", &exif_jpeg("Canon EOS 650D")));
    let canon_model = iso_box(b"CNMN", b"Canon EOS 550D\0\0\0");
    let fujifilm = iso_box(b"MVTG", &[vec![0; 16], headerless_ifd()].concat());
    let panasonic = iso_box(b"PANA", &[vec![0; 0x4080], exif_jpeg("DMC-GH4")].concat());
    let in_movie = |maker: &[Vec<u8>]| movie_of(&[header.clone(), user_data(maker)]);
    let cases = [
        (
            in_movie(&[canon_version.clone(), canon_thumbnail]),
            "Canon EOS 650D",
            "2026-12-01T11:30:00",
        ),
        // Canon writes the movie header's time on the camera's own clock.
        (
            in_movie(&[canon_version, canon_model]),
            "Canon EOS 550D",
            "2026-12-01T09:30:00",
        ),
        (in_movie(&[fujifilm]), "X100S", "2026-12-01T11:30:00"),
        (in_movie(&[panasonic]), "DMC-GH4", "2026-12-01T11:30:00"),
        (
            [movie_of(std::slice::from_ref(&header)), sony_metadata()].concat(),
            "ILCE-7M3",
            "2026-12-01T11:30:00",
        ),
    ];

    for (bytes, model, clock) in cases {
        let info = read(&bytes);

        assert_eq!(info.camera.model.as_deref(), Some(model));
        assert_eq!(info.capture_time(), Some(time(clock)), "{model}");
    }
}

#[test]
fn a_damaged_or_foreign_file_gives_the_facts_that_can_still_be_read() {
    let header = movie_header(0, 1000, 4000);
    let whole = movie_of(std::slice::from_ref(&header));
    let unfinished_tag = [&[0, 0, 0, 2, 0, 2, 0xFF, 0xFF][..], b"Z 6"].concat();
    let overlong_tag = iso_box(
        b"udta",
        &iso_box(b"NCDT", &iso_box(b"NCTG", &unfinished_tag)),
    );
    let short_maker_boxes = user_data(&[
        iso_box(b"PANA", &[0; 40]),
        iso_box(b"MVTG", &[0; 17]),
        iso_box(b"CNTH", &[0; 3]),
    ]);
    let cases: [(&str, Vec<u8>, Option<u64>); 7] = [
        (
            "makers' boxes too short",
            movie_of(&[header.clone(), short_maker_boxes]),
            Some(4),
        ),
        ("empty", Vec::new(), None),
        ("an AVI", b"RIFF\x10\0\0\0AVI LIST\0\0\0\0".to_vec(), None),
        ("cut short", whole[..whole.len() - 4].to_vec(), None),
        (
            "a header too short",
            movie_of(&[iso_box(b"mvhd", &[0; 6])]),
            None,
        ),
        (
            "a tag past its box",
            movie_of(&[header, overlong_tag]),
            Some(4),
        ),
        ("no timescale", movie_of(&[movie_header(0, 0, 4000)]), None),
    ];

    for (what, bytes, seconds) in cases {
        let info = read(&bytes);

        assert_eq!(info.duration, seconds.map(Duration::from_secs), "{what}");
        assert_eq!(info.camera.model, None, "{what}");
    }
}

// A file far too large to hold in memory: `filler` repeats wherever no part was placed.
struct VastFile {
    byte_length: u64,
    filler: [u8; 8],
    parts: Vec<(u64, Vec<u8>)>,
    position: u64,
    bytes_read: u64,
}

impl VastFile {
    fn byte_at(&self, offset: u64) -> u8 {
        (self.parts.iter())
            .find_map(|(start, bytes)| {
                let within = usize::try_from(offset.checked_sub(*start)?).ok()?;
                bytes.get(within).copied()
            })
            .unwrap_or(self.filler[(offset % 8) as usize])
    }
}

impl Read for VastFile {
    fn read(&mut self, destination: &mut [u8]) -> std::io::Result<usize> {
        let length = (self.byte_length - self.position).min(destination.len() as u64);
        for byte in &mut destination[..length as usize] {
            *byte = self.byte_at(self.position);
            self.position += 1;
        }
        self.bytes_read += length;
        Ok(length as usize)
    }
}

impl Seek for VastFile {
    fn seek(&mut self, target: SeekFrom) -> std::io::Result<u64> {
        self.position = match target {
            SeekFrom::Start(offset) => offset,
            SeekFrom::End(back) => self.byte_length.saturating_add_signed(back),
            SeekFrom::Current(step) => self.position.saturating_add_signed(step),
        };
        Ok(self.position)
    }
}

const HUNDRED_GIGABYTES: u64 = 100_000_000_000;
const A_FEW_READS: u64 = 64 * 1024;

#[test]
fn a_movie_of_a_hundred_gigabytes_is_read_without_its_media() {
    let media_header = [
        &1u32.to_be_bytes()[..],
        b"mdat",
        &HUNDRED_GIGABYTES.to_be_bytes(),
    ]
    .concat();
    let movie = iso_box(b"moov", &movie_header(0, 1000, 4000));
    let mut file = VastFile {
        byte_length: HUNDRED_GIGABYTES + movie.len() as u64,
        filler: [0; 8],
        parts: vec![(0, media_header), (HUNDRED_GIGABYTES, movie)],
        position: 0,
        bytes_read: 0,
    };

    let info = MovieInfo::from_reader(&mut file).unwrap();

    assert_eq!(info.duration, Some(Duration::from_secs(4)));
    assert!(file.bytes_read < A_FEW_READS, "{}", file.bytes_read);
}

#[test]
fn a_file_of_nothing_but_empty_boxes_is_not_walked_to_its_end() {
    let mut file = VastFile {
        byte_length: HUNDRED_GIGABYTES,
        filler: *b"\0\0\0\x08free",
        parts: Vec::new(),
        position: 0,
        bytes_read: 0,
    };

    let info = MovieInfo::from_reader(&mut file).unwrap();

    assert_eq!(info, MovieInfo::default());
    assert!(file.bytes_read < A_FEW_READS, "{}", file.bytes_read);
}

const BLACK: [u8; 4] = [0, 0, 0, 255];
const GREY: [u8; 4] = [128, 128, 128, 255];

fn jpeg_of(width: u32, height: u32, row_colour: impl Fn(u32) -> [u8; 4]) -> Vec<u8> {
    let pixels = (0..height)
        .flat_map(|row| std::iter::repeat_n(row_colour(row), width as usize))
        .flatten()
        .collect();
    let image = RgbaImage {
        width,
        height,
        pixels,
    };
    encode_jpeg(&image, 95).unwrap()
}

fn grey_jpeg(width: u32, height: u32) -> Vec<u8> {
    jpeg_of(width, height, |_| GREY)
}

fn track(handler: &[u8; 4], matrix_turn: [i32; 4], (width, height): (u32, u32)) -> Vec<u8> {
    let [a, b, c, d] = matrix_turn.map(|quarter| quarter << 16);
    let matrix = [a, b, 0, c, d, 0, 0, 0, 1 << 30];
    let mut header = vec![0; 40];
    header.extend(matrix.map(i32::to_be_bytes).concat());
    header.extend([width << 16, height << 16].map(u32::to_be_bytes).concat());
    let handler = iso_box(b"hdlr", &[&[0; 8][..], handler, &[0; 13]].concat());
    let children = [iso_box(b"tkhd", &header), iso_box(b"mdia", &handler)];
    iso_box(b"trak", &children.concat())
}

fn nikon_pictures(boxes: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let boxes: Vec<u8> = (boxes.iter())
        .flat_map(|(name, bytes)| iso_box(name, bytes))
        .collect();
    user_data(&[iso_box(b"NCDT", &boxes)])
}

fn sizes_of(info: &MovieInfo) -> Vec<(u32, u32)> {
    (info.pictures.iter())
        .map(|picture| (picture.width, picture.height))
        .collect()
}

#[test]
fn each_makers_boxes_give_their_pictures_smallest_first() {
    let nikon = nikon_pictures(&[
        (b"NCTH", grey_jpeg(16, 12)),
        (b"NCVW", grey_jpeg(192, 108)),
        (b"NCM1", grey_jpeg(64, 36)),
    ]);
    let canon = user_data(&[iso_box(b"CNTH", &iso_box(b"CNDA", &grey_jpeg(16, 12)))]);
    let canon_thumbnail = grey_jpeg(16, 12);
    let thumbnail_header = [
        &[0; 8][..],
        &u32::try_from(canon_thumbnail.len()).unwrap().to_be_bytes(),
        &[0; 4],
    ]
    .concat();
    let canon_metadata = uuid_box(
        CANON_METADATA_UUID,
        &iso_box(b"THMB", &[thumbnail_header, canon_thumbnail].concat()),
    );
    let fujifilm = {
        const JPEG_POSITION: u32 = 30;
        let jpeg = grey_jpeg(16, 12);
        let entry = |tag: u16, value: u32| {
            let head = [tag, 4].map(u16::to_le_bytes).concat();
            [head, [1, value].map(u32::to_le_bytes).concat()].concat()
        };
        let directory = [
            &2u16.to_le_bytes()[..],
            &entry(0x0201, JPEG_POSITION),
            &entry(0x0202, u32::try_from(jpeg.len()).unwrap()),
            &[0; 4],
            &jpeg,
        ]
        .concat();
        user_data(&[iso_box(b"MVTG", &[vec![0; 16], directory].concat())])
    };
    let panasonic = user_data(&[iso_box(
        b"PANA",
        &[vec![0; 0x5c], grey_jpeg(48, 24), vec![0; 100]].concat(),
    )]);
    let cases = [
        ("Nikon", nikon, vec![(16, 12), (64, 36), (192, 108)]),
        ("Canon", canon, vec![(16, 12)]),
        ("Canon, as in its raws", canon_metadata, vec![(16, 12)]),
        ("Fujifilm", fujifilm, vec![(16, 12)]),
        ("Panasonic", panasonic, vec![(48, 24)]),
    ];

    for (maker, boxes, expected) in cases {
        let info = read(&movie_of(&[movie_header(0, 1000, 4000), boxes]));

        assert_eq!(sizes_of(&info), expected, "{maker}");
    }
}

#[test]
fn a_box_that_holds_no_jpeg_or_too_large_a_one_is_left_out() {
    let oversized = [grey_jpeg(64, 36), vec![0; 8 << 20]].concat();
    let mut overlong = iso_box(b"NCM1", &grey_jpeg(64, 36));
    overlong[..4].copy_from_slice(&u32::MAX.to_be_bytes());
    let boxes = [
        iso_box(b"NCTH", b"not a picture"),
        iso_box(b"NCVW", &oversized),
        overlong,
    ];
    let damaged = iso_box(b"NCDT", &boxes.concat());
    let whole = iso_box(b"CNTH", &iso_box(b"CNDA", &grey_jpeg(16, 12)));
    let boxes = user_data(&[damaged, whole]);

    let info = read(&movie_of(&[movie_header(0, 1000, 4000), boxes]));

    assert_eq!(info.duration, Some(Duration::from_secs(4)));
    assert_eq!(sizes_of(&info), [(16, 12)]);
}

#[test]
fn the_video_track_gives_the_frames_size_and_their_turn() {
    let sound = track(b"soun", [1, 0, 0, 1], (0, 0));
    let cases = [
        ([1, 0, 0, 1], Orientation::Normal),
        ([0, 1, -1, 0], Orientation::Rotate90),
        ([-1, 0, 0, -1], Orientation::Rotate180),
        ([0, -1, 1, 0], Orientation::Rotate270),
        ([-1, 0, 0, 1], Orientation::Normal),
    ];

    for (matrix_turn, rotation) in cases {
        let video = track(b"vide", matrix_turn, (1920, 1080));

        let info = read(&movie_of(&[sound.clone(), video]));

        assert_eq!(info.rotation, rotation, "{matrix_turn:?}");
        assert_eq!(info.frame_size, Some((1920, 1080)));
    }
}

#[test]
fn a_picture_loses_the_bars_around_the_frames_shape_and_stands_as_they_do() {
    // A 16:9 frame inside 4:3 has 6 rows of black above and below it at this size.
    let barred = jpeg_of(64, 48, |row| match (6..42).contains(&row) {
        true => GREY,
        false => BLACK,
    });
    let portrait = track(b"vide", [0, 1, -1, 0], (1920, 1080));
    let boxes = nikon_pictures(&[(b"NCVW", barred.clone())]);
    let info = read(&movie_of(&[portrait, boxes]));

    let shown = info.upright_picture(&barred, None).unwrap();

    assert_eq!((shown.width, shown.height), (36, 64));
    assert_eq!(info.upright_size(&info.pictures[0]), (36, 64));
    let darkest = shown
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[0])
        .min();
    assert!(darkest > Some(100), "{darkest:?}");
}

#[test]
fn a_picture_stored_upright_beside_frames_on_their_side_is_cut_and_not_turned() {
    let upright = jpeg_of(48, 64, |row| if row < 32 { GREY } else { BLACK });
    let portrait = track(b"vide", [0, 1, -1, 0], (1920, 1080));
    let boxes = nikon_pictures(&[(b"NCVW", upright.clone())]);
    let info = read(&movie_of(&[portrait, boxes]));

    let shown = info.upright_picture(&upright, None).unwrap();

    assert_eq!((shown.width, shown.height), (36, 64));
    assert_eq!(info.upright_size(&info.pictures[0]), (36, 64));
    let red_at = |row: u32| shown.pixels[(row * shown.width * 4) as usize];
    assert!(red_at(0) > 100 && red_at(63) < 30);
}

#[test]
fn a_picture_within_a_hundredth_of_the_frames_shape_is_not_cut() {
    let whole = grey_jpeg(161, 90);
    let landscape = track(b"vide", [1, 0, 0, 1], (1920, 1080));
    let info = read(&movie_of(&[landscape]));

    let shown = info.upright_picture(&whole, None).unwrap();

    assert_eq!((shown.width, shown.height), (161, 90));
}

#[test]
fn the_smallest_picture_covering_the_asked_edge_is_chosen_else_the_largest() {
    let boxes = nikon_pictures(&[(b"NCTH", grey_jpeg(16, 12)), (b"NCVW", grey_jpeg(192, 108))]);
    let info = read(&movie_of(&[boxes]));
    let chosen = |long_edge| info.picture_for(long_edge).map(|picture| picture.width);

    assert_eq!(
        [chosen(16), chosen(17), chosen(4000)],
        [Some(16), Some(192), Some(192)]
    );
}
