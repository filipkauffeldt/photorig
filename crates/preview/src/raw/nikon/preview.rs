use crate::Result;
use crate::raw::previews::read_previews_in_ifd;
use crate::raw::{MakerNote, Preview, PreviewKind, tag};
use crate::tiff::{Source, none_if_damaged};

pub(in crate::raw) fn read_preview_ifd(
    source: &mut impl Source,
    note: &MakerNote,
) -> Result<Vec<Preview>> {
    let Some(preview_ifd_offset) =
        note.tiff
            .first_unsigned_value(source, &note.ifd, tag::NIKON_PREVIEW_IFD)?
    else {
        return Ok(Vec::new());
    };
    match none_if_damaged(note.tiff.read_ifd(source, preview_ifd_offset))? {
        Some(preview_ifd) => read_previews_in_ifd(
            source,
            note.tiff,
            &preview_ifd,
            PreviewKind::MakerNotePreview,
        ),
        None => Ok(Vec::new()),
    }
}
