mod mxf;
mod r3d;
mod transport_stream;

use std::io::{self, Read, Seek, SeekFrom};

use photorig_preview::data_end;

// Above the zeros that Sony bodies pad a raw with, up to 3.6 KiB in the samples.
const TAIL_BYTES: u64 = 4096;
// ISO/IEC 14496-12 §4.2: a box is a 32-bit size and a type; size 1 puts a 64-bit size after them.
const BOX_HEADER_BYTES: u64 = 8;
const LONG_BOX_HEADER_BYTES: u64 = 16;
const SIZE_FOLLOWS: u64 = 1;
// A fragmented movie has two boxes a second or so, which is days of film.
const MOST_BOXES: usize = 100_000;
// ISO/IEC 14496-12 §8.1.2: what these hold is padding; Nikon bodies end a clip with zeros in one.
const PADDING_BOXES: [&[u8; 4]; 2] = [b"free", b"skip"];
// Microsoft RIFF: "RIFF", then the number of bytes that follow those eight.
const RIFF_HEADER_BYTES: u64 = 8;
// The RAF header: a magic, then at 84 the offsets and lengths of its JPEG, CFA header and CFA.
const RAF_MAGIC: &[u8; 15] = b"FUJIFILMCCD-RAW";
const RAF_PARTS_OFFSET: u64 = 84;
const RAF_PARTS: usize = 3;

/// How much is known of whether a file holds everything its format says it should.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Completeness {
    Whole,
    CutShort,
    /// Nothing is amiss, but the format or this kind of file does not tell where it ends.
    Unproven,
}

impl Completeness {
    fn whole_if(holds_to_its_end: bool) -> Self {
        match holds_to_its_end {
            true => Self::Whole,
            false => Self::CutShort,
        }
    }
}

/// What a format says about where its files end.
enum End {
    // A JPEG or TIFF based file holds every picture it points at.
    OfItsPictures,
    // A box file is made of whole boxes, these among them.
    OfItsBoxes {
        required: &'static [&'static [u8; 4]],
        with_unexplained_zeros: Completeness,
    },
    OfItsRiffChunk,
    OfItsRafParts,
    OfItsMxfFooter,
    OfItsRedEndBlock,
    OfItsTransportPackets,
    // A sidecar goes with its photo, which it must not hold back.
    NotAskedFor,
    Unsaid,
}

impl End {
    fn of(extension: &str) -> Self {
        let movie_boxes = |with_unexplained_zeros| Self::OfItsBoxes {
            required: &[b"moov", b"mdat"],
            with_unexplained_zeros,
        };
        match extension.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "tif" | "tiff" | "arw" | "cr2" | "dng" | "nef" | "nrw" | "orf"
            | "pef" | "rw2" | "srw" => Self::OfItsPictures,
            "cr3" | "crm" | "m4v" | "mov" | "mp4" => movie_boxes(Completeness::CutShort),
            // No whole clip of these has been seen to its last byte, which may well be zero.
            "braw" | "nev" => movie_boxes(Completeness::Unproven),
            "heic" | "heif" | "hif" => Self::OfItsBoxes {
                required: &[b"meta", b"mdat"],
                with_unexplained_zeros: Completeness::CutShort,
            },
            "wav" | "avi" => Self::OfItsRiffChunk,
            "raf" => Self::OfItsRafParts,
            "mxf" => Self::OfItsMxfFooter,
            "r3d" => Self::OfItsRedEndBlock,
            "mts" | "m2ts" => Self::OfItsTransportPackets,
            "xmp" => Self::NotAskedFor,
            _ => Self::Unsaid,
        }
    }
}

pub(crate) fn is_whole(file: &mut (impl Read + Seek), extension: &str) -> io::Result<bool> {
    Ok(completeness_of(file, extension)? != Completeness::CutShort)
}

