//! Synthetic NEFs: the same structure as the real thing, small, and in layouts we have no
//! sample files for (big endian, chained SubIFDs, damage).

use std::io::Cursor;
use std::path::PathBuf;

use cull_core::{ImageId, Rating};

use super::*;
use crate::encode_jpeg;
use crate::tiff::ByteOrder::{self, Big, Little};

enum Val {
    Short(Vec<u16>),
    Long(Vec<u32>),
    Ascii(&'static str),
    Bytes(Vec<u8>),
}

struct Writer {
    order: ByteOrder,
    buf: Vec<u8>,
}

impl Writer {
    fn new(order: ByteOrder) -> Self {
        let mut w = Self {
            order,
            buf: Vec::new(),
        };
        w.buf.extend_from_slice(match order {
            Little => b"II",
            Big => b"MM",
        });
        let magic = w.u16(42);
        w.buf.extend_from_slice(&magic);
        w.buf.extend_from_slice(&[0; 4]);
        w
    }

    fn u16(&self, v: u16) -> [u8; 2] {
        match self.order {
            Little => v.to_le_bytes(),
            Big => v.to_be_bytes(),
        }
    }

    fn u32(&self, v: u32) -> [u8; 4] {
        match self.order {
            Little => v.to_le_bytes(),
            Big => v.to_be_bytes(),
        }
    }

    fn blob(&mut self, data: &[u8]) -> u32 {
        let at = self.buf.len() as u32;
        self.buf.extend_from_slice(data);
        at
    }

    fn ifd(&mut self, mut entries: Vec<(u16, Val)>, next: u32) -> u32 {
        entries.sort_by_key(|e| e.0);
        let mut raw = Vec::new();
        for (tag, val) in &entries {
            let (kind, count, data): (u16, usize, Vec<u8>) = match val {
                Val::Short(v) => (3, v.len(), v.iter().flat_map(|&x| self.u16(x)).collect()),
                Val::Long(v) => (4, v.len(), v.iter().flat_map(|&x| self.u32(x)).collect()),
                Val::Ascii(s) => (2, s.len() + 1, [s.as_bytes(), &[0]].concat()),
                Val::Bytes(b) => (7, b.len(), b.clone()),
            };
            let value = if data.len() <= 4 {
                let mut v = [0; 4];
                v[..data.len()].copy_from_slice(&data);
                v
            } else {
                let at = self.blob(&data);
                self.u32(at)
            };
            raw.extend_from_slice(&self.u16(*tag));
            raw.extend_from_slice(&self.u16(kind));
            raw.extend_from_slice(&self.u32(count as u32));
            raw.extend_from_slice(&value);
        }
        let head = self.u16(entries.len() as u16);
        let at = self.blob(&head);
        self.buf.extend_from_slice(&raw);
        let next = self.u32(next);
        self.buf.extend_from_slice(&next);
        at
    }

    fn finish(mut self, ifd0: u32) -> Vec<u8> {
        let first = self.u32(ifd0);
        self.buf[4..8].copy_from_slice(&first);
        self.buf
    }
}

fn jpeg(width: u32, height: u32) -> Vec<u8> {
    let img = RgbaImage {
        width,
        height,
        pixels: [90, 120, 150, 255].repeat((width * height) as usize),
    };
    encode_jpeg(&img, 90).unwrap()
}

fn jpeg_entries(offset: u32, data: &[u8]) -> Vec<(u16, Val)> {
    vec![
        (tag::JPEG_OFFSET, Val::Long(vec![offset])),
        (tag::JPEG_LENGTH, Val::Long(vec![data.len() as u32])),
    ]
}

struct Fixture {
    outer: ByteOrder,
    maker: ByteOrder,
    orientation: u16,
    exif_serial: Option<&'static str>,
    date: &'static str,
    subsec: &'static str,
    /// Bytes of "sensor data" between the header and the full-size JPEG.
    raw_len: usize,
}

impl Default for Fixture {
    fn default() -> Self {
        Self {
            outer: Little,
            maker: Little,
            orientation: 1,
            exif_serial: Some("2001234"),
            date: "2026:10:03 18:13:16",
            subsec: "31",
            raw_len: 0,
        }
    }
}

const FULL: (u32, u32) = (1200, 800);
const MID: (u32, u32) = (640, 424);
const SMALL: (u32, u32) = (320, 212);

impl Fixture {
    fn maker_note(&self) -> Vec<u8> {
        let mut w = Writer::new(self.maker);
        let small = jpeg(SMALL.0, SMALL.1);
        let at = w.blob(&small);
        let preview = w.ifd(jpeg_entries(at, &small), 0);
        let ifd = w.ifd(
            vec![
                (tag::NIKON_SERIAL, Val::Ascii("NO= 3009999")),
                (tag::NIKON_PREVIEW_IFD, Val::Long(vec![preview])),
            ],
            0,
        );
        let mut note = b"Nikon\0\x02\x10\0\0".to_vec();
        note.extend(w.finish(ifd));
        note
    }

