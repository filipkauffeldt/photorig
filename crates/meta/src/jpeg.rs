use std::borrow::Cow;
use std::io::{Read, Write};

use crate::error::{MetaError, Result};
use crate::exif::EXIF_APP1_SIGNATURE;
use crate::icc::{icc_app2_segments, is_icc_app2, joined_icc_profile};
use crate::iim::{ImageResource, PHOTOSHOP_SIGNATURE};
use crate::xmp::{parse_xmp, serialize_packet};

pub const XMP_APP1_SIGNATURE: &[u8] = b"http://ns.adobe.com/xap/1.0/\x00";
// ITU-T T.81 Annex B: marker codes; a segment length counts itself, TEM and RST0–7 have none.
pub(crate) const MARKER_PREFIX: u8 = 0xff;
const SOI_MARKER: u8 = 0xd8;
pub(crate) const EOI_MARKER: u8 = 0xd9;
pub(crate) const SOS_MARKER: u8 = 0xda;
const APP0_MARKER: u8 = 0xe0;
pub(crate) const APP1_MARKER: u8 = 0xe1;
const APP13_MARKER: u8 = 0xed;
const TEM_MARKER: u8 = 0x01;
const FIRST_RESTART_MARKER: u8 = 0xd0;
const LAST_RESTART_MARKER: u8 = 0xd7;
pub(crate) const SEGMENT_LENGTH_FIELD_BYTES: u16 = 2;
// Adobe Photoshop file formats: resource 0x0404 carries the IPTC-IIM block, 0x0425 its digest.
const IPTC_RESOURCE_ID: u16 = 0x0404;
const IPTC_DIGEST_RESOURCE_ID: u16 = 0x0425;
pub(crate) const MAX_SEGMENT_PAYLOAD_BYTES: usize =
    u16::MAX as usize - SEGMENT_LENGTH_FIELD_BYTES as usize;