/// Looks into a file that has stopped changing.
///
/// A file ending in zeros may be one whose full size was set aside before it was written, so
/// unless the padding its boxes end with explains them it has to prove its end.
pub(crate) fn completeness_of(
    file: &mut (impl Read + Seek),
    extension: &str,
) -> io::Result<Completeness> {
    let length = file.seek(SeekFrom::End(0))?;
    if length == 0 {
        return Ok(Completeness::CutShort);
    }
    let found = match End::of(extension) {
        End::OfItsBoxes {
            required,
            with_unexplained_zeros,
        } => return holds_whole_boxes(file, length, required, with_unexplained_zeros),
        End::OfItsMxfFooter => mxf::completeness(file, length)?,
        End::OfItsRedEndBlock => r3d::completeness(file, length)?,
        End::OfItsTransportPackets => transport_stream::completeness(file, length)?,
        _ if ends_in_zeros(file, length)? => Completeness::CutShort,
        End::OfItsPictures => Completeness::whole_if(holds_its_pictures(file, length)?),
        End::OfItsRiffChunk => Completeness::whole_if(holds_its_riff_chunk(file, length)?),
        End::OfItsRafParts => Completeness::whole_if(holds_its_raf_parts(file, length)?),
        End::NotAskedFor => Completeness::Whole,
        End::Unsaid => Completeness::Unproven,
    };
    match found {
        Completeness::Unproven => unproven_unless_it_ends_in_zeros(file, length),
        proven => Ok(proven),
    }
}

fn unproven_unless_it_ends_in_zeros(
    file: &mut (impl Read + Seek),
    length: u64,
) -> io::Result<Completeness> {
    Ok(match ends_in_zeros(file, length)? {
        true => Completeness::CutShort,
        false => Completeness::Unproven,
    })
}

fn ends_in_zeros(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))?;
    let mut tail = Vec::new();
    file.take(TAIL_BYTES).read_to_end(&mut tail)?;
    Ok(tail.iter().all(|&byte| byte == 0))
}

fn holds_its_pictures(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    match data_end(file) {
        Ok(end) => Ok(end <= length),
        Err(photorig_preview::Error::Io(failure)) => Err(failure),
        Err(_) => Ok(false),
    }
}

fn holds_whole_boxes(
    file: &mut (impl Read + Seek),
    length: u64,
    required: &[&[u8; 4]],
    with_unexplained_zeros: Completeness,
) -> io::Result<Completeness> {
    let mut missing = required.to_vec();
    let mut position = 0;
    let mut ends_in_padding = false;
    let mut boxes_left = MOST_BOXES;
    while position < length {
        if boxes_left == 0 {
            return unproven_unless_it_ends_in_zeros(file, length);
        }
        boxes_left -= 1;
        let Some((kind, size)) = read_box_header(file, position, length)? else {
            return Ok(Completeness::CutShort);
        };
        missing.retain(|wanted| **wanted != kind);
        ends_in_padding = PADDING_BOXES.contains(&&kind);
        position = position.saturating_add(size);
    }
    if position != length || !missing.is_empty() {
        return Ok(Completeness::CutShort);
    }
    let has_unexplained_zeros = !ends_in_padding && ends_in_zeros(file, length)?;
    Ok(match has_unexplained_zeros {
        true => with_unexplained_zeros,
        false => Completeness::Whole,
    })
}

fn read_box_header(
    file: &mut (impl Read + Seek),
    position: u64,
    length: u64,
) -> io::Result<Option<([u8; 4], u64)>> {
    if length - position < BOX_HEADER_BYTES {
        return Ok(None);
    }
    file.seek(SeekFrom::Start(position))?;
    let size = u64::from(u32::from_be_bytes(read_array(file)?));
    let kind = read_array(file)?;
    let (size, header_bytes) = match size {
        SIZE_FOLLOWS if length - position < LONG_BOX_HEADER_BYTES => return Ok(None),
        SIZE_FOLLOWS => (u64::from_be_bytes(read_array(file)?), LONG_BOX_HEADER_BYTES),
        // Size 0, a box that runs to the end of the file, says nothing about where that is.
        _ => (size, BOX_HEADER_BYTES),
    };
    Ok((size >= header_bytes).then_some((kind, size)))
}

fn holds_its_riff_chunk(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    if length < RIFF_HEADER_BYTES {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(0))?;
    let magic: [u8; 4] = read_array(file)?;
    let chunk_bytes = u64::from(u32::from_le_bytes(read_array(file)?));
    Ok(&magic == b"RIFF" && RIFF_HEADER_BYTES + chunk_bytes <= length)
}