    fn build(&self) -> Vec<u8> {
        let mut w = Writer::new(self.outer);

        let mut exif = vec![
            (tag::DATE_TIME_ORIGINAL, Val::Ascii(self.date)),
            (tag::SUBSEC_TIME_ORIGINAL, Val::Ascii(self.subsec)),
            (tag::MAKER_NOTE, Val::Bytes(self.maker_note())),
        ];
        if let Some(serial) = self.exif_serial {
            exif.push((tag::BODY_SERIAL, Val::Ascii(serial)));
        }
        let exif = w.ifd(exif, 0);

        let thumb = w.blob(&[7; 16 * 12 * 3]);
        let mid = jpeg(MID.0, MID.1);
        let mid_at = w.blob(&mid);
        let mid_ifd = w.ifd(jpeg_entries(mid_at, &mid), 0);
        w.blob(&vec![0x55; self.raw_len]);
        let full = jpeg(FULL.0, FULL.1);
        let full_at = w.blob(&full);
        let full_ifd = w.ifd(jpeg_entries(full_at, &full), 0);

        let ifd0 = w.ifd(
            vec![
                (tag::MODEL, Val::Ascii("NIKON D750")),
                (tag::ORIENTATION, Val::Short(vec![self.orientation])),
                (tag::IMAGE_WIDTH, Val::Long(vec![16])),
                (tag::IMAGE_HEIGHT, Val::Long(vec![12])),
                (tag::BITS_PER_SAMPLE, Val::Short(vec![8, 8, 8])),
                (tag::COMPRESSION, Val::Short(vec![1])),
                (tag::PHOTOMETRIC, Val::Short(vec![2])),
                (tag::SAMPLES_PER_PIXEL, Val::Short(vec![3])),
                (tag::STRIP_OFFSETS, Val::Long(vec![thumb])),
                (tag::STRIP_BYTE_COUNTS, Val::Long(vec![16 * 12 * 3])),
                (tag::SUB_IFDS, Val::Long(vec![full_ifd, mid_ifd])),
                (tag::EXIF_IFD, Val::Long(vec![exif])),
            ],
            0,
        );
        w.finish(ifd0)
    }
}

fn capture(h: u32, m: u32, s: u32, milli: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(2026, 10, 3)
        .unwrap()
        .and_hms_milli_opt(h, m, s, milli)
        .unwrap()
}

fn sizes(info: &NefInfo) -> Vec<(PreviewKind, u32, u32)> {
    info.previews
        .iter()
        .map(|p| (p.kind, p.width, p.height))
        .collect()
}

#[test]
fn reads_every_combination_of_byte_orders() {
    for outer in [Little, Big] {
        for maker in [Little, Big] {
            let data = Fixture {
                outer,
                maker,
                orientation: 8,
                ..Default::default()
            }
            .build();
            let info = NefInfo::from_bytes(&data).unwrap();
            assert_eq!(info.capture_time, Some(capture(18, 13, 16, 310)));
            assert_eq!(info.camera.model.as_deref(), Some("NIKON D750"));
            assert_eq!(info.camera.serial.as_deref(), Some("2001234"));
            assert_eq!(info.orientation, Orientation::Rotate270);
            assert_eq!(
                sizes(&info),
                [
                    (PreviewKind::Ifd, 16, 12),
                    (PreviewKind::MakerNote, 320, 212),
                    (PreviewKind::SubIfd, 640, 424),
                    (PreviewKind::SubIfd, 1200, 800),
                ],
                "{outer:?}/{maker:?}"
            );
            for p in &info.previews[1..] {
                assert_eq!(p.slice(&data).unwrap(), jpeg(p.width, p.height));
            }
            let from_file = NefInfo::from_reader(&mut Cursor::new(&data)).unwrap();
            assert_eq!(from_file, info);
        }
    }
}

#[test]
fn picks_the_smallest_preview_that_is_big_enough() {
    let info = NefInfo::from_bytes(&Fixture::default().build()).unwrap();
    let width = |edge| info.preview_for(edge).unwrap().width;
    assert_eq!(width(100), 320);
    assert_eq!(width(320), 320);
    assert_eq!(width(321), 640);
    assert_eq!(width(2048), 1200, "nothing big enough: take the largest");
    assert_eq!(info.full_jpeg().unwrap().width, 1200);
}

#[test]
fn falls_back_to_the_uncompressed_thumbnail() {
    let mut info = NefInfo::from_bytes(&Fixture::default().build()).unwrap();
    info.previews.retain(|p| p.format == PreviewFormat::Rgb8);
    let data = Fixture::default().build();
    assert!(info.full_jpeg().is_none());
    let img = render_from_bytes(&info, &data, 8).unwrap();
    assert_eq!((img.width, img.height), (8, 6));
    assert_eq!(img.pixels[..4], [7, 7, 7, 255]);
}

#[test]
fn renders_upright_from_bytes_and_from_a_file() {
    let data = Fixture {
        orientation: 6,
        ..Default::default()
    }
    .build();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("DSC_0001.NEF");
    std::fs::write(&path, &data).unwrap();

    let info = NefInfo::from_bytes(&data).unwrap();
    let from_bytes = render_from_bytes(&info, &data, 320).unwrap();
    assert_eq!((from_bytes.width, from_bytes.height), (212, 320));
    let from_file = NefFile::open(&path).unwrap().render(320).unwrap();
    assert_eq!(from_file, from_bytes);
}

#[test]
fn a_damaged_preview_falls_back_to_another() {
    let mut data = Fixture::default().build();
    let info = NefInfo::from_bytes(&data).unwrap();
    let small = *info.preview_for(320).unwrap();
    data[small.offset as usize..(small.offset + small.len) as usize].fill(0);
    let img = render_from_bytes(&info, &data, 320).unwrap();
    assert_eq!(img.width, 320);
}

#[test]
fn serial_falls_back_to_the_maker_note() {
    let data = Fixture {
        exif_serial: None,
        ..Default::default()
    }
    .build();
    let info = NefInfo::from_bytes(&data).unwrap();
    assert_eq!(info.camera.serial.as_deref(), Some("NO= 3009999"));
}

#[test]
fn capture_time_precision_and_unset_clocks() {
    let parse = parse_capture_time;
    let date = "2026:10:03 18:13:16";
    assert_eq!(parse(date, None), Some(capture(18, 13, 16, 0)));
    assert_eq!(parse(date, Some("")), Some(capture(18, 13, 16, 0)));
    assert_eq!(parse(date, Some("05")), Some(capture(18, 13, 16, 50)));
    assert_eq!(parse(date, Some("7 ")), Some(capture(18, 13, 16, 700)));
    assert_eq!(parse("    :  :     :  :  ", Some("31")), None);
    assert_eq!(parse("0000:00:00 00:00:00", None), None);
    assert_eq!(parse("", None), None);
}

#[test]
fn follows_chained_and_nested_sub_ifds_and_survives_loops() {
    for order in [Little, Big] {
        let mut w = Writer::new(order);
        let (a, b, c) = (jpeg(64, 48), jpeg(96, 64), jpeg(128, 80));
        let (a_at, b_at, c_at) = (w.blob(&a), w.blob(&b), w.blob(&c));
        // c is nested inside b, which is chained after a.
        let c_ifd = w.ifd(jpeg_entries(c_at, &c), 0);
        let mut b_entries = jpeg_entries(b_at, &b);
        b_entries.push((tag::SUB_IFDS, Val::Long(vec![c_ifd])));
        let b_ifd = w.ifd(b_entries, 0);
        let a_ifd = w.ifd(jpeg_entries(a_at, &a), b_ifd);
        // IFD0's next pointer leads back to itself: a loop that must not hang the walk.
        let ifd0 = w.ifd(vec![(tag::SUB_IFDS, Val::Long(vec![a_ifd]))], 0);
        let next_at = ifd0 as usize + 2 + 12;
        let back = w.u32(ifd0);
        w.buf[next_at..next_at + 4].copy_from_slice(&back);
        let info = NefInfo::from_bytes(&w.finish(ifd0)).unwrap();
        let widths: Vec<u32> = info.previews.iter().map(|p| p.width).collect();
        assert_eq!(widths, [64, 96, 128]);
    }
}

#[test]
fn reading_from_a_file_skips_the_bulk() {
    struct Counting(Cursor<Vec<u8>>, usize);
    impl Read for Counting {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.0.read(buf)?;
            self.1 += n;
            Ok(n)
        }
    }
    impl Seek for Counting {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(to)
        }
    }

    let data = Fixture {
        raw_len: 4_000_000,
        ..Default::default()
    }
    .build();
    let mut reader = Counting(Cursor::new(data), 0);
    let info = NefInfo::from_reader(&mut reader).unwrap();
    let small = info.preview_for(320).unwrap();
    small.read(&mut reader).unwrap();
    assert!(reader.1 < 128 * 1024, "read {} bytes", reader.1);
}