const MAX_XMP_PACKET_BYTES: usize = MAX_SEGMENT_PAYLOAD_BYTES - XMP_APP1_SIGNATURE.len();
const MAX_IRB_BYTES_PER_APP13: usize = (MAX_SEGMENT_PAYLOAD_BYTES - PHOTOSHOP_SIGNATURE.len()) & !1;
const READ_CHUNK: usize = 64 * 1024;
const LONGEST_SIGNATURE_BYTES: usize = XMP_APP1_SIGNATURE.len();
const _: () = assert!(PHOTOSHOP_SIGNATURE.len() <= LONGEST_SIGNATURE_BYTES);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegSegment {
    pub marker: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JpegSegments {
    pub segments: Vec<JpegSegment>,
    pub ended_at_eoi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JpegMetadataEmbed {
    pub xmp_packet: Vec<u8>,
    pub iim_block: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct JpegCameraEmbed<'a> {
    pub exif_tiff: Option<&'a [u8]>,
    pub icc_profile: Option<&'a [u8]>,
}

impl JpegSegments {
    pub fn exif_tiff(&self) -> Option<&[u8]> {
        self.segments
            .iter()
            .find(|segment| is_exif_app1(segment))
            .map(|segment| &segment.payload[EXIF_APP1_SIGNATURE.len()..])
    }

    pub fn icc_profile(&self) -> Option<Vec<u8>> {
        joined_icc_profile(&self.segments)
    }

    pub fn xmp_packet(&self) -> Option<&[u8]> {
        self.segments
            .iter()
            .find(|segment| is_xmp_app1(segment))
            .map(|segment| &segment.payload[XMP_APP1_SIGNATURE.len()..])
    }

    pub fn photoshop_resources(&self) -> Result<Vec<ImageResource>> {
        let joined_resource_blocks: Vec<u8> = self
            .segments
            .iter()
            .filter(|segment| is_app13(segment))
            .flat_map(|segment| segment.payload[PHOTOSHOP_SIGNATURE.len()..].iter().copied())
            .collect();
        crate::iim::parse_irb(&joined_resource_blocks)
    }
}

pub fn read_jpeg_segments<R: Read>(source: R) -> Result<JpegSegments> {
    read_header_segments(source, PayloadsKept::Every)
}

pub(crate) fn read_jpeg_metadata_segments<R: Read>(source: R) -> Result<JpegSegments> {
    read_header_segments(source, PayloadsKept::XmpAndPhotoshopOnly)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PayloadsKept {
    Every,
    XmpAndPhotoshopOnly,
}

fn read_header_segments<R: Read>(mut source: R, kept: PayloadsKept) -> Result<JpegSegments> {
    let mut magic = [0u8; 2];
    read_exact(&mut source, &mut magic)?;
    if magic != [MARKER_PREFIX, SOI_MARKER] {
        return Err(MetaError::JpegCorrupt(
            "the file does not start with a JPEG SOI marker".to_owned(),
        ));
    }
    let mut segments = Vec::new();
    let mut ended_at_eoi = false;
    loop {
        let marker = read_marker(&mut source)?;
        if marker == EOI_MARKER {
            ended_at_eoi = true;
            break;
        }
        if is_parameterless_marker(marker) {
            continue;
        }
        let is_scan_header = marker == SOS_MARKER;
        if is_scan_header && kept == PayloadsKept::XmpAndPhotoshopOnly {
            break;
        }
        segments.extend(read_segment(&mut source, marker, kept)?);
        if is_scan_header {
            break;
        }
    }
    Ok(JpegSegments {
        segments,
        ended_at_eoi,
    })
}

pub fn embed_metadata<R: Read, W: Write>(
    source: R,
    sink: W,
    embed: &JpegMetadataEmbed,
) -> Result<u64> {
    embed_metadata_with_camera_parts(source, sink, embed, &JpegCameraEmbed::default())
}

pub fn embed_metadata_with_camera_parts<R: Read, W: Write>(
    mut source: R,
    sink: W,
    embed: &JpegMetadataEmbed,
    camera_parts: &JpegCameraEmbed<'_>,
) -> Result<u64> {
    let header = read_jpeg_segments(&mut source)?;
    let new_segments = NewSegments {
        exif: exif_segment_for(camera_parts),
        icc: icc_segments_for(camera_parts)?,
        xmp: xmp_segment_for(&embed.xmp_packet)?,
        photoshop: photoshop_segments_for(&header, &embed.iim_block)?,
    };
    let segments_in_file_order = place_metadata_segments(&header.segments, &new_segments);
    let mut sink = CountingSink::new(sink);
    sink.write_all(&[MARKER_PREFIX, SOI_MARKER])?;
    for segment in segments_in_file_order {
        write_segment(&mut sink, segment)?;
    }
    if header.ended_at_eoi {
        sink.write_all(&[MARKER_PREFIX, EOI_MARKER])?;
    }
    stream_remaining(&mut source, &mut sink)?;
    let bytes_written = sink.bytes_written;
    sink.inner.flush()?;
    Ok(bytes_written)
}

struct NewSegments {
    exif: Option<JpegSegment>,
    icc: Option<Vec<JpegSegment>>,
    xmp: JpegSegment,
    photoshop: Vec<JpegSegment>,
}

fn exif_segment_for(camera_parts: &JpegCameraEmbed<'_>) -> Option<JpegSegment> {
    camera_parts.exif_tiff.map(|tiff| {
        let mut payload = EXIF_APP1_SIGNATURE.to_vec();
        payload.extend_from_slice(tiff);
        JpegSegment {
            marker: APP1_MARKER,
            payload,
        }
    })
}

fn icc_segments_for(camera_parts: &JpegCameraEmbed<'_>) -> Result<Option<Vec<JpegSegment>>> {
    camera_parts.icc_profile.map(icc_app2_segments).transpose()
}

fn xmp_segment_for(xmp_packet: &[u8]) -> Result<JpegSegment> {
    let packet_that_fits = xmp_packet_that_fits_one_segment(xmp_packet)?;
    let mut payload = XMP_APP1_SIGNATURE.to_vec();
    payload.extend_from_slice(&packet_that_fits);
    Ok(JpegSegment {
        marker: APP1_MARKER,
        payload,
    })
}

fn xmp_packet_that_fits_one_segment(xmp_packet: &[u8]) -> Result<Cow<'_, [u8]>> {
    if xmp_packet.len() <= MAX_XMP_PACKET_BYTES {
        return Ok(Cow::Borrowed(xmp_packet));
    }
    let too_large = || MetaError::XmpPacketTooLargeForJpeg {
        packet_bytes: xmp_packet.len(),
        limit_bytes: MAX_XMP_PACKET_BYTES,
    };
    let text = std::str::from_utf8(xmp_packet).map_err(|_| too_large())?;
    let document = parse_xmp(text).map_err(|_| too_large())?;
    let compact = serialize_packet(&document.without_indentation()).into_bytes();
    match compact.len() <= MAX_XMP_PACKET_BYTES {
        true => Ok(Cow::Owned(compact)),
        false => Err(MetaError::XmpPacketTooLargeForJpeg {
            packet_bytes: compact.len(),
            limit_bytes: MAX_XMP_PACKET_BYTES,
        }),
    }
}

fn photoshop_segments_for(header: &JpegSegments, iim_block: &[u8]) -> Result<Vec<JpegSegment>> {
    let mut resources = vec![crate::iim::iim_resource(iim_block)];
    resources.extend(preserved_photoshop_resources(header)?);
    Ok(split_into_app13_segments(&resources))
}

fn split_into_app13_segments(resources: &[ImageResource]) -> Vec<JpegSegment> {
    let mut blocks: Vec<Vec<u8>> = Vec::new();
    let mut current_block: Vec<u8> = Vec::new();
    for resource in resources {
        let encoded = crate::iim::encode_irb(std::slice::from_ref(resource));
        let starts_a_new_block = current_block.len() + encoded.len() > MAX_IRB_BYTES_PER_APP13;
        if starts_a_new_block && !current_block.is_empty() {
            blocks.push(std::mem::take(&mut current_block));
        }
        let mut pieces = encoded.chunks(MAX_IRB_BYTES_PER_APP13).peekable();
        while let Some(piece) = pieces.next() {
            current_block.extend_from_slice(piece);
            if pieces.peek().is_some() {
                blocks.push(std::mem::take(&mut current_block));
            }
        }
    }
    if !current_block.is_empty() {
        blocks.push(current_block);
    }
    blocks.into_iter().map(app13_segment_around).collect()
}

fn app13_segment_around(resource_block: Vec<u8>) -> JpegSegment {
    debug_assert!(resource_block.len() <= MAX_IRB_BYTES_PER_APP13);
    let mut payload = PHOTOSHOP_SIGNATURE.to_vec();
    payload.extend(resource_block);
    JpegSegment {
        marker: APP13_MARKER,
        payload,
    }
}

fn place_metadata_segments<'a>(
    existing: &'a [JpegSegment],
    new_segments: &'a NewSegments,
) -> Vec<&'a JpegSegment> {
    let placements = placements_in_order(existing, new_segments);
    let mut placed = Vec::with_capacity(existing.len() + placements.len());
    for index in 0..=existing.len() {
        for placement in placements
            .iter()
            .filter(|placement| placement.anchor == index)
        {
            placed.extend(&placement.segments);
        }
        match existing.get(index) {
            Some(segment) if is_kept(segment, new_segments) => placed.push(segment),
            _ => {}
        }
    }
    placed
}

