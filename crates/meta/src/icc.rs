use crate::error::{MetaError, Result};
use crate::jpeg::{JpegSegment, MAX_SEGMENT_PAYLOAD_BYTES};

pub(crate) const ICC_APP2_SIGNATURE: &[u8] = b"ICC_PROFILE\x00";
pub(crate) const APP2_MARKER: u8 = 0xe2;
const CHUNK_HEADER_BYTES: usize = ICC_APP2_SIGNATURE.len() + 2;
const MAX_PROFILE_BYTES_PER_APP2: usize = MAX_SEGMENT_PAYLOAD_BYTES - CHUNK_HEADER_BYTES;
const MAX_CHUNKS: usize = u8::MAX as usize;
const PROFILE_HEADER_BYTES: usize = 128;
const FILE_SIGNATURE_OFFSET: usize = 36;
const FILE_SIGNATURE: &[u8] = b"acsp";
const TAG_TABLE_ENTRY_BYTES: usize = 12;
const DESCRIPTION_TAG: &[u8] = b"desc";
const TEXT_DESCRIPTION_TYPE: &[u8] = b"desc";
const MULTI_LOCALIZED_TYPE: &[u8] = b"mluc";
const SRGB_NAME: &str = "sRGB";

pub(crate) fn icc_app2_segments(profile: &[u8]) -> Result<Vec<JpegSegment>> {
    if profile.is_empty() {
        return Ok(Vec::new());
    }
    let chunks: Vec<&[u8]> = profile.chunks(MAX_PROFILE_BYTES_PER_APP2).collect();
    if chunks.len() > MAX_CHUNKS {
        return Err(MetaError::IccProfileTooLargeForJpeg {
            profile_bytes: profile.len(),
            limit_bytes: MAX_PROFILE_BYTES_PER_APP2 * MAX_CHUNKS,
        });
    }
    let chunk_count = chunks.len() as u8;
    Ok(chunks
        .into_iter()
        .zip(1..)
        .map(|(chunk, sequence_number)| app2_segment_around(chunk, sequence_number, chunk_count))
        .collect())
}

fn app2_segment_around(chunk: &[u8], sequence_number: u8, chunk_count: u8) -> JpegSegment {
    let mut payload = ICC_APP2_SIGNATURE.to_vec();
    payload.push(sequence_number);
    payload.push(chunk_count);
    payload.extend_from_slice(chunk);
    JpegSegment {
        marker: APP2_MARKER,
        payload,
    }
}

pub(crate) fn is_icc_app2(segment: &JpegSegment) -> bool {
    segment.marker == APP2_MARKER && segment.payload.starts_with(ICC_APP2_SIGNATURE)
}

pub(crate) fn joined_icc_profile(segments: &[JpegSegment]) -> Option<Vec<u8>> {
    let mut chunks: Vec<(u8, u8, &[u8])> = segments
        .iter()
        .filter(|segment| is_icc_app2(segment))
        .filter_map(|segment| chunk_of(&segment.payload))
        .collect();
    let chunk_count = chunks.first()?.1;
    chunks.sort_by_key(|(sequence_number, _, _)| *sequence_number);
    let is_complete_sequence = chunks.len() == usize::from(chunk_count)
        && chunks
            .iter()
            .zip(1..)
            .all(|((sequence_number, count, _), expected)| {
                *sequence_number == expected && *count == chunk_count
            });
    is_complete_sequence.then(|| {
        chunks
            .into_iter()
            .flat_map(|(_, _, bytes)| bytes.iter().copied())
            .collect()
    })
}

fn chunk_of(payload: &[u8]) -> Option<(u8, u8, &[u8])> {
    let [sequence_number, chunk_count] =
        *payload.get(ICC_APP2_SIGNATURE.len()..CHUNK_HEADER_BYTES)?
    else {
        return None;
    };
    Some((
        sequence_number,
        chunk_count,
        payload.get(CHUNK_HEADER_BYTES..)?,
    ))
}

pub fn icc_profile_is_srgb(profile: &[u8]) -> bool {
    profile_description(profile).is_some_and(|description| description.contains(SRGB_NAME))
}

fn profile_description(profile: &[u8]) -> Option<String> {
    let is_profile =
        profile.get(FILE_SIGNATURE_OFFSET..FILE_SIGNATURE_OFFSET + 4)? == FILE_SIGNATURE;
    if !is_profile {
        return None;
    }
    let tag_count = be_u32(profile, PROFILE_HEADER_BYTES)? as usize;
    (0..tag_count)
        .map(|index| PROFILE_HEADER_BYTES + 4 + index * TAG_TABLE_ENTRY_BYTES)
        .find(|entry| profile.get(*entry..entry + 4) == Some(DESCRIPTION_TAG))
        .and_then(|entry| tag_data(profile, entry))
        .and_then(description_text)
}

fn tag_data(profile: &[u8], table_entry: usize) -> Option<&[u8]> {
    let offset = be_u32(profile, table_entry + 4)? as usize;
    let length = be_u32(profile, table_entry + 8)? as usize;
    profile.get(offset..offset.checked_add(length)?)
}

fn description_text(data: &[u8]) -> Option<String> {
    match data.get(..4)? {
        signature if signature == TEXT_DESCRIPTION_TYPE => ascii_description(data),
        signature if signature == MULTI_LOCALIZED_TYPE => first_localized_description(data),
        _ => None,
    }
}

fn ascii_description(data: &[u8]) -> Option<String> {
    let length = be_u32(data, 8)? as usize;
    let text = data.get(12..12usize.checked_add(length)?)?;
    Some(String::from_utf8_lossy(text).into_owned())
}

