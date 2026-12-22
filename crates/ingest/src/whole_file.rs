use std::io::{self, Read, Seek, SeekFrom};

use photorig_preview::data_end;

// Above the zeros that Sony bodies pad a raw with, up to 3.6 KiB in the samples.
const TAIL_BYTES: u64 = 4096;
// ISO/IEC 14496-12 §4.2: a box is a 32-bit size and a type; size 1 puts a 64-bit size after them.
const BOX_HEADER_BYTES: u64 = 8;
const LONG_BOX_HEADER_BYTES: u64 = 16;
const SIZE_FOLLOWS: u64 = 1;
// ISO/IEC 14496-12 §8.1.2: what these hold is padding; Nikon bodies end a clip with zeros in one.
const PADDING_BOXES: [&[u8; 4]; 2] = [b"free", b"skip"];
// Microsoft RIFF: "RIFF", then the number of bytes that follow those eight.
const RIFF_HEADER_BYTES: u64 = 8;
// The RAF header: a magic, then at 84 the offsets and lengths of its JPEG, CFA header and CFA.
const RAF_MAGIC: &[u8; 15] = b"FUJIFILMCCD-RAW";
const RAF_PARTS_OFFSET: u64 = 84;
const RAF_PARTS: usize = 3;

/// What a format says about where its files end.
enum End {
    // A JPEG or TIFF based file holds every picture it points at.
    OfItsPictures,
    // A box file is made of whole boxes, these among them.
    OfItsBoxes(&'static [&'static [u8; 4]]),
    OfItsRiffChunk,
    OfItsRafParts,
    Unsaid,
}

impl End {
    fn of(extension: &str) -> Self {
        match extension.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" | "tif" | "tiff" | "arw" | "cr2" | "dng" | "nef" | "nrw" | "orf"
            | "pef" | "rw2" | "srw" => Self::OfItsPictures,
            "cr3" | "crm" | "m4v" | "mov" | "mp4" => Self::OfItsBoxes(&[b"moov", b"mdat"]),
            "heic" | "heif" | "hif" => Self::OfItsBoxes(&[b"meta", b"mdat"]),
            "wav" | "avi" => Self::OfItsRiffChunk,
            "raf" => Self::OfItsRafParts,
            _ => Self::Unsaid,
        }
    }
}

/// Whether a file that has stopped changing holds everything its format says it should.
///
/// A file ending in zeros is taken for one whose full size was set aside before it was written,
/// unless they are the padding its boxes end with.
pub(crate) fn is_whole(file: &mut (impl Read + Seek), extension: &str) -> io::Result<bool> {
    let length = file.seek(SeekFrom::End(0))?;
    if length == 0 {
        return Ok(false);
    }
    match End::of(extension) {
        End::OfItsBoxes(required) => holds_whole_boxes(file, length, required),
        _ if ends_in_zeros(file, length)? => Ok(false),
        End::OfItsPictures => holds_its_pictures(file, length),
        End::OfItsRiffChunk => holds_its_riff_chunk(file, length),
        End::OfItsRafParts => holds_its_raf_parts(file, length),
        End::Unsaid => Ok(true),
    }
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
) -> io::Result<bool> {
    let mut missing = required.to_vec();
    let mut position = 0;
    let mut ends_in_padding = false;
    while position < length {
        let Some((kind, size)) = read_box_header(file, position, length)? else {
            return Ok(false);
        };
        missing.retain(|wanted| **wanted != kind);
        ends_in_padding = PADDING_BOXES.contains(&&kind);
        position = position.saturating_add(size);
    }
    let holds_its_boxes = position == length && missing.is_empty();
    Ok(holds_its_boxes && (ends_in_padding || !ends_in_zeros(file, length)?))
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
    use std::fs;
    use std::io::Cursor;
    use std::path::PathBuf;

    use photorig_preview::{PreviewFormat, RawInfo};

    use super::*;

    fn whole(bytes: &[u8], extension: &str) -> bool {
        is_whole(&mut Cursor::new(bytes), extension).unwrap()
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

    fn sample_files() -> Vec<PathBuf> {
        let mut folders: Vec<PathBuf> = ["PHOTORIG_SAMPLES", "PHOTORIG_RAW_SAMPLES"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .collect();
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