struct Placement<'a> {
    anchor: usize,
    segments: Vec<&'a JpegSegment>,
}

fn placements_in_order<'a>(
    existing: &[JpegSegment],
    new_segments: &'a NewSegments,
) -> Vec<Placement<'a>> {
    let (xmp_anchor, photoshop_anchor) = metadata_anchors(existing);
    let exif_anchor = exif_anchor(existing);
    let mut placements = Vec::new();
    if let Some(exif) = &new_segments.exif {
        placements.push(Placement {
            anchor: exif_anchor,
            segments: vec![exif],
        });
    }
    if let Some(icc) = &new_segments.icc {
        placements.push(Placement {
            anchor: icc_anchor(existing, new_segments.exif.is_some(), exif_anchor),
            segments: icc.iter().collect(),
        });
    }
    placements.push(Placement {
        anchor: xmp_anchor,
        segments: vec![&new_segments.xmp],
    });
    placements.push(Placement {
        anchor: photoshop_anchor,
        segments: new_segments.photoshop.iter().collect(),
    });
    placements
}

fn is_kept(segment: &JpegSegment, new_segments: &NewSegments) -> bool {
    let replaced = is_xmp_app1(segment)
        || is_app13(segment)
        || (new_segments.exif.is_some() && is_exif_app1(segment))
        || (new_segments.icc.is_some() && is_icc_app2(segment));
    !replaced
}