fn first_localized_description(data: &[u8]) -> Option<String> {
    let first_record = 16;
    let length = be_u32(data, first_record + 4)? as usize;
    let offset = be_u32(data, first_record + 8)? as usize;
    let utf16_bytes = data.get(offset..offset.checked_add(length)?)?;
    let units: Vec<u16> = utf16_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_be_bytes(*pair))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn be_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    let word = bytes.get(offset..offset.checked_add(4)?)?;
    Some(u32::from_be_bytes(word.try_into().ok()?))
}

#[cfg(test)]
pub(crate) mod tests_support {
    pub fn profile_described_as(description: &str, version_four: bool) -> Vec<u8> {
        let data = match version_four {
            true => localized_description(description),
            false => ascii_description(description),
        };
        let table_end = 128 + 4 + 12;
        let mut profile = vec![0u8; 128];
        profile[36..40].copy_from_slice(b"acsp");
        profile.extend_from_slice(&1u32.to_be_bytes());
        profile.extend_from_slice(b"desc");
        profile.extend_from_slice(&(table_end as u32).to_be_bytes());
        profile.extend_from_slice(&(data.len() as u32).to_be_bytes());
        profile.extend_from_slice(&data);
        profile
    }

    fn ascii_description(description: &str) -> Vec<u8> {
        let mut data = b"desc\0\0\0\0".to_vec();
        data.extend_from_slice(&(description.len() as u32 + 1).to_be_bytes());
        data.extend_from_slice(description.as_bytes());
        data.push(0);
        data
    }

    fn localized_description(description: &str) -> Vec<u8> {
        let utf16: Vec<u8> = description
            .encode_utf16()
            .flat_map(|unit| unit.to_be_bytes())
            .collect();
        let mut data = b"mluc\0\0\0\0".to_vec();
        data.extend_from_slice(&1u32.to_be_bytes());
        data.extend_from_slice(&12u32.to_be_bytes());
        data.extend_from_slice(b"enUS");
        data.extend_from_slice(&(utf16.len() as u32).to_be_bytes());
        data.extend_from_slice(&28u32.to_be_bytes());
        data.extend_from_slice(&utf16);
        data
    }
}

#[cfg(test)]
mod tests {
    use super::tests_support::profile_described_as;
    use super::*;

    fn profile_of(length: usize) -> Vec<u8> {
        (0..length).map(|index| (index % 251) as u8).collect()
    }

    #[test]
    fn a_small_profile_is_one_chunk_numbered_one_of_one() {
        let segments = icc_app2_segments(&profile_of(1000)).unwrap();

        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].marker, APP2_MARKER);
        assert_eq!(&segments[0].payload[12..14], [1, 1]);
    }

    #[test]
    fn a_large_profile_is_split_into_numbered_chunks_that_join_back_verbatim() {
        let profile = profile_of(MAX_PROFILE_BYTES_PER_APP2 * 2 + 5);

        let segments = icc_app2_segments(&profile).unwrap();

        let numbering: Vec<(u8, u8)> = segments
            .iter()
            .map(|segment| (segment.payload[12], segment.payload[13]))
            .collect();
        assert_eq!(numbering, [(1, 3), (2, 3), (3, 3)]);
        assert!(
            segments
                .iter()
                .all(|segment| segment.payload.len() <= MAX_SEGMENT_PAYLOAD_BYTES)
        );
        assert_eq!(joined_icc_profile(&segments), Some(profile));
    }

    #[test]
    fn chunks_found_out_of_order_still_join_in_sequence() {
        let profile = profile_of(MAX_PROFILE_BYTES_PER_APP2 + 10);
        let mut segments = icc_app2_segments(&profile).unwrap();
        segments.reverse();

        assert_eq!(joined_icc_profile(&segments), Some(profile));
    }

    #[test]
    fn a_profile_with_a_missing_chunk_is_not_joined() {
        let mut segments = icc_app2_segments(&profile_of(MAX_PROFILE_BYTES_PER_APP2 * 2)).unwrap();
        segments.remove(0);

        assert_eq!(joined_icc_profile(&segments), None);
    }

    #[test]
    fn chunks_that_disagree_about_the_count_are_not_joined() {
        let mut segments = icc_app2_segments(&profile_of(MAX_PROFILE_BYTES_PER_APP2 * 2)).unwrap();
        segments[1].payload[13] = 3;

        assert_eq!(joined_icc_profile(&segments), None);
    }

    #[test]
    fn a_file_without_chunks_has_no_profile_and_an_empty_profile_writes_none() {
        assert_eq!(joined_icc_profile(&[]), None);
        assert!(icc_app2_segments(&[]).unwrap().is_empty());
    }

    #[test]
    fn a_profile_too_large_for_two_hundred_fifty_five_chunks_is_refused() {
        let too_large = vec![0u8; MAX_PROFILE_BYTES_PER_APP2 * MAX_CHUNKS + 1];

        let failure = icc_app2_segments(&too_large).unwrap_err();

        assert!(matches!(
            failure,
            MetaError::IccProfileTooLargeForJpeg { .. }
        ));
    }

    #[test]
    fn srgb_is_recognised_in_version_two_and_version_four_descriptions() {
        assert!(icc_profile_is_srgb(&profile_described_as(
            "sRGB IEC61966-2.1",
            false
        )));
        assert!(icc_profile_is_srgb(&profile_described_as("sRGB2014", true)));
    }

    #[test]
    fn other_spaces_and_unreadable_profiles_are_not_srgb() {
        assert!(!icc_profile_is_srgb(&profile_described_as(
            "Adobe RGB (1998)",
            false
        )));
        assert!(!icc_profile_is_srgb(&profile_described_as(
            "Display P3",
            true
        )));
        assert!(!icc_profile_is_srgb(b"not a profile"));
    }
}
