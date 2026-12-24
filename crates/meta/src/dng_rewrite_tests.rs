use std::fs;
use std::io::{Cursor, Read, Seek, SeekFrom, Write};

use super::*;
use crate::dng::blocks_of;
use crate::dng::tests::{dng, dng_beside, iim_block, long, packet, short, tiff_holding};
use crate::iim::encode_iim;

const MAKER_NOTE: &[u8] = b"a maker note that nothing may move or touch";

// Fails once its budget of written bytes, syncs and truncations is spent. A write of four bytes
// or fewer happens whole or not at all, as within one disk sector.
struct FailingStorage {
    file: Cursor<Vec<u8>>,
    units_left: Option<usize>,
    units_spent: usize,
    stays_dead: bool,
}

impl FailingStorage {
    fn spend(&mut self, wanted: usize, at_least: usize) -> io::Result<usize> {
        let granted = match self.units_left {
            None => wanted,
            Some(left) if left >= at_least => wanted.min(left),
            Some(_) => {
                self.units_left = if self.stays_dead { Some(0) } else { None };
                return Err(io::Error::other("cut"));
            }
        };
        self.units_left = self.units_left.map(|left| left - granted);
        self.units_spent += granted;
        Ok(granted)
    }

    fn is_dead(&self) -> io::Result<()> {
        match self.stays_dead && self.units_left == Some(0) {
            true => Err(io::Error::other("cut")),
            false => Ok(()),
        }
    }
}

impl Read for FailingStorage {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.is_dead()?;
        self.file.read(buffer)
    }
}

impl Seek for FailingStorage {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.file.seek(position)
    }
}