fn exif_anchor(existing: &[JpegSegment]) -> usize {
    existing
        .iter()
        .position(is_exif_app1)
        .unwrap_or_else(|| count_leading_segments(existing, is_jfif_app0))
}

fn icc_anchor(existing: &[JpegSegment], exif_is_new: bool, exif_anchor: usize) -> usize {
    if exif_is_new {
        return exif_anchor;
    }
    existing.iter().position(is_icc_app2).unwrap_or_else(|| {
        count_leading_segments(existing, |segment| {
            is_jfif_app0(segment) || is_exif_app1(segment)
        })
    })
}

fn metadata_anchors(existing: &[JpegSegment]) -> (usize, usize) {
    let xmp_position = existing.iter().position(is_xmp_app1);
    let photoshop_position = existing.iter().position(is_app13);
    match (xmp_position, photoshop_position) {
        (Some(xmp), Some(photoshop)) => (xmp, photoshop),
        (Some(xmp), None) => (xmp, xmp),
        (None, Some(photoshop)) => (photoshop, photoshop),
        (None, None) => {
            let after_camera_headers = count_leading_segments(existing, is_camera_header);
            (after_camera_headers, after_camera_headers)
        }
    }
}

fn is_camera_header(segment: &JpegSegment) -> bool {
    is_jfif_app0(segment) || is_exif_app1(segment) || is_icc_app2(segment)
}

fn count_leading_segments(
    segments: &[JpegSegment],
    is_wanted: impl Fn(&JpegSegment) -> bool,
) -> usize {
    segments
        .iter()
        .take_while(|segment| is_wanted(segment))
        .count()
}

fn preserved_photoshop_resources(header: &JpegSegments) -> Result<Vec<ImageResource>> {
    Ok(header
        .photoshop_resources()?
        .into_iter()
        .filter(|resource| {
            resource.id != IPTC_RESOURCE_ID && resource.id != IPTC_DIGEST_RESOURCE_ID
        })
        .collect())
}

fn read_marker<R: Read>(source: &mut R) -> Result<u8> {
    let mut byte = [0u8; 1];
    read_exact(source, &mut byte)?;
    if byte[0] != MARKER_PREFIX {
        return Err(MetaError::jpeg_corrupt(format!(
            "expected a JPEG marker, found byte {:#04x}",
            byte[0]
        )));
    }
    loop {
        read_exact(source, &mut byte)?;
        if byte[0] != MARKER_PREFIX {
            return Ok(byte[0]);
        }
    }
}

fn read_segment<R: Read>(
    source: &mut R,
    marker: u8,
    kept: PayloadsKept,
) -> Result<Option<JpegSegment>> {
    let payload_length = read_payload_length(source, marker)?;
    match kept {
        PayloadsKept::Every => read_payload(source, marker, payload_length).map(Some),
        PayloadsKept::XmpAndPhotoshopOnly => {
            read_payload_when_xmp_or_photoshop(source, marker, payload_length)
        }
    }
}

fn read_payload_length<R: Read>(source: &mut R, marker: u8) -> Result<usize> {
    let mut length_bytes = [0u8; 2];
    read_exact(source, &mut length_bytes)?;
    let length = u16::from_be_bytes(length_bytes);
    if length < SEGMENT_LENGTH_FIELD_BYTES {
        return Err(MetaError::jpeg_corrupt(format!(
            "segment {marker:#04x} declares length {length}"
        )));
    }
    Ok(usize::from(length - SEGMENT_LENGTH_FIELD_BYTES))
}

