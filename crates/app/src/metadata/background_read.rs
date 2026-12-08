use std::path::{Path, PathBuf};

use photorig_core::{ImageId, MetadataFields};
use photorig_meta::PhotoMetadata;

use crate::inbox::Post;

pub(crate) type ReadMetadata = Box<dyn Fn(&Path) -> photorig_meta::Result<PhotoMetadata> + Send>;

pub(crate) struct FieldsRead {
    pub(crate) photo: ImageId,
    pub(crate) fields: MetadataFields,
}

pub(crate) fn read_fields_in_background(
    photos: Vec<(ImageId, PathBuf)>,
    read: ReadMetadata,
    post: Post<FieldsRead>,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("fields-read".into())
        .spawn(move || send_each_photos_fields(photos, &read, &post))?;
    Ok(())
}

fn send_each_photos_fields(
    photos: Vec<(ImageId, PathBuf)>,
    read: &ReadMetadata,
    post: &Post<FieldsRead>,
) {
    for (photo, path) in photos {
        let fields = read(&path).map(|metadata| metadata.fields);
        let read = FieldsRead {
            photo,
            fields: fields.unwrap_or_default(),
        };
        if !post.delivers(read) {
            return;
        }
    }
}
