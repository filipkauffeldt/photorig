mod writers;

use std::io::Cursor;

use photorig_core::Orientation;
use writers::{Compression, Pieces, PngFile, PsdFile, TiffFile};

use super::{Picture, decode_picture, read_picture_header, unpack_packbits_row};
use crate::{Error, Result};

const WIDTH: u32 = 11;
const HEIGHT: u32 = 7;

fn decode(bytes: &[u8], long_edge: Option<u32>) -> Result<Picture> {
    decode_picture(Cursor::new(bytes), long_edge)
}

// A value that differs along both axes and between channels.
fn pattern(x: u32, y: u32, channel: u32) -> u8 {
    ((x * 23 + y * 31 + channel * 80) % 256) as u8
}

fn pattern_pixels(channels: u32) -> Vec<u8> {
    (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let color = |channel: u32| pattern(x, y, channel.min(channels - 1));
            [color(0), color(1), color(2), 255]
        })
        .collect()
}

#[test]
fn unpacks_the_packbits_example_of_apple_technical_note_1023() {
    let packed = [
        0xFE, 0xAA, 0x02, 0x80, 0x00, 0x2A, 0xFD, 0xAA, 0x03, 0x80, 0x00, 0x2A, 0x22, 0xF7, 0xAA,
    ];
    let mut row = [0; 24];

    unpack_packbits_row(&mut packed.as_slice(), &mut row).unwrap();

    let mut expected = vec![0xAA; 3];
    expected.extend([0x80, 0x00, 0x2A]);
    expected.extend([0xAA; 4]);
    expected.extend([0x80, 0x00, 0x2A, 0x22]);
    expected.extend([0xAA; 10]);
    assert_eq!(row.to_vec(), expected);
}

#[test]
fn reads_every_row_of_a_flat_lzw_picture_with_a_saved_selection() {
    // Long runs make LZW strings far longer than a row.
    let flat = TiffFile {
        samples: 4,
        extra_samples: Some(0),
        compression: Compression::Lzw,
        pieces: Pieces::Strips { rows: 600 },
        value: Box::new(|_, _, _| 7),
        ..TiffFile::rgb(5, 600)
    };

    let picture = decode(&flat.bytes(), None).unwrap();

    assert_eq!(picture.pixels.pixels, [7, 7, 7, 255].repeat(5 * 600));
}

