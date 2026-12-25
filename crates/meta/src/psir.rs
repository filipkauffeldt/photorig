//! Photoshop's image resource blocks, walked so that every resource we leave alone keeps its bytes.

use std::ops::Range;

use crate::error::{MetaError, Result};

// Adobe Photoshop File Formats, "Image Resource Blocks": a signature, an ID, a Pascal name padded
// to even, a length and data padded to even. The signatures beside 8BIM are those ExifTool's
// Photoshop tags page lists.
const SIGNATURES: [&[u8; 4]; 5] = [b"8BIM", b"MeSa", b"PHUT", b"AgHg", b"DCSR"];
const ID_BYTES: usize = 2;
const SIZE_BYTES: usize = 4;
// "Image Resource IDs"
pub(crate) const IIM_RESOURCE: u16 = 1028;
pub(crate) const XMP_RESOURCE: u16 = 1060;
pub(crate) const IPTC_DIGEST_RESOURCE: u16 = 1061;

#[derive(Debug)]
pub(crate) struct ResourceSpan {
    pub(crate) id: u16,
    pub(crate) whole: Range<usize>,
    pub(crate) data: Range<usize>,
}

/// The resources of a block and whatever zero padding follows them.
pub(crate) fn resource_spans(block: &[u8]) -> Result<(Vec<ResourceSpan>, Range<usize>)> {
    let mut spans = Vec::new();
    let mut position = 0;
    while block
        .get(position..)
        .is_some_and(|rest| rest.iter().any(|&byte| byte != 0))
    {
        let span = resource_at(block, position).ok_or(MetaError::BlockUnreadable {
            block: "Photoshop resources",
        })?;
        position = span.whole.end;
        spans.push(span);
    }
    Ok((spans, position..block.len()))
}

fn resource_at(block: &[u8], start: usize) -> Option<ResourceSpan> {
    let mut position = start;
    let mut take = |length: usize| {
        let bytes = block.get(position..position.checked_add(length)?)?;
        position += length;
        Some(bytes)
    };
    let signature = take(4)?;
    SIGNATURES.iter().find(|known| signature == **known)?;
    let id = u16::from_be_bytes(take(ID_BYTES)?.try_into().ok()?);
    let name_length = usize::from(take(1)?[0]);
    take((1 + name_length).next_multiple_of(2) - 1)?;
    let size = u32::from_be_bytes(take(SIZE_BYTES)?.try_into().ok()?) as usize;
    let data_start = position;
    let data_end = data_start
        .checked_add(size)
        .filter(|&end| end <= block.len())?;
    // why: some writers leave the last resource's padding out
    let end = data_start
        .checked_add(size.checked_next_multiple_of(2)?)?
        .min(block.len());
    Some(ResourceSpan {
        id,
        whole: start..end,
        data: data_start..data_end,
    })
}

/// Puts one resource with `data` into `output`, keeping the signature, ID and name of `span`.
pub(crate) fn push_resource_with_data(
    output: &mut Vec<u8>,
    block: &[u8],
    span: &ResourceSpan,
    data: &[u8],
) -> Result<()> {
    let header_end = span.data.start.saturating_sub(SIZE_BYTES);
    let header = block.get(span.whole.start..header_end).unwrap_or_default();
    let size = u32::try_from(data.len()).map_err(|_| MetaError::TooLargeForTiff)?;
    output.extend_from_slice(header);
    output.extend(size.to_be_bytes());
    output.extend_from_slice(data);
    if !data.len().is_multiple_of(2) {
        output.push(0);
    }
    Ok(())
}

/// The block with its copies of the XMP and IPTC brought in step with the ones given, or `None`
/// when it holds nothing to change.
pub(crate) fn block_with_copies(
    block: &[u8],
    xmp_packet: Option<&[u8]>,
    iim_block: Option<&[u8]>,
) -> Result<Option<Vec<u8>>> {
    let (spans, padding) = resource_spans(block)?;
    let mut output = Vec::with_capacity(block.len());
    for span in &spans {
        let kept = block.get(span.whole.clone()).unwrap_or_default();
        let replacement = match span.id {
            XMP_RESOURCE => xmp_packet,
            IIM_RESOURCE => iim_block,
            // why: a digest that no longer matches makes Photoshop take the IPTC over the XMP
            IPTC_DIGEST_RESOURCE if iim_block.is_some() => continue,
            _ => None,
        };
        match replacement {
            Some(data) => push_resource_with_data(&mut output, block, span, data)?,
            None => output.extend_from_slice(kept),
        }
    }
    output.extend_from_slice(block.get(padding.clone()).unwrap_or_default());
    Ok((output != block).then_some(output))
}