fn holds_its_raf_parts(file: &mut (impl Read + Seek), length: u64) -> io::Result<bool> {
    if length < RAF_PARTS_OFFSET + (RAF_PARTS * size_of::<[u32; 2]>()) as u64 {
        return Ok(false);
    }
    file.seek(SeekFrom::Start(0))?;
    let magic: [u8; RAF_MAGIC.len()] = read_array(file)?;
    file.seek(SeekFrom::Start(RAF_PARTS_OFFSET))?;
    let mut end = 0;
    for _part in 0..RAF_PARTS {
        let offset = u64::from(u32::from_be_bytes(read_array(file)?));
        let part_bytes = u64::from(u32::from_be_bytes(read_array(file)?));
        end = end.max(offset + part_bytes);
    }
    Ok(&magic == RAF_MAGIC && end <= length)
}

fn read_array<const LENGTH: usize>(file: &mut impl Read) -> io::Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::Cursor;
    use std::path::{Path, PathBuf};

    use photorig_preview::{PreviewFormat, RawInfo};

    use super::Completeness::{CutShort, Unproven, Whole};
    use super::*;

    fn found(bytes: &[u8], extension: &str) -> Completeness {
        completeness_of(&mut Cursor::new(bytes), extension).unwrap()
    }

    fn whole(bytes: &[u8], extension: &str) -> bool {
        found(bytes, extension) == Whole
    }

    fn assert_found(extension: &str, cases: &[(&str, &[u8], Completeness)]) {
        for &(case, bytes, expected) in cases {
            assert_eq!(found(bytes, extension), expected, "{extension}: {case}");
        }
    }

    fn boxed(kind: &[u8; 4], payload_bytes: usize) -> Vec<u8> {
        let size = (payload_bytes as u32 + 8).to_be_bytes();
        [&size[..], kind, &vec![7; payload_bytes]].concat()
    }

    fn jpeg() -> Vec<u8> {
        [
            &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2][..],
            &[5; 6000],
            &[0xFF, 0xD9],
        ]
        .concat()
    }

    fn riff() -> Vec<u8> {
        [&b"RIFF"[..], &6000_u32.to_le_bytes(), &[5; 6000]].concat()
    }

    fn raf() -> Vec<u8> {
        let mut header = RAF_MAGIC.to_vec();
        header.resize(RAF_PARTS_OFFSET as usize, 1);
        for (offset, length) in [(108_u32, 100_u32), (208, 100), (308, 1000)] {
            header.extend(offset.to_be_bytes());
            header.extend(length.to_be_bytes());
        }
        header.resize(1308, 5);
        header
    }

    #[test]
    fn a_file_is_whole_when_it_reaches_the_end_its_format_states() {
        let movie = [boxed(b"ftyp", 8), boxed(b"mdat", 6000), boxed(b"moov", 100)].concat();
        let photo = [boxed(b"ftyp", 8), boxed(b"meta", 100), boxed(b"mdat", 6000)].concat();
        for (extension, bytes) in [
            ("JPG", jpeg()),
            ("mov", movie),
            ("heic", photo),
            ("wav", riff()),
            ("RAF", raf()),
        ] {
            assert!(whole(&bytes, extension), "{extension}");
            assert!(!whole(&bytes[..bytes.len() - 1], extension), "{extension}");
            assert!(!whole(&bytes[..bytes.len() / 2], extension), "{extension}");
        }
    }

    #[test]
    fn zeros_in_a_padding_box_at_the_end_are_no_sign_of_an_unwritten_file() {
        let padding = [&5008_u32.to_be_bytes()[..], b"free", &[0; 5000]].concat();
        let movie = [boxed(b"mdat", 6000), boxed(b"moov", 100), padding].concat();
        let unwritten_data = [boxed(b"moov", 100), boxed(b"mdat", 0)].concat();
        let set_aside = [&unwritten_data[..108], &5008_u32.to_be_bytes(), b"mdat"].concat();
        let set_aside = [set_aside, vec![0; 5000]].concat();

        for extension in ["mov", "m4v", "crm"] {
            assert!(whole(&movie, extension), "{extension}");
            assert!(!whole(&movie[..movie.len() - 1], extension), "{extension}");
            assert!(!whole(&set_aside, extension), "{extension}");
        }
    }

    #[test]
    fn a_movie_without_its_index_is_not_whole() {
        let without_index = [boxed(b"ftyp", 8), boxed(b"mdat", 6000)].concat();

        assert!(!whole(&without_index, "mp4"));
    }

    #[test]
    fn an_empty_file_and_one_set_aside_but_not_yet_written_are_not_whole() {
        let set_aside = [&[9; 100][..], &[0; 5000]].concat();

        assert!(!whole(&[], "xmp"));
        assert!(!whole(&set_aside, "xmp"));
        assert!(whole(&set_aside[..100], "xmp"));
    }

    #[test]
    fn a_camera_raw_movie_ending_in_zeros_no_box_explains_is_not_proven_either_way() {
        let head = [boxed(b"ftyp", 8), boxed(b"moov", 100)].concat();
        let movie = [&head[..], &boxed(b"mdat", 6000)].concat();
        let zero_tail = [&head[..], &5008_u32.to_be_bytes(), b"mdat", &[0; 5000]].concat();
        let damaged_size = [&head[..], &3_u32.to_be_bytes(), b"mdat", &[7; 100]].concat();

        for extension in ["nev", "BRAW"] {
            assert_found(
                extension,
                &[
                    ("whole", &movie, Whole),
                    ("cut in the data", &movie[..movie.len() / 2], CutShort),
                    ("cut between boxes", &head, CutShort),
                    ("ending in zeros", &zero_tail, Unproven),
                    ("cut short of its zeros", &zero_tail[..5000], CutShort),
                    ("a damaged size", &damaged_size, CutShort),
                ],
            );
        }
        assert_eq!(found(&zero_tail, "mov"), CutShort);
    }

    fn packet(key: &[u8], value: &[u8]) -> Vec<u8> {
        let length = (value.len() as u32).to_be_bytes();
        [key, &[0x84], &length, value].concat()
    }

    fn partition(kind: u8, footer_offset: u64, index_bytes: u64) -> Vec<u8> {
        let key = [
            0x06, 0x0E, 0x2B, 0x34, 2, 5, 1, 1, 0x0D, 1, 2, 1, 1, kind, 4, 0,
        ];
        let mut value = vec![0; 88];
        value[24..32].copy_from_slice(&footer_offset.to_be_bytes());
        value[40..48].copy_from_slice(&index_bytes.to_be_bytes());
        packet(&key, &value)
    }

    fn essence(value: &[u8]) -> Vec<u8> {
        packet(
            &[
                0x06, 0x0E, 0x2B, 0x34, 1, 2, 1, 1, 0x0D, 1, 3, 1, 0x15, 1, 1, 0,
            ],
            value,
        )
    }

    fn random_index_pack() -> Vec<u8> {
        let mut pack = partition(0x11, 0, 0)[..16].to_vec();
        pack.extend([16]);
        pack.extend([0; 12]);
        pack.extend(33_u32.to_be_bytes());
        pack
    }

    struct Mxf {
        header_and_body: Vec<u8>,
        footer_offset: usize,
    }

    impl Mxf {
        fn new(states_its_footer: bool) -> Self {
            let body = essence(&[7; 6000]);
            let footer_offset = partition(0x02, 0, 0).len() + body.len();
            let stated = if states_its_footer { footer_offset } else { 0 };
            Self {
                header_and_body: [partition(0x02, stated as u64, 0), body].concat(),
                footer_offset,
            }
        }

        fn ending_with(&self, footer: &[Vec<u8>]) -> Vec<u8> {
            [self.header_and_body.clone(), footer.concat()].concat()
        }
    }

    #[test]
    fn an_mxf_file_is_whole_when_its_footer_leads_to_its_end() {
        let stated = Mxf::new(true);
        let footer = partition(0x04, stated.footer_offset as u64, 0);
        let padding = essence(&[0; 5000]);
        let file = stated.ending_with(&[footer.clone(), padding.clone(), random_index_pack()]);
        let run_in = [&[0; 8][..], &file].concat();
        let padded = stated.ending_with(&[footer.clone(), padding]);
        let without_pack = stated.ending_with(std::slice::from_ref(&footer));
        let index_missing = stated.ending_with(&[partition(0x04, 0, 500)]);
        let set_aside = [&stated.header_and_body[..], &[0; 5000]].concat();
        let mut damaged_offset = file.clone();
        damaged_offset[44..52].copy_from_slice(&u64::MAX.to_be_bytes());
        let mut damaged_length = file.clone();
        damaged_length[16] = 0x89;

        assert_found(
            "mxf",
            &[
                ("whole", &file, Whole),
                ("after a run-in", &run_in, Whole),
                ("ending in padding", &padded, Whole),
                ("cut after a footer packet", &without_pack, Whole),
                ("cut in the data", &file[..file.len() / 3], CutShort),
                ("cut before the footer", &stated.header_and_body, CutShort),
                ("cut in the padding", &padded[..padded.len() - 1], CutShort),
                ("cut before its index", &index_missing, CutShort),
                ("not yet written", &set_aside, CutShort),
                ("a damaged footer offset", &damaged_offset, CutShort),
                ("a damaged length", &damaged_length, CutShort),
                ("no header partition", &essence(&[7; 100]), CutShort),
            ],
        );
    }

    #[test]
    fn an_mxf_file_that_never_stated_its_footer_needs_an_index_pack_to_be_whole() {
        let open = Mxf::new(false);
        let footer = partition(0x04, open.footer_offset as u64, 0);
        let indexed = open.ending_with(&[footer.clone(), random_index_pack()]);

        let zero_tail = [&open.header_and_body[..], &[0; 5000]].concat();

        assert_found(
            "MXF",
            &[
                ("ending in zeros", &zero_tail, CutShort),
                ("with an index pack", &indexed, Whole),
                ("without one", &open.ending_with(&[footer]), Unproven),
                ("cut in the data", &indexed[..indexed.len() / 2], Unproven),
            ],
        );
    }

    fn block(kind: &[u8; 4], bytes: usize) -> Vec<u8> {
        let mut block = [&(bytes as u32).to_be_bytes()[..], kind].concat();
        block.resize(bytes, 7);
        block
    }

    #[test]
    fn a_red_clip_is_whole_when_it_ends_in_its_end_block() {
        let first = [block(b"RED1", 324), block(b"REDV", 6000)].concat();
        let clip = [&first[..], &block(b"REOB", 56)].concat();
        let set_aside = [&first[..], &[0; 5000]].concat();
        assert_found(
            "r3d",
            &[
                ("version 1", &clip, Whole),
                ("cut in the data", &first[..3000], CutShort),
                ("cut before the end block", &first, CutShort),
                ("not yet written", &set_aside, CutShort),
                ("an unknown header", &block(b"RED3", 6000), Unproven),
                ("too short for a header", &first[..5], Unproven),
                ("all zeros", &[0; 6000], CutShort),
            ],
        );

        let aligned = |kind, bytes| {
            let mut block = block(kind, bytes);
            block.resize(bytes.next_multiple_of(4096), 0);
            block
        };
        let first = [aligned(b"RED2", 1161), aligned(b"RDI\x01", 6000)].concat();
        let clip = [&first[..], &aligned(b"REOB", 1173)].concat();
        let mut damaged_size = clip.clone();
        damaged_size[first.len()..first.len() + 4].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_found(
            "R3D",
            &[
                ("version 2", &clip, Whole),
                ("cut in the data", &first[..5000], Unproven),
                ("cut before the end block", &first, Unproven),
                (
                    "cut in the end block",
                    &clip[..first.len() + 1000],
                    Unproven,
                ),
                (
                    "ending in zeros",
                    &[&first[..], &[0; 9000]].concat(),
                    CutShort,
                ),
                ("a damaged size", &damaged_size, Unproven),
            ],
        );
    }

    #[test]
    fn a_transport_stream_is_never_proven_whole_but_a_cut_packet_shows() {
        for (extension, packet_bytes, sync_at) in [("mts", 192, 4), ("M2TS", 188, 0)] {
            let mut packet = vec![7; packet_bytes];
            packet[sync_at] = 0x47;
            let stream = packet.repeat(40);
            let set_aside = [&stream[..], &vec![0; 40 * packet_bytes]].concat();

            assert_found(
                extension,
                &[
                    ("whole", &stream, Unproven),
                    (
                        "cut between packets",
                        &stream[..10 * packet_bytes],
                        Unproven,
                    ),
                    ("cut in a packet", &stream[..stream.len() / 2 + 1], CutShort),
                    ("cut in the first packet", &stream[..100], CutShort),
                    ("not yet written", &set_aside, CutShort),
                    ("no sync at the start", &stream[1..], Unproven),
                    ("all zeros", &[0; 6000], CutShort),
                ],
            );
        }
    }

    struct FirstBytes {
        file: File,
        length: u64,
    }

    impl Read for FirstBytes {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let left = self.length.saturating_sub(self.file.stream_position()?);
            (&mut self.file).take(left).read(buffer)
        }
    }

    impl Seek for FirstBytes {
        fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
            match from {
                SeekFrom::End(offset) => self
                    .file
                    .seek(SeekFrom::Start(self.length.saturating_add_signed(offset))),
                from => self.file.seek(from),
            }
        }
    }

    fn found_in_first(path: &Path, extension: &str, length: u64) -> Completeness {
        let file = File::open(path).unwrap();
        completeness_of(&mut FirstBytes { file, length }, extension).unwrap()
    }

    // What the check must say of a clip cut to `length`, having said `whole` of all of it.
    fn expected_of_a_cut(path: &Path, extension: &str, length: u64) -> Completeness {
        let mut head = [0; 8];
        File::open(path).unwrap().read_exact(&mut head).unwrap();
        match extension {
            // Both camera clips have 192-byte packets, and a cut between two does not show.
            "mts" | "m2ts" if length.is_multiple_of(192) => Unproven,
            "r3d" if head.ends_with(b"RED2") => Unproven,
            _ => CutShort,
        }
    }

    // Clips known to be broken are kept in folders of their own, named "cut-short".
    #[test]
    fn every_sample_clip_is_accepted_whole_and_never_taken_for_whole_cut_short() {
        let Some(folder) = std::env::var_os("PHOTORIG_VIDEO_SAMPLES") else {
            return;
        };
        let mut checked = 0;
        for path in files_below(vec![folder.into()]) {
            let extension = path
                .extension()
                .map(|extension| extension.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let is_clip =
                ["nev", "braw", "mxf", "r3d", "mts", "m2ts"].contains(&extension.as_str());
            if !is_clip
                || path
                    .components()
                    .any(|part| part.as_os_str() == "cut-short")
            {
                continue;
            }
            let length = fs::metadata(&path).unwrap().len();
            let whole = match extension.as_str() {
                "mts" | "m2ts" => Unproven,
                _ => Whole,
            };
            assert_eq!(found_in_first(&path, &extension, length), whole, "{path:?}");
            for percent in [25, 50, 90, 99] {
                let cut = length * percent / 100;
                assert_eq!(
                    found_in_first(&path, &extension, cut),
                    expected_of_a_cut(&path, &extension, cut),
                    "{path:?} cut at {percent} %"
                );
            }
            checked += 1;
        }
        assert!(checked > 0, "no clips found");
    }

    fn files_below(mut folders: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut files = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                match entry.path().is_dir() {
                    true => folders.push(entry.path()),
                    false => files.push(entry.path()),
                }
            }
        }
        files.sort();
        files
    }

    fn sample_files() -> Vec<PathBuf> {
        let folders: Vec<PathBuf> = ["PHOTORIG_SAMPLES", "PHOTORIG_RAW_SAMPLES"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .collect();
        files_below(folders)
    }

    // The GH5 states no length for its raw data, and a sidecar has no rule.
    fn states_its_end(name: &str, extension: &str) -> bool {
        !name.starts_with("DC-GH5") && !extension.eq_ignore_ascii_case("xmp")
    }

    fn check(name: &str, bytes: &[u8], extension: &str) {
        assert!(whole(bytes, extension), "{name} is refused whole");
        if !states_its_end(name, extension) {
            return;
        }
        let length = bytes.len();
        for cut in [length / 100, length / 10, length / 2, length * 9 / 10] {
            assert!(
                !whole(&bytes[..cut], extension),
                "{name} is accepted cut to {cut} of {length} bytes"
            );
        }
    }

    // A raw may give its JPEG a slot larger than the image; a JPEG file ends with the image.
    fn without_slot_padding(slot: &[u8]) -> &[u8] {
        let last_end = slot.windows(2).rposition(|pair| pair == [0xFF, 0xD9]);
        &slot[..last_end.unwrap() + 2]
    }

    // The JPEGs inside the raws are the only camera JPEGs among the samples.
    #[test]
    fn every_sample_is_accepted_whole_and_refused_cut_short() {
        for path in sample_files() {
            let bytes = fs::read(&path).unwrap();
            let name = path.file_name().unwrap().to_string_lossy();
            let extension = path.extension().unwrap().to_string_lossy();
            check(&name, &bytes, &extension);
            let previews = RawInfo::from_bytes(&bytes).map(|info| info.previews);
            for preview in previews.unwrap_or_default() {
                if preview.format == PreviewFormat::Jpeg {
                    let slot = preview.slice(&bytes).unwrap();
                    check(&name, without_slot_padding(slot), "jpg");
                }
            }
        }
    }
}