#[test]
fn reads_the_pixels_of_every_kind_of_file() {
    let rgb_tiff = TiffFile::rgb(WIDTH, HEIGHT);
    let gray_tiff = TiffFile::gray(WIDTH, HEIGHT);
    let tiles = Pieces::Tiles {
        width: 16,
        height: 16,
    };
    let small_tiles = Pieces::Tiles {
        width: 4,
        height: 2,
    };
    let rgb_files = [
        ("TIFF strips", rgb_tiff.clone().bytes()),
        (
            "TIFF one tile, big-endian 16 bit",
            TiffFile {
                bits: 16,
                big_endian: true,
                pieces: tiles,
                ..rgb_tiff.clone()
            }
            .bytes(),
        ),
        (
            "TIFF tiles in separate planes, 16 bit",
            TiffFile {
                bits: 16,
                separate_planes: true,
                pieces: small_tiles,
                ..rgb_tiff.clone()
            }
            .bytes(),
        ),
        (
            "TIFF PackBits, one strip",
            TiffFile {
                compression: Compression::PackBits,
                pieces: Pieces::Strips { rows: HEIGHT },
                ..rgb_tiff.clone()
            }
            .bytes(),
        ),
        (
            "TIFF LZW with a predictor",
            TiffFile {
                compression: Compression::Lzw,
                predictor: true,
                ..rgb_tiff.clone()
            }
            .bytes(),
        ),
        (
            "TIFF Deflate tiles, 16 bit",
            TiffFile {
                bits: 16,
                compression: Compression::Deflate,
                predictor: true,
                pieces: small_tiles,
                ..rgb_tiff.clone()
            }
            .bytes(),
        ),
        ("PNG", PngFile::rgb(WIDTH, HEIGHT).bytes()),
        (
            "PNG 16 bit, interlaced",
            PngFile {
                bits: 16,
                interlaced: true,
                ..PngFile::rgb(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
        ("PNG palette", PngFile::palette(WIDTH, HEIGHT).bytes()),
        ("PSD raw", PsdFile::rgb(WIDTH, HEIGHT).bytes()),
        (
            "PSD RLE 16 bit with a saved selection",
            PsdFile {
                bits: 16,
                packed: true,
                channels: 4,
                ..PsdFile::rgb(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
        (
            "PSB RLE",
            PsdFile {
                large: true,
                packed: true,
                ..PsdFile::rgb(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
    ];
    let gray_files = [
        ("grey TIFF", gray_tiff.clone().bytes()),
        (
            "grey TIFF, white is zero, 16 bit",
            TiffFile {
                bits: 16,
                photometric: 0,
                ..gray_tiff.clone()
            }
            .bytes(),
        ),
        ("grey PNG", PngFile::gray(WIDTH, HEIGHT).bytes()),
        (
            "grey PSD 16 bit",
            PsdFile {
                bits: 16,
                ..PsdFile::gray(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
    ];
    let cases = rgb_files
        .into_iter()
        .map(|case| (case, pattern_pixels(3)))
        .chain(gray_files.into_iter().map(|case| (case, pattern_pixels(1))));

    for ((kind, bytes), expected) in cases {
        let picture = decode(&bytes, None).unwrap_or_else(|failure| panic!("{kind}: {failure}"));

        assert_eq!(
            (picture.pixels.width, picture.pixels.height),
            (WIDTH, HEIGHT),
            "{kind}"
        );
        assert_eq!(picture.pixels.pixels, expected, "{kind}");
    }
}

#[test]
fn drops_a_saved_selection_without_shifting_the_predicted_colours() {
    for bits in [8, 16] {
        let bytes = TiffFile {
            bits,
            samples: 4,
            extra_samples: Some(0),
            compression: Compression::Deflate,
            predictor: true,
            ..TiffFile::rgb(WIDTH, HEIGHT)
        }
        .bytes();

        let picture = decode(&bytes, None).unwrap();

        assert_eq!(picture.pixels.pixels, pattern_pixels(3), "{bits} bit");
    }
}

#[test]
fn lays_transparency_on_white() {
    // Black at 20 % covers leaves 204; 100 at 20 % leaves 224.
    let straight = [100, 0, 100, 51];
    let premultiplied = [20, 0, 20, 51];
    let tiff = |extra_samples, pixel: [u8; 4]| {
        TiffFile {
            samples: 4,
            extra_samples: Some(extra_samples),
            value: Box::new(move |_, _, channel| pixel[channel as usize]),
            ..TiffFile::rgb(1, 1)
        }
        .bytes()
    };
    let cases = [
        ("TIFF with unassociated alpha", tiff(2, straight)),
        ("TIFF with associated alpha", tiff(1, premultiplied)),
        (
            "PNG RGBA",
            PngFile {
                color_type: 6,
                value: Box::new(move |_, _, channel| straight[channel as usize]),
                ..PngFile::rgb(1, 1)
            }
            .bytes(),
        ),
        (
            "PNG palette with transparency",
            PngFile {
                chunks_before_pixels: vec![(*b"PLTE", vec![100, 0, 100]), (*b"tRNS", vec![51])],
                color_type: 3,
                value: Box::new(|_, _, _| 0),
                ..PngFile::rgb(1, 1)
            }
            .bytes(),
        ),
    ];

    for (kind, bytes) in cases {
        let picture = decode(&bytes, None).unwrap();

        assert_eq!(picture.pixels.pixels, [224, 204, 224, 255], "{kind}");
    }
}

#[test]
fn averages_the_pixels_while_reading_a_picture_smaller() {
    // Columns of 0 and 200 in turn average to 100.
    let stripes = |x: u32| if x.is_multiple_of(2) { 0 } else { 200 };
    let cases = [
        (
            "TIFF",
            TiffFile {
                value: Box::new(move |x, _, _| stripes(x)),
                ..TiffFile::rgb(42, 20)
            }
            .bytes(),
        ),
        (
            "PNG",
            PngFile {
                value: Box::new(move |x, _, _| stripes(x)),
                ..PngFile::rgb(42, 20)
            }
            .bytes(),
        ),
        (
            "PSD",
            PsdFile {
                value: Box::new(move |x, _, _| stripes(x)),
                ..PsdFile::rgb(42, 20)
            }
            .bytes(),
        ),
    ];

    for (kind, bytes) in cases {
        let picture = decode(&bytes, Some(21)).unwrap();

        assert_eq!(
            (picture.pixels.width, picture.pixels.height),
            (21, 10),
            "{kind}"
        );
        assert_eq!(
            picture.pixels.pixels,
            [100, 100, 100, 255].repeat(21 * 10),
            "{kind}"
        );
    }
}

#[test]
fn opens_a_picture_too_wide_for_a_full_decode_at_half_its_size() {
    let cases = [
        ("TIFF", TiffFile::rgb(20_000, 4).bytes()),
        (
            "PSB",
            PsdFile {
                large: true,
                packed: true,
                ..PsdFile::rgb(40_000, 4)
            }
            .bytes(),
        ),
    ];

    for (kind, bytes) in cases {
        let picture = decode(&bytes, None).unwrap();

        assert!(picture.pixels.width > 8_000, "{kind}");
        assert!(picture.pixels.width <= 1 << 14, "{kind}");
    }
}

#[test]
fn refuses_a_tiff_whose_strips_or_tiles_do_not_add_up() {
    let strips = TiffFile::rgb(WIDTH, HEIGHT);
    let tiles = TiffFile {
        pieces: Pieces::Tiles {
            width: 4,
            height: 2,
        },
        ..strips.clone()
    };
    let cases = [
        ("no width", &strips, (256, Some(0))),
        ("no rows in a strip", &strips, (278, Some(0))),
        ("one offset for three strips", &strips, (273, Some(8))),
        ("one length for three strips", &strips, (279, Some(8))),
        ("no strip lengths", &strips, (279, None)),
        ("no width in a tile", &tiles, (322, Some(0))),
        ("no rows in a tile", &tiles, (323, None)),
    ];

    for (kind, file, damage) in cases {
        let bytes = TiffFile {
            overridden: vec![damage],
            ..file.clone()
        }
        .bytes();

        assert!(
            matches!(decode(&bytes, None), Err(Error::Corrupt(_))),
            "{kind}"
        );
    }
}

#[test]
fn reads_a_tiff_without_rows_per_strip_as_one_strip() {
    let bytes = TiffFile {
        pieces: Pieces::Strips { rows: HEIGHT },
        overridden: vec![(278, None)],
        ..TiffFile::rgb(WIDTH, HEIGHT)
    }
    .bytes();

    let picture = decode(&bytes, None).unwrap();

    assert_eq!(picture.pixels.pixels, pattern_pixels(3));
}

#[test]
fn refuses_a_huge_picture_that_cannot_be_read_in_pieces() {
    let one_strip = TiffFile {
        claimed_size: Some((16_000, 40_000)),
        pieces: Pieces::Strips { rows: 40_000 },
        separate_planes: true,
        ..TiffFile::rgb(1, 1)
    }
    .bytes();
    let beyond_any_format = PngFile {
        claimed_size: Some((400_000, 400_000)),
        ..PngFile::rgb(1, 1)
    }
    .bytes();

    assert!(matches!(
        decode(&one_strip, Some(320)),
        Err(Error::PictureInOnePiece {
            width: 16_000,
            height: 40_000
        })
    ));
    assert!(matches!(
        decode(&beyond_any_format, Some(320)),
        Err(Error::ImageTooLarge { .. })
    ));
}

#[test]
fn returns_the_profile_and_orientation_the_file_carries() {
    let profile = b"made-up color profile".to_vec();
    let exif_turned_right = TiffFile {
        orientation: Some(6),
        ..TiffFile::rgb(1, 1)
    }
    .bytes();
    let cases = [
        (
            "TIFF",
            TiffFile {
                icc_profile: Some(profile.clone()),
                orientation: Some(6),
                ..TiffFile::rgb(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
        (
            "PNG with EXIF after its pixels",
            PngFile {
                chunks_before_pixels: vec![(*b"iCCP", writers::iccp(&profile))],
                chunks_after_pixels: vec![(*b"eXIf", exif_turned_right.clone())],
                ..PngFile::rgb(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
        (
            "PSD",
            PsdFile {
                resources: vec![(1039, profile.clone()), (1058, exif_turned_right)],
                ..PsdFile::rgb(WIDTH, HEIGHT)
            }
            .bytes(),
        ),
    ];

    for (kind, bytes) in cases {
        let picture = decode(&bytes, None).unwrap();

        assert_eq!(picture.icc_profile.as_ref(), Some(&profile), "{kind}");
        assert_eq!(picture.orientation, Orientation::Rotate90, "{kind}");
        assert_eq!(picture.pixels.width, WIDTH, "{kind}: as stored");
        let header = read_picture_header(Cursor::new(&bytes)).unwrap();
        assert_eq!(header.size, (WIDTH, HEIGHT), "{kind}");
        assert_eq!(header.icc_profile.as_ref(), Some(&profile), "{kind}");
        assert_eq!(header.exif.orientation, Orientation::Rotate90, "{kind}");
    }
}

#[test]
fn reads_the_header_of_a_picture_it_cannot_decode() {
    let cmyk = PsdFile {
        mode: 4,
        channels: 4,
        ..PsdFile::rgb(WIDTH, HEIGHT)
    }
    .bytes();

    let header = read_picture_header(Cursor::new(&cmyk)).unwrap();

    assert_eq!(header.size, (WIDTH, HEIGHT));
}

#[test]
fn says_why_it_cannot_show_a_file() {
    let tiff = || TiffFile::rgb(2, 2);
    let psd = || PsdFile::rgb(2, 2);
    let png = |chunk_type: &[u8; 4], data: Vec<u8>| {
        PngFile {
            chunks_before_pixels: vec![(*chunk_type, data)],
            ..PngFile::rgb(2, 2)
        }
        .bytes()
    };
    let cases = [
        (
            TiffFile {
                photometric: 5,
                samples: 4,
                ..tiff()
            }
            .bytes(),
            "it is CMYK, which PhotoRig can't open",
        ),
        (
            TiffFile {
                photometric: 8,
                ..tiff()
            }
            .bytes(),
            "it is Lab, which PhotoRig can't open",
        ),
        (
            TiffFile {
                photometric: 3,
                samples: 1,
                ..tiff()
            }
            .bytes(),
            "it is a palette TIFF, which PhotoRig can't open",
        ),
        (
            TiffFile {
                bits: 16,
                sample_format: Some(3),
                ..tiff()
            }
            .bytes(),
            "it has floating-point samples, which PhotoRig can't open",
        ),
        (
            TiffFile {
                compression: Compression::Jpeg,
                ..tiff()
            }
            .bytes(),
            "it is a JPEG-compressed TIFF, which PhotoRig can't open",
        ),
        (
            b"II\x2b\0\x08\0\0\0".to_vec(),
            "it is a BigTIFF, which PhotoRig can't open",
        ),
        (
            png(b"cICP", vec![9, 16, 0, 1]),
            "its colours are HDR (PQ or HLG), which PhotoRig can't open",
        ),
        (
            png(b"cICP", vec![12, 13, 0, 1]),
            "it has wide-gamut colours without a color profile, which PhotoRig can't open",
        ),
        (
            png(b"gAMA", 100_000u32.to_be_bytes().to_vec()),
            "it stores linear light without a color profile, which PhotoRig can't open",
        ),
        (
            PsdFile { mode: 4, ..psd() }.bytes(),
            "it is CMYK, which PhotoRig can't open",
        ),
        (
            PsdFile { bits: 32, ..psd() }.bytes(),
            "its samples are neither 8 nor 16 bit, which PhotoRig can't open",
        ),
        (
            PsdFile {
                compression: Some(2),
                ..psd()
            }
            .bytes(),
            "its merged picture is ZIP-compressed, which PhotoRig can't open",
        ),
        (
            PsdFile {
                resources: vec![(1057, vec![0, 0, 0, 1, 0])],
                ..psd()
            }
            .bytes(),
            "it has no merged picture; save it with Maximize Compatibility on",
        ),
        (
            b"GIF89a".to_vec(),
            "it is not a TIFF, PNG or Photoshop file",
        ),
    ];

    for (bytes, message) in cases {
        let failure = decode(&bytes, None).unwrap_err();

        assert_eq!(failure.to_string(), message);
    }
}

#[test]
fn survives_every_cut_and_damaged_byte() {
    let small_tiles = Pieces::Tiles {
        width: 4,
        height: 2,
    };
    let files = [
        TiffFile {
            samples: 4,
            extra_samples: Some(0),
            compression: Compression::Lzw,
            predictor: true,
            icc_profile: Some(vec![1; 9]),
            orientation: Some(3),
            ..TiffFile::rgb(5, 3)
        }
        .bytes(),
        TiffFile {
            bits: 16,
            separate_planes: true,
            pieces: small_tiles,
            compression: Compression::Deflate,
            ..TiffFile::rgb(5, 3)
        }
        .bytes(),
        PngFile {
            interlaced: true,
            ..PngFile::rgb(5, 3)
        }
        .bytes(),
        PngFile::palette(5, 3).bytes(),
        PsdFile {
            bits: 16,
            packed: true,
            resources: vec![(1039, vec![1; 9]), (1057, vec![0, 0, 0, 1, 1])],
            ..PsdFile::rgb(5, 3)
        }
        .bytes(),
        PsdFile {
            large: true,
            ..PsdFile::gray(5, 3)
        }
        .bytes(),
    ];

    for bytes in files {
        for length in 0..bytes.len() {
            let _ = decode(&bytes[..length], Some(2));
        }
        for position in 0..bytes.len() {
            for damage in [0x00, 0x01, 0x7F, 0xFF] {
                let mut damaged = bytes.clone();
                damaged[position] = damage;
                let _ = decode(&damaged, None);
                let _ = decode(&damaged, Some(2));
            }
        }
    }
}
