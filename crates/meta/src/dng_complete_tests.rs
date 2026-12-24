use std::fs;
use std::io::Cursor;

use super::*;
use crate::capture_time::Endian;
use crate::dng::XMP_TAG;
use crate::dng::tests::{dng_beside, long, packet, short};
use crate::dng_rewrite::{NewBlocks, rewrite_dng_file};

const ORDER: Endian = Endian::Little;
const FIRST: usize = 8;
const SUB: usize = 100;
const CHAINED: usize = 150;
const PIXELS: usize = 200;
const PIXEL_BYTES: u32 = 8;

fn directory(entries: &[(u16, u32)], next: usize) -> Vec<u8> {
    let mut bytes = short(ORDER, entries.len() as u16);
    for &(tag, value) in entries {
        bytes.extend(short(ORDER, tag));
        bytes.extend(short(ORDER, LONG_TYPE));
        bytes.extend(long(ORDER, 1));
        bytes.extend(long(ORDER, value));
    }
    bytes.extend(long(ORDER, next as u32));
    bytes
}

// A strip in the first directory, a tile in its SubIFD and a preview in the directory after it.
fn complete_dng() -> Vec<u8> {
    let xmp = packet("");
    let xmp_start = PIXELS + 3 * PIXEL_BYTES as usize;
    let mut file = b"II".to_vec();
    file.extend(short(ORDER, 42));
    file.extend(long(ORDER, FIRST as u32));
    let entries = [
        (0x0111, PIXELS as u32),
        (0x0117, PIXEL_BYTES),
        (SUB_IFDS_TAG, SUB as u32),
        (XMP_TAG, xmp_start as u32),
    ];
    file.extend(directory(&entries, CHAINED));
    let packet_count = FIRST + 2 + 3 * 12 + 4;
    file[packet_count - 2..packet_count].copy_from_slice(&short(ORDER, 1));
    file[packet_count..packet_count + 4].copy_from_slice(&long(ORDER, xmp.len() as u32));
    file.resize(SUB, 0);
    let tile = [(0x0144, PIXELS as u32 + PIXEL_BYTES), (0x0145, PIXEL_BYTES)];
    file.extend(directory(&tile, 0));
    file.resize(CHAINED, 0);
    let preview = [
        (0x0201, PIXELS as u32 + 2 * PIXEL_BYTES),
        (0x0202, PIXEL_BYTES),
    ];
    file.extend(directory(&preview, 0));
    file.resize(PIXELS, 0);
    file.resize(xmp_start, 7);
    file.extend(xmp.bytes());
    file
}

fn value_of(file: &[u8], tag: u16) -> usize {
    let wanted = [short(ORDER, tag), short(ORDER, LONG_TYPE)].concat();
    let entry = file.windows(4).position(|window| window == wanted).unwrap();
    entry + ENTRY_VALUE_POSITION
}

fn patched(position: usize, value: u32) -> Vec<u8> {
    let mut file = complete_dng();
    file[position..position + 4].copy_from_slice(&long(ORDER, value));
    file
}

fn turned_label() -> NewBlocks {
    NewBlocks {
        xmp_packet: Some(packet("<xmp:Label>Red</xmp:Label>").into_bytes()),
        ..NewBlocks::default()
    }
}

fn written_into(file: &[u8]) -> (Result<bool>, Vec<u8>) {
    let (_folder, path) = dng_beside(file, None);
    let written = rewrite_dng_file(&path, |_| Ok(turned_label()));
    (written.map(|_| true), fs::read(&path).unwrap())
}

#[test]
fn a_dng_that_ends_before_its_own_data_is_refused_and_left_as_it_is() {
    let complete = complete_dng();
    let past_the_end = complete.len() as u32;
    let mut cut_in_the_packet = complete.clone();
    cut_in_the_packet.pop();
    let first_next = FIRST + 2 + 4 * 12;
    let cases = [
        ("cut short", cut_in_the_packet),
        ("strip", patched(value_of(&complete, 0x0117), past_the_end)),
        ("tile", patched(value_of(&complete, 0x0145), past_the_end)),
        (
            "preview",
            patched(value_of(&complete, 0x0202), past_the_end),
        ),
        (
            "tile offset",
            patched(value_of(&complete, 0x0144), u32::MAX),
        ),
        (
            "SubIFD",
            patched(value_of(&complete, SUB_IFDS_TAG), past_the_end),
        ),
        ("chained directory", patched(first_next, u32::MAX)),
        ("first directory", patched(4, past_the_end)),
    ];

    for (name, file) in cases {
        let (written, after) = written_into(&file);

        assert!(
            matches!(written, Err(MetaError::DngIncomplete)),
            "{name}: {written:?}"
        );
        assert_eq!(after, file, "{name}");
    }
}

#[test]
fn bounds_what_a_hostile_dng_makes_the_check_follow() {
    let complete = complete_dng();
    let tile_count = value_of(&complete, 0x0144) - 4;
    let chained_next = CHAINED + 2 + 2 * 12;
    let looping = patched(chained_next, FIRST as u32);

    let mut hostile = patched(tile_count, MOST_NUMBERS as u32 + 1);
    hostile.resize(5 << 20, 0);
    let (refused, after) = written_into(&hostile);
    assert!(matches!(refused, Err(MetaError::DngDirectoryDamaged)));
    assert_eq!(after, hostile);

    let mut read = Cursor::new(&looping);
    let first = read_directory(&mut read, ORDER, FIRST as u64)
        .unwrap()
        .unwrap();
    refuse_a_cut_off_file(&mut read, &first, looping.len() as u64).unwrap();
    assert!(written_into(&complete).0.unwrap());
}
