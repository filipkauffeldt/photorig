use std::io::{Read, Write};

use crate::error::{MetaError, Result};
use crate::iim::{ImageResource, PHOTOSHOP_SIGNATURE};

pub const XMP_APP1_SIGNATURE: &[u8] = b"http://ns.adobe.com/xap/1.0/\x00";
const SOI_MARKER: u8 = 0xd8;
const EOI_MARKER: u8 = 0xd9;
const SOS_MARKER: u8 = 0xda;
const APP1_MARKER: u8 = 0xe1;
const APP13_MARKER: u8 = 0xed;
const IPTC_RESOURCE_ID: u16 = 0x0404;
const IPTC_DIGEST_RESOURCE_ID: u16 = 0x0425;
const READ_CHUNK: usize = 64 * 1024;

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

impl JpegSegments {
    pub fn xmp_packet(&self) -> Option<&[u8]> {
        self.segments
            .iter()
            .find(|segment| is_xmp_app1(segment))
            .map(|segment| &segment.payload[XMP_APP1_SIGNATURE.len()..])
    }

    pub fn photoshop_resources(&self) -> Result<Vec<ImageResource>> {
        let mut resources = Vec::new();
        for segment in self.segments.iter().filter(|segment| is_app13(segment)) {
            let after_signature = &segment.payload[PHOTOSHOP_SIGNATURE.len()..];
            resources.extend(crate::iim::parse_irb(after_signature)?);
        }
        Ok(resources)
    }
}

pub fn read_jpeg_segments<R: Read>(mut source: R) -> Result<JpegSegments> {
    let mut magic = [0u8; 2];
    read_exact(&mut source, &mut magic)?;
    if magic != [0xff, SOI_MARKER] {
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
        segments.push(read_segment_payload(&mut source, marker)?);
        if marker == SOS_MARKER {
            break;
        }
    }
    Ok(JpegSegments {
        segments,
        ended_at_eoi,
    })
}

pub fn embed_metadata<R: Read, W: Write>(
    mut source: R,
    sink: W,
    embed: &JpegMetadataEmbed,
) -> Result<u64> {
    let header = read_jpeg_segments(&mut source)?;
    let preserved_resources = preserved_photoshop_resources(&header)?;
    let mut new_resources = vec![crate::iim::iim_resource(&embed.iim_block)];
    new_resources.extend(preserved_resources);
    let new_segments = vec![
        JpegSegment {
            marker: APP1_MARKER,
            payload: xmp_app1_payload(&embed.xmp_packet),
        },
        JpegSegment {
            marker: APP13_MARKER,
            payload: crate::iim::app13_payload(&new_resources),
        },
    ];
    let mut sink = CountingSink::new(sink);
    sink.write_all(&[0xff, SOI_MARKER])?;
    let insertion_index = header
        .segments
        .iter()
        .position(|segment| is_xmp_app1(segment) || is_app13(segment))
        .unwrap_or(0);
    for (index, segment) in header.segments.iter().enumerate() {
        if index == insertion_index {
            for new_segment in &new_segments {
                write_segment(&mut sink, new_segment)?;
            }
        }
        if is_xmp_app1(segment) || is_app13(segment) {
            continue;
        }
        write_segment(&mut sink, segment)?;
    }
    if insertion_index == header.segments.len() {
        for new_segment in &new_segments {
            write_segment(&mut sink, new_segment)?;
        }
    }
    if header.ended_at_eoi {
        sink.write_all(&[0xff, EOI_MARKER])?;
    }
    stream_remaining(&mut source, &mut sink)?;
    let bytes_written = sink.bytes_written;
    sink.inner.flush()?;
    Ok(bytes_written)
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

fn xmp_app1_payload(xmp_packet: &[u8]) -> Vec<u8> {
    let mut payload = XMP_APP1_SIGNATURE.to_vec();
    payload.extend_from_slice(xmp_packet);
    payload
}

fn read_marker<R: Read>(source: &mut R) -> Result<u8> {
    let mut byte = [0u8; 1];
    read_exact(source, &mut byte)?;
    if byte[0] != 0xff {
        return Err(MetaError::jpeg_corrupt(format!(
            "expected a JPEG marker, found byte {:#04x}",
            byte[0]
        )));
    }
    loop {
        read_exact(source, &mut byte)?;
        if byte[0] != 0xff {
            return Ok(byte[0]);
        }
    }
}

fn read_segment_payload<R: Read>(source: &mut R, marker: u8) -> Result<JpegSegment> {
    if is_standalone_marker(marker) {
        return Err(MetaError::jpeg_corrupt(format!(
            "unexpected standalone marker {marker:#04x} in the header"
        )));
    }
    let mut length_bytes = [0u8; 2];
    read_exact(source, &mut length_bytes)?;
    let length = u16::from_be_bytes(length_bytes);
    if length < 2 {
        return Err(MetaError::jpeg_corrupt(format!(
            "segment {marker:#04x} declares length {length}"
        )));
    }
    let mut payload = vec![0u8; length as usize - 2];
    read_exact(source, &mut payload)?;
    Ok(JpegSegment { marker, payload })
}

fn is_standalone_marker(marker: u8) -> bool {
    marker == 0x01 || (0xd0..=0xd7).contains(&marker)
}

fn write_segment<W: Write>(sink: &mut CountingSink<W>, segment: &JpegSegment) -> Result<()> {
    sink.write_all(&[0xff, segment.marker])?;
    let length = (segment.payload.len() + 2) as u16;
    sink.write_all(&length.to_be_bytes())?;
    sink.write_all(&segment.payload)?;
    Ok(())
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
    source.read_exact(buffer).map_err(|failure| {
        MetaError::jpeg_corrupt(format!(
            "truncated while reading the JPEG header: {failure}"
        ))
    })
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