fn read_payload<R: Read>(source: &mut R, marker: u8, payload_length: usize) -> Result<JpegSegment> {
    let mut payload = vec![0u8; payload_length];
    read_exact(source, &mut payload)?;
    Ok(JpegSegment { marker, payload })
}

fn read_payload_when_xmp_or_photoshop<R: Read>(
    source: &mut R,
    marker: u8,
    payload_length: usize,
) -> Result<Option<JpegSegment>> {
    let signature = match marker {
        APP1_MARKER => XMP_APP1_SIGNATURE,
        APP13_MARKER => PHOTOSHOP_SIGNATURE,
        _ => return skip_payload(source, payload_length).map(|()| None),
    };
    if payload_length < signature.len() {
        return skip_payload(source, payload_length).map(|()| None);
    }
    let mut prefix_storage = [0u8; LONGEST_SIGNATURE_BYTES];
    let prefix = &mut prefix_storage[..signature.len()];
    read_exact(source, prefix)?;
    if prefix != signature {
        return skip_payload(source, payload_length - signature.len()).map(|()| None);
    }
    let mut payload = Vec::with_capacity(payload_length);
    payload.extend_from_slice(prefix);
    payload.resize(payload_length, 0);
    read_exact(source, &mut payload[signature.len()..])?;
    Ok(Some(JpegSegment { marker, payload }))
}

fn skip_payload<R: Read>(source: &mut R, payload_length: usize) -> Result<()> {
    let skipped = std::io::copy(
        &mut source.by_ref().take(payload_length as u64),
        &mut std::io::sink(),
    )?;
    match skipped == payload_length as u64 {
        true => Ok(()),
        false => Err(truncated_header(
            "a segment ends before its declared length",
        )),
    }
}

fn is_parameterless_marker(marker: u8) -> bool {
    marker == TEM_MARKER || (FIRST_RESTART_MARKER..=LAST_RESTART_MARKER).contains(&marker)
}

fn write_segment<W: Write>(sink: &mut CountingSink<W>, segment: &JpegSegment) -> Result<()> {
    let length = segment_length_field(segment)?;
    sink.write_all(&[MARKER_PREFIX, segment.marker])?;
    sink.write_all(&length.to_be_bytes())?;
    sink.write_all(&segment.payload)?;
    Ok(())
}

fn segment_length_field(segment: &JpegSegment) -> Result<u16> {
    match segment.payload.len() <= MAX_SEGMENT_PAYLOAD_BYTES {
        true => Ok((segment.payload.len() + usize::from(SEGMENT_LENGTH_FIELD_BYTES)) as u16),
        false => Err(MetaError::JpegSegmentTooLarge {
            marker: segment.marker,
            payload_bytes: segment.payload.len(),
            limit_bytes: MAX_SEGMENT_PAYLOAD_BYTES,
        }),
    }
}

fn stream_remaining<R: Read, W: Write>(source: &mut R, sink: &mut CountingSink<W>) -> Result<()> {
    let mut buffer = vec![0u8; READ_CHUNK];
    loop {
        let read_length = source.read(&mut buffer)?;
        if read_length == 0 {
            return Ok(());
        }
        sink.write_all(&buffer[..read_length])?;
    }
}

fn read_exact<R: Read>(source: &mut R, buffer: &mut [u8]) -> Result<()> {
    source.read_exact(buffer).map_err(truncated_header)
}

fn truncated_header(detail: impl std::fmt::Display) -> MetaError {
    MetaError::jpeg_corrupt(format!("truncated while reading the JPEG header: {detail}"))
}

struct CountingSink<W: Write> {
    inner: W,
    bytes_written: u64,
}

impl<W: Write> CountingSink<W> {
    fn new(inner: W) -> Self {
        CountingSink {
            inner,
            bytes_written: 0,
        }
    }

    fn write_all(&mut self, buffer: &[u8]) -> Result<()> {
        self.inner.write_all(buffer)?;
        self.bytes_written += buffer.len() as u64;
        Ok(())
    }
}

fn is_xmp_app1(segment: &JpegSegment) -> bool {
    segment.marker == APP1_MARKER && segment.payload.starts_with(XMP_APP1_SIGNATURE)
}