#[test]
fn io_errors_are_not_mistaken_for_missing_data() {
    struct Failing(Cursor<Vec<u8>>);
    impl Read for Failing {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            // The first page reads fine, then the card drops out.
            if self.0.position() > 0 {
                return Err(std::io::Error::other("card removed"));
            }
            self.0.read(buf)
        }
    }
    impl Seek for Failing {
        fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
            self.0.seek(to)
        }
    }

    let data = Fixture {
        raw_len: 100_000,
        ..Default::default()
    }
    .build();
    let result = NefInfo::from_reader(&mut Failing(Cursor::new(data)));
    assert!(matches!(result, Err(Error::Io(_))), "{result:?}");
}

#[test]
fn rejects_other_files() {
    for data in [
        &b""[..],
        b"II",
        b"\xFF\xD8\xFF\xE0 a jpeg",
        b"II\x2b\0\x08\0\0\0",
    ] {
        assert!(matches!(NefInfo::from_bytes(data), Err(Error::NotTiff)));
    }
}

/// Half-copied and bit-rotten files must produce errors, never panics.
#[test]
fn truncated_and_corrupted_input_never_panics() {
    let good = Fixture {
        orientation: 6,
        ..Default::default()
    }
    .build();
    let exercise = |data: &[u8]| {
        if let Ok(info) = NefInfo::from_bytes(data) {
            assert!(info.previews.iter().all(|p| p.slice(data).is_ok()));
            let _ = render_from_bytes(&info, data, 64);
        }
        let _ = NefInfo::from_reader(&mut Cursor::new(data));
    };
    for len in (0..good.len()).step_by(61) {
        exercise(&good[..len]);
    }
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut random = |below: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % below as u64) as usize
    };
    for _ in 0..600 {
        let mut bad = good.clone();
        for _ in 0..8 {
            let at = random(bad.len());
            bad[at] = random(256) as u8;
        }
        exercise(&bad);
    }
}

#[test]
fn fills_the_record() {
    let info = NefInfo::from_bytes(&Fixture::default().build()).unwrap();
    let mut record = ImageRecord {
        id: ImageId(1),
        path: PathBuf::from("DSC_0001.NEF"),
        companion: None,
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Rotate90,
        file_size: 5,
        tagged: true,
        rating: Rating(3),
        label: None,
    };
    info.apply_to(&mut record);
    assert_eq!(record.capture_time, info.capture_time);
    assert_eq!(record.camera, info.camera);
    assert_eq!(record.orientation, Orientation::Normal);
    assert!(record.tagged && record.rating == Rating(3));
}
