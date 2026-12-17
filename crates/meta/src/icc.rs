use crate::error::{MetaError, Result};
use crate::jpeg::{JpegSegment, MAX_SEGMENT_PAYLOAD_BYTES};

// ICC.1:2010: JPEG APP2 chunks carry ICC_PROFILE\0, a one-based number and the chunk count.
pub(crate) const ICC_APP2_SIGNATURE: &[u8] = b"ICC_PROFILE\x00";
pub(crate) const APP2_MARKER: u8 = 0xe2;
const CHUNK_NUMBERING_BYTES: usize = 2;
const CHUNK_HEADER_BYTES: usize = ICC_APP2_SIGNATURE.len() + CHUNK_NUMBERING_BYTES;
const MAX_PROFILE_BYTES_PER_APP2: usize = MAX_SEGMENT_PAYLOAD_BYTES - CHUNK_HEADER_BYTES;
const MAX_CHUNKS: usize = u8::MAX as usize;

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
    debug_assert!(chunk.len() <= MAX_PROFILE_BYTES_PER_APP2);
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

#[cfg(test)]
mod tests {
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
}