fn is_jfif_app0(segment: &JpegSegment) -> bool {
    segment.marker == APP0_MARKER
}

fn is_exif_app1(segment: &JpegSegment) -> bool {
    segment.marker == APP1_MARKER && segment.payload.starts_with(EXIF_APP1_SIGNATURE)
}

fn is_app13(segment: &JpegSegment) -> bool {
    segment.marker == APP13_MARKER && segment.payload.starts_with(PHOTOSHOP_SIGNATURE)
}

#[cfg(test)]
pub(crate) mod tests_support {
    use super::*;

    pub fn sample_jpeg_bytes() -> Vec<u8> {
        sample_jpeg_with_xmp_packet(b"old packet")
    }

    pub fn sample_jpeg_with_xmp_packet(packet: &[u8]) -> Vec<u8> {
        let mut app1_payload = XMP_APP1_SIGNATURE.to_vec();
        app1_payload.extend_from_slice(packet);
        let mut jpeg = vec![0xff, 0xd8];
        push_segment(
            &mut jpeg,
            0xe0,
            b"JFIF\x00\x01\x02\x00\x00\x01\x00\x01\x00\x00",
        );
        push_segment(&mut jpeg, 0xe1, &app1_payload);
        push_segment(
            &mut jpeg,
            0xed,
            &build_app13(&[ImageResource {
                id: 0x0305,
                name: Vec::new(),
                data: vec![9, 9, 9, 9],
            }]),
        );
        push_segment(&mut jpeg, 0xdb, &[1, 2, 3, 4, 5]);
        push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0x12, 0x34, 0x56, 0x78, 0xff, 0xd9]);
        jpeg
    }

    pub const JFIF_APP0_PAYLOAD: &[u8] = b"JFIF\x00\x01\x02\x00\x00\x01\x00\x01\x00\x00";
    pub const EXIF_APP1_PAYLOAD: &[u8] = b"Exif\x00\x00II*\x00\x08\x00\x00\x00\x00\x00\x00\x00";
    pub const SCAN_AND_IMAGE_DATA: &[u8] = &[0x12, 0x34, 0x56, 0x78, 0xff, 0xd9];

    pub fn camera_jpeg_without_metadata() -> Vec<u8> {
        let mut jpeg = vec![0xff, 0xd8];
        push_segment(&mut jpeg, 0xe0, JFIF_APP0_PAYLOAD);
        push_segment(&mut jpeg, 0xe1, EXIF_APP1_PAYLOAD);
        push_segment(&mut jpeg, 0xdb, &[1, 2, 3, 4, 5]);
        push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(SCAN_AND_IMAGE_DATA);
        jpeg
    }

    pub fn build_app13(resources: &[ImageResource]) -> Vec<u8> {
        let mut payload = PHOTOSHOP_SIGNATURE.to_vec();
        payload.extend(crate::iim::encode_irb(resources));
        payload
    }

    pub fn push_segment(jpeg: &mut Vec<u8>, marker: u8, payload: &[u8]) {
        jpeg.push(0xff);
        jpeg.push(marker);
        let length = (payload.len() + 2) as u16;
        jpeg.extend_from_slice(&length.to_be_bytes());
        jpeg.extend_from_slice(payload);
    }

    pub fn without_xmp_app1(jpeg: &[u8]) -> Vec<u8> {
        let signature_position = jpeg
            .windows(XMP_APP1_SIGNATURE.len())
            .position(|window| window == XMP_APP1_SIGNATURE)
            .expect("the sample JPEG has an XMP APP1");
        let marker_position = signature_position - 4;
        let length_bytes = &jpeg[marker_position + 2..marker_position + 4];
        let segment_end =
            marker_position + 2 + u16::from_be_bytes([length_bytes[0], length_bytes[1]]) as usize;
        let mut stripped = Vec::new();
        stripped.extend_from_slice(&jpeg[..marker_position]);
        stripped.extend_from_slice(&jpeg[segment_end..]);
        stripped
    }
}

#[cfg(test)]
#[path = "jpeg_safety_tests.rs"]
mod safety_tests;