impl Write for FailingStorage {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let at_least = if bytes.len() <= 4 { bytes.len() } else { 1 };
        let granted = self.spend(bytes.len(), at_least)?;
        self.file.write(&bytes[..granted])
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl DngStorage for FailingStorage {
    fn sync(&mut self) -> io::Result<()> {
        self.spend(1, 1).map(drop)
    }

    fn truncate(&mut self, length: u64) -> io::Result<()> {
        self.spend(1, 1)?;
        self.file.truncate(length)
    }
}

fn a_dng(byte_order: Endian) -> Vec<u8> {
    tiff_holding(
        byte_order,
        &[
            (ORIENTATION_TAG, 3, short(byte_order, 1)),
            (
                XMP_TAG,
                1,
                packet("<xmp:Label>Red</xmp:Label>").into_bytes(),
            ),
            (0x927C, 7, MAKER_NOTE.to_vec()),
        ],
    )
}

fn turned_and_relabelled() -> NewBlocks {
    NewBlocks {
        xmp_packet: Some(packet("<xmp:Label>Green</xmp:Label>").into_bytes()),
        iim_block: None,
        orientation: Some(6),
    }
}

fn apply_until(
    original: &[u8],
    units_left: Option<usize>,
    stays_dead: bool,
) -> (bool, FailingStorage) {
    let mut storage = FailingStorage {
        file: Cursor::new(original.to_vec()),
        units_left: None,
        units_spent: 0,
        stays_dead,
    };
    let rewrite = plan_rewrite(&mut storage, |_| Ok(turned_and_relabelled()))
        .unwrap()
        .unwrap();
    storage.units_left = units_left;
    let saved = apply_rewrite(&mut storage, &rewrite).is_ok();
    (saved, storage)
}

fn state_of(file: &[u8]) -> (Option<Vec<u8>>, Option<u16>) {
    let blocks = blocks_of(&mut Cursor::new(file)).unwrap();
    (blocks.xmp_packet, blocks.orientation)
}

fn holds_the_maker_note_where_it_was(file: &[u8], original: &[u8]) -> bool {
    let start = original
        .windows(MAKER_NOTE.len())
        .position(|window| window == MAKER_NOTE)
        .unwrap();
    file.get(start..start + MAKER_NOTE.len()) == Some(MAKER_NOTE)
}

#[test]
fn a_rewrite_cut_at_any_point_leaves_the_old_metadata_or_the_new() {
    let original = a_dng(Endian::Little);
    let (_, whole) = apply_until(&original, None, true);
    let (old, new) = (state_of(&original), state_of(whole.file.get_ref()));
    assert_ne!(old, new);

    for stays_dead in [true, false] {
        for units in 0..whole.units_spent {
            let (saved, storage) = apply_until(&original, Some(units), stays_dead);
            let file = storage.file.get_ref();

            let state = state_of(file);

            assert!(state == old || state == new, "cut after {units}");
            assert!(
                holds_the_maker_note_where_it_was(file, &original),
                "cut after {units}"
            );
            assert!(!saved || state == new, "cut after {units}");
            if !stays_dead && state == old {
                assert_eq!(file, &original, "failed after {units}");
            }
        }
    }
}

#[test]
fn a_rewrite_moves_nothing_and_blanks_only_what_it_replaced() {
    for byte_order in [Endian::Little, Endian::Big] {
        let original = a_dng(byte_order);

        let rewritten = rewritten_dng(&original, |_| Ok(turned_and_relabelled()))
            .unwrap()
            .unwrap();

        let old_packet = blocks_of(&mut Cursor::new(&original))
            .unwrap()
            .xmp_packet
            .unwrap();
        let start = original
            .windows(old_packet.len())
            .position(|window| window == old_packet)
            .unwrap();
        let replaced = start..start + old_packet.len();
        assert!(rewritten[replaced.clone()].iter().all(|&byte| byte == 0));
        for position in 0..original.len() {
            let is_header_offset = (4..8).contains(&position);
            if !is_header_offset && !replaced.contains(&position) {
                assert_eq!(rewritten[position], original[position], "byte {position}");
            }
        }
        assert_eq!(
            state_of(&rewritten),
            (turned_and_relabelled().xmp_packet, Some(6))
        );
    }
}

#[test]
fn a_dng_without_a_packet_is_given_one_in_tag_order() {
    let original = tiff_holding(
        Endian::Big,
        &[
            (0x0100, 3, short(Endian::Big, 7)),
            (0x927C, 7, MAKER_NOTE.to_vec()),
        ],
    );

    let rewritten = rewritten_dng(&original, |_| Ok(turned_and_relabelled()))
        .unwrap()
        .unwrap();

    let directory = writable_first_directory(&mut Cursor::new(&rewritten)).unwrap();
    let tags: Vec<u16> = directory
        .entries
        .iter()
        .filter_map(|entry| tag_of(directory.byte_order, entry))
        .collect();
    assert_eq!(tags, [0x0100, XMP_TAG, 0x927C]);
    assert_eq!(directory.offset % 2, 0);
    // No orientation tag was there to set.
    assert_eq!(
        state_of(&rewritten),
        (turned_and_relabelled().xmp_packet, None)
    );
}

#[test]
fn leaves_an_old_packet_whose_bytes_another_tag_also_holds() {
    let shared = packet("<xmp:Label>Red</xmp:Label>").into_bytes();
    let mut original = tiff_holding(
        Endian::Little,
        &[(XMP_TAG, 1, shared.clone()), (0x927C, 7, shared.clone())],
    );
    // Points the second entry's value at the first's.
    let second_value_offset = 8 + 2 + 12 + 8;
    original.copy_within(8 + 2 + 8..8 + 2 + 12, second_value_offset);

    let rewritten = rewritten_dng(&original, |_| Ok(turned_and_relabelled()))
        .unwrap()
        .unwrap();

    assert_eq!(rewritten[8..original.len()], original[8..]);
}

#[test]
fn refuses_what_it_cannot_change_safely_and_leaves_the_file_alone() {
    let order = Endian::Little;
    let intact = dng(order, &packet(""), &iim_block());
    let with = |position: usize, bytes: &[u8]| {
        let mut file = intact.clone();
        file[position..position + bytes.len()].copy_from_slice(bytes);
        file
    };
    let holding =
        |type_code: u16, xmp: &[u8]| tiff_holding(order, &[(XMP_TAG, type_code, xmp.to_vec())]);
    let entry_of_second_tag = 8 + 2 + 12;
    let latin1_iim = {
        let mut block = encode_iim(&Default::default());
        block.extend([0x1C, 2, 90, 0, 1, 0xF6]);
        block.drain(..8);
        block
    };
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("not a TIFF", b"not a raw at all".to_vec()),
        ("BigTIFF", with(2, &short(order, 43))),
        ("directory out of the file", with(4, &long(order, u32::MAX))),
        ("directory in the header", with(4, &long(order, 2))),
        (
            "value past the end",
            with(entry_of_second_tag + 4, &long(order, 100_000)),
        ),
        ("packet tag twice", with(8 + 2, &short(order, XMP_TAG))),
        (
            "packet of an unknown type",
            with(entry_of_second_tag + 2, &short(order, 99)),
        ),
        ("cut-off packet", holding(1, b"<x:xmpmeta><rdf:RDF>")),
        ("packet with text after it", holding(1, b"<a/>then more")),
        ("two packets in one", holding(1, b"<a/><b/>")),
        ("packet that is not UTF-8", holding(1, b"<a>\xF6</a>")),
        ("packet in UTF-16", holding(1, b"<\0a\0/\0>\0")),
        ("packet with a doctype", holding(1, b"<!DOCTYPE a><a/>")),
        ("packet with an unknown entity", holding(1, b"<a>&own;</a>")),
        (
            "packet with a repeated attribute",
            holding(1, b"<a b='1' b='2'/>"),
        ),
        ("damaged IIM", dng(order, &packet(""), b"not IIM")),
        (
            "IIM in an unstated encoding",
            dng(order, &packet(""), &latin1_iim),
        ),
    ];

