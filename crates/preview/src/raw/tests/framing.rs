use super::canon_cr3::SyntheticCr3;
use super::*;

const CANON_ASPECT_INFO: u16 = 0x009A;

fn framing(left: f32, top: f32, right: f32, bottom: f32) -> Option<Framing> {
    Some(Framing {
        left,
        top,
        right,
        bottom,
    })
}

// The CR3's own pictures are 3:2.
fn canon_framing([width, height, left, top]: [u32; 4]) -> Option<Framing> {
    let mut writer = TiffWriter::new(Little);
    let aspect_info = TagValue::Long(vec![0, width, height, left, top]);
    let ifd = writer.append_ifd(vec![(CANON_ASPECT_INFO, aspect_info)], 0);
    let cr3 = SyntheticCr3::with_maker_note(writer.finish(ifd)).build();
    framing_that_the_capture_header_expects(&cr3)
}

fn dng_framing(top_left_bottom_right: [(u32, u32); 4]) -> Option<Framing> {
    let mut writer = TiffWriter::new(Little);
    let raw_ifd = writer.append_ifd(
        vec![
            (tag::NEW_SUBFILE_TYPE, TagValue::Long(vec![0])),
            (
                tag::DEFAULT_USER_CROP,
                TagValue::Rational(top_left_bottom_right.to_vec()),
            ),
        ],
        0,
    );
    let main_ifd = writer.append_ifd(
        vec![
            (tag::NEW_SUBFILE_TYPE, TagValue::Long(vec![1])),
            (tag::DNG_VERSION, TagValue::Long(vec![0x0104])),
            (tag::SUB_IFDS, TagValue::Long(vec![raw_ifd])),
        ],
        0,
    );
    framing_that_the_capture_header_expects(&writer.finish(main_ifd))
}

fn framing_that_the_capture_header_expects(raw: &[u8]) -> Option<Framing> {
    let framing = RawInfo::from_bytes(raw).unwrap().framing;
    let header = CaptureHeader::from_reader(&mut Cursor::new(raw)).unwrap();
    assert!(header.may_be_framed || framing.is_none());
    framing
}

#[test]
fn a_canon_set_to_another_shape_frames_part_of_the_picture() {
    let cases = [
        (
            "1:1",
            [4000, 4000, 1000, 0],
            framing(1.0 / 6.0, 0.0, 5.0 / 6.0, 1.0),
        ),
        (
            "16:9",
            [6000, 3368, 0, 316],
            framing(0.0, 0.079, 1.0, 0.921),
        ),
        (
            "a reduced-size raw",
            [2640, 2640, 660, 0],
            framing(1.0 / 6.0, 0.0, 5.0 / 6.0, 1.0),
        ),
    ];

    for (name, aspect_info, expected) in cases {
        assert_eq!(canon_framing(aspect_info), expected, "{name}");
    }
}

#[test]
fn a_canon_framing_that_is_the_whole_picture_or_impossible_is_none() {
    let cases = [
        ("3:2", [6000, 4000, 0, 0]),
        ("a reduced-size raw at 3:2", [3960, 2640, 0, 0]),
        ("another shape than the preview", [4000, 4000, 0, 0]),
        ("empty", [0, 4000, 3000, 0]),
        ("too large to add up", [4000, 4000, u32::MAX, 0]),
    ];

    for (name, aspect_info) in cases {
        assert_eq!(canon_framing(aspect_info), None, "{name}");
    }
}

#[test]
fn a_dngs_default_user_crop_is_read_as_top_left_bottom_right() {
    let edges = [(1, 8), (1, 4), (3, 4), (7, 8)];

    assert_eq!(dng_framing(edges), framing(0.25, 0.125, 0.875, 0.75));
}

#[test]
fn a_dng_user_crop_that_is_the_whole_picture_or_impossible_is_none() {
    let cases = [
        ("the default", [(0, 1), (0, 1), (1, 1), (1, 1)]),
        ("outside the picture", [(0, 1), (0, 1), (3, 2), (1, 1)]),
        ("empty", [(1, 2), (0, 1), (1, 2), (1, 1)]),
        ("turned around", [(3, 4), (0, 1), (1, 4), (1, 1)]),
        ("not a number", [(0, 0), (0, 1), (1, 1), (1, 2)]),
    ];

    for (name, edges) in cases {
        assert_eq!(dng_framing(edges), None, "{name}");
    }
}