#[cfg(test)]
#[path = "jpeg_camera_parts_tests.rs"]
mod camera_parts_tests;

#[cfg(test)]
#[path = "jpeg_metadata_reading_tests.rs"]
mod metadata_reading_tests;

#[cfg(test)]
mod tests {
    use super::tests_support as support;
    use super::*;
    use crate::xmp::{PhotoMetadata, packet_for, parse_xmp, read_metadata};
    use photorig_core::MetadataFields;

    fn sample_jpeg() -> Vec<u8> {
        support::sample_jpeg_bytes()
    }

    fn embed_for(jpeg: &[u8]) -> (Vec<u8>, JpegMetadataEmbed) {
        let mut metadata = PhotoMetadata::default();
        metadata.fields.city = Some("Göteborg".to_owned());
        let embed = JpegMetadataEmbed {
            xmp_packet: packet_for(&metadata).into_bytes(),
            iim_block: crate::iim::encode_iim(&metadata.fields).unwrap(),
        };
        let mut sink = Vec::new();
        let bytes_written = embed_metadata(&mut &jpeg[..], &mut sink, &embed).unwrap();
        assert_eq!(bytes_written as usize, sink.len());
        (sink, embed)
    }

    #[test]
    fn embeds_the_xmp_and_iim_and_leaves_every_other_segment_byte_identical() {
        let jpeg = sample_jpeg();
        let (embedded, embed) = embed_for(&jpeg);
        let segments = read_jpeg_segments(&mut &embedded[..]).unwrap();
        let xmp_packet = segments.xmp_packet().unwrap();
        assert_eq!(xmp_packet, embed.xmp_packet.as_slice());
        let resources = segments.photoshop_resources().unwrap();
        assert_eq!(resources.len(), 2);
        assert!(resources.iter().any(|resource| resource.id == 0x0305));
        let mut iim_fields = MetadataFields::default();
        for resource in crate::iim::iptc_resources(&resources) {
            iim_fields = crate::iim::decode_iim(resource).unwrap();
        }
        assert_eq!(iim_fields.city.as_deref(), Some("Göteborg"));
        let original = read_jpeg_segments(&mut &jpeg[..]).unwrap();
        let preserved_markers: Vec<u8> = segments
            .segments
            .iter()
            .map(|segment| segment.marker)
            .collect();
        assert_eq!(preserved_markers, vec![0xe0, 0xe1, 0xed, 0xdb, 0xda]);
        for (original_segment, embedded_segment) in original
            .segments
            .iter()
            .zip(segments.segments.iter())
            .filter(|(original, _)| original.marker == 0xe0 || original.marker == 0xdb)
        {
            assert_eq!(original_segment.payload, embedded_segment.payload);
        }
        assert_eq!(
            &embedded[embedded.len() - 6..],
            &[0x12, 0x34, 0x56, 0x78, 0xff, 0xd9]
        );
    }

    #[test]
    fn an_old_xmp_app1_and_iim_are_replaced_not_duplicated() {
        let jpeg = sample_jpeg();
        let (embedded, _) = embed_for(&jpeg);
        let segments = read_jpeg_segments(&mut &embedded[..]).unwrap();
        assert_eq!(
            segments
                .segments
                .iter()
                .filter(|segment| is_xmp_app1(segment))
                .count(),
            1
        );
        assert_eq!(
            segments
                .segments
                .iter()
                .filter(|segment| is_app13(segment))
                .count(),
            1
        );
        assert!(!segments.xmp_packet().unwrap().starts_with(b"old packet"));
    }