    for (name, file) in cases {
        let (_folder, path) = dng_beside(&file, None);

        let refused = rewrite_dng_file(&path, |existing| {
            existing.whole_xmp_document()?;
            existing.whole_iim_block()?;
            Ok(turned_and_relabelled())
        });

        assert!(refused.is_err(), "{name}");
        assert_eq!(fs::read(&path).unwrap(), file, "{name}");
    }
}

struct ChangedWhileRead<F> {
    file: Cursor<Vec<u8>>,
    before_seeking_to: F,
}

impl<F> Read for ChangedWhileRead<F> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.file.read(buffer)
    }
}

impl<F: FnMut(u64, &mut Vec<u8>)> Seek for ChangedWhileRead<F> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        if let SeekFrom::Start(position) = to {
            (self.before_seeking_to)(position, self.file.get_mut());
        }
        self.file.seek(to)
    }
}

#[test]
fn a_reader_overtaken_by_a_save_reads_again_and_gives_up_if_it_keeps_happening() {
    let original = a_dng(Endian::Little);
    let saved = rewritten_dng(&original, |_| Ok(turned_and_relabelled()))
        .unwrap()
        .unwrap();
    let old_packet = blocks_of(&mut Cursor::new(&original))
        .unwrap()
        .xmp_packet
        .unwrap();
    let old_packet_start = original
        .windows(old_packet.len())
        .position(|window| window == old_packet)
        .unwrap() as u64;

    let overtaken_once = blocks_of(&mut ChangedWhileRead {
        file: Cursor::new(original.clone()),
        before_seeking_to: |position, bytes: &mut Vec<u8>| {
            if position == old_packet_start {
                bytes.clone_from(&saved);
            }
        },
    });

    assert_eq!(
        overtaken_once.unwrap(),
        blocks_of(&mut Cursor::new(&saved)).unwrap()
    );

    let header_offset = 4..8;
    let [old, new] = [&original, &saved].map(|file| file[header_offset.clone()].to_vec());
    let directories = [&old, &new]
        .map(|offset| u64::from(u32::from_le_bytes(offset.as_slice().try_into().unwrap())));
    let overtaken_every_time = blocks_of(&mut ChangedWhileRead {
        file: Cursor::new(saved.clone()),
        before_seeking_to: |position, bytes: &mut Vec<u8>| {
            if directories.contains(&position) {
                let other = match bytes[header_offset.clone()] == old[..] {
                    true => &new,
                    false => &old,
                };
                bytes[header_offset.clone()].copy_from_slice(other);
            }
        },
    });

    assert!(matches!(
        overtaken_every_time,
        Err(MetaError::DngKeptChanging)
    ));
}

#[test]
fn refuses_a_packet_whose_length_its_entry_type_cannot_count() {
    let eight_byte_values = 5;
    let mut original = tiff_holding(Endian::Little, &[(XMP_TAG, 1, b"<a/>    ".to_vec())]);
    let entry = 8 + 2;
    original[entry + 2..entry + 4].copy_from_slice(&short(Endian::Little, eight_byte_values));
    original[entry + 4..entry + 8].copy_from_slice(&long(Endian::Little, 1));

    let refused = rewritten_dng(&original, |_| Ok(turned_and_relabelled()));

    assert!(matches!(refused, Err(MetaError::DngDirectoryDamaged)));
}

#[test]
fn refuses_a_read_only_file() {
    let original = a_dng(Endian::Little);
    let (_folder, path) = dng_beside(&original, None);
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();

    let refused = rewrite_dng_file(&path, |_| Ok(turned_and_relabelled()));

    assert!(matches!(refused, Err(MetaError::DngReadOnly)));
    assert_eq!(fs::read(&path).unwrap(), original);
}

#[test]
fn refuses_a_file_that_changed_since_it_was_read() {
    let original = a_dng(Endian::Little);
    let (_folder, path) = dng_beside(&original, None);

    let refused = rewrite_dng_file(&path, |_| {
        let mut other = OpenOptions::new().append(true).open(&path)?;
        other.write_all(b"written by someone else")?;
        Ok(turned_and_relabelled())
    });

    assert!(matches!(refused, Err(MetaError::DngChanged)));
    assert_eq!(fs::read(&path).unwrap()[..original.len()], original);
}
