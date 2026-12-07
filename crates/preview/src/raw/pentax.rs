use super::maker_note::MakerNote;
use super::previews::{JpegTags, read_jpeg_preview_at};
use super::{Preview, PreviewKind};
use crate::Result;
use crate::tiff::Source;

const PREVIEW_IMAGE_TAGS: JpegTags = JpegTags {
    offset: 0x0004,
    length: 0x0003,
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