    #[test]
    fn a_jpeg_without_any_metadata_still_gets_the_new_segments() {
        let mut jpeg = vec![0xff, 0xd8];
        support::push_segment(&mut jpeg, 0xe0, b"JFIF\x00");
        support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xaa, 0xbb, 0xff, 0xd9]);
        let (embedded, embed) = embed_for(&jpeg);
        let segments = read_jpeg_segments(&mut &embedded[..]).unwrap();
        assert_eq!(segments.xmp_packet().unwrap(), embed.xmp_packet.as_slice());
        assert_eq!(&embedded[embedded.len() - 4..], &[0xaa, 0xbb, 0xff, 0xd9]);
    }

    #[test]
    fn a_jpeg_ending_before_sos_streams_the_trailing_bytes() {
        let mut jpeg = vec![0xff, 0xd8];
        support::push_segment(&mut jpeg, 0xe0, b"JFIF\x00");
        jpeg.extend_from_slice(&[0xff, 0xd9, 0x00, 0x11]);
        let mut sink = Vec::new();
        let embed = JpegMetadataEmbed {
            xmp_packet: packet_for(&PhotoMetadata::default()).into_bytes(),
            iim_block: Vec::new(),
        };
        embed_metadata(&mut &jpeg[..], &mut sink, &embed).unwrap();
        assert_eq!(&sink[sink.len() - 4..], &[0xff, 0xd9, 0x00, 0x11]);
    }

    #[test]
    fn a_non_jpeg_is_rejected() {
        let failure = read_jpeg_segments(&mut &b"BM\x00\x00"[..]);
        assert!(matches!(failure.unwrap_err(), MetaError::JpegCorrupt(_)));
    }

    #[test]
    fn a_truncated_header_is_an_error() {
        let failure = read_jpeg_segments(&mut &[0xff, 0xd8, 0xff, 0xe0, 0x00][..]);
        assert!(failure.is_err());
    }

    #[test]
    fn the_embedded_xmp_reads_back_through_the_normal_xmp_path() {
        let jpeg = sample_jpeg();
        let (embedded, _) = embed_for(&jpeg);
        let segments = read_jpeg_segments(&mut &embedded[..]).unwrap();
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        let document = parse_xmp(&packet).unwrap();
        assert_eq!(
            read_metadata(&document).fields.city.as_deref(),
            Some("Göteborg")
        );
    }

    #[test]
    fn an_app13_without_the_iptc_resource_keeps_its_other_resources() {
        let mut jpeg = vec![0xff, 0xd8];
        support::push_segment(
            &mut jpeg,
            0xed,
            &support::build_app13(&[ImageResource {
                id: 0x0305,
                name: b"named".to_vec(),
                data: vec![1, 2],
            }]),
        );
        support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        let embed = JpegMetadataEmbed {
            xmp_packet: packet_for(&PhotoMetadata::default()).into_bytes(),
            iim_block: crate::iim::encode_iim(&MetadataFields::default()).unwrap(),
        };
        let mut sink = Vec::new();
        embed_metadata(&mut &jpeg[..], &mut sink, &embed).unwrap();
        let segments = read_jpeg_segments(&mut &sink[..]).unwrap();
        let resources = segments.photoshop_resources().unwrap();
        assert!(
            resources
                .iter()
                .any(|resource| resource.id == 0x0305 && resource.name == b"named".to_vec())
        );
        assert!(resources.iter().any(|resource| resource.id == 0x0404));
    }

    #[test]
    fn the_iptc_digest_resource_is_dropped_when_the_iim_is_rewritten() {
        let mut jpeg = vec![0xff, 0xd8];
        support::push_segment(
            &mut jpeg,
            0xed,
            &support::build_app13(&[
                ImageResource {
                    id: 0x0425,
                    name: Vec::new(),
                    data: vec![0xaa, 0xbb, 0xcc, 0xdd],
                },
                ImageResource {
                    id: 0x0305,
                    name: Vec::new(),
                    data: vec![1, 2, 3, 4],
                },
            ]),
        );
        support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        let embed = JpegMetadataEmbed {
            xmp_packet: packet_for(&PhotoMetadata::default()).into_bytes(),
            iim_block: crate::iim::encode_iim(&MetadataFields::default()).unwrap(),
        };
        let mut sink = Vec::new();
        embed_metadata(&mut &jpeg[..], &mut sink, &embed).unwrap();
        let segments = read_jpeg_segments(&mut &sink[..]).unwrap();
        let resource_ids: Vec<u16> = segments
            .photoshop_resources()
            .unwrap()
            .iter()
            .map(|resource| resource.id)
            .collect();
        assert!(resource_ids.contains(&0x0305));
        assert!(!resource_ids.contains(&0x0425));
    }
}
