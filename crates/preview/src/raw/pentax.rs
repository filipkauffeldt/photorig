use super::maker_note::MakerNote;
use super::previews::{JpegTags, read_jpeg_preview_at};
use super::{Preview, PreviewKind};
use crate::Result;
use crate::tiff::Source;

// PENTAX K-3 PEF samples.
const PREVIEW_IMAGE_OFFSET_TAG: u16 = 0x0004;
const PREVIEW_IMAGE_LENGTH_TAG: u16 = 0x0003;
const PREVIEW_IMAGE_TAGS: JpegTags = JpegTags {
    offset: PREVIEW_IMAGE_OFFSET_TAG,
    length: PREVIEW_IMAGE_LENGTH_TAG,
};

pub(super) fn read_preview(source: &mut impl Source, note: &MakerNote) -> Result<Option<Preview>> {
    read_jpeg_preview_at(
        source,
        note.tiff,
        &note.ifd,
        PreviewKind::MakerNotePreview,
        PREVIEW_IMAGE_TAGS,
    )
}
