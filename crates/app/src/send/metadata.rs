use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::Orientation;
use photorig_meta::{
    CodeReplacementSet, ExpansionContext, JpegMetadataEmbed, PhotoMetadata, apply_template,
    embed_metadata, encode_iim, load_template, packet_for, read_photo_metadata,
};

use super::error::SendError;
use crate::metadata::metadata_after_template;

#[derive(Debug, Clone)]
pub(crate) struct TemplateUse {
    pub(crate) path: PathBuf,
    pub(crate) expansion: ExpansionContext,
    pub(crate) codes: Arc<CodeReplacementSet>,
}

pub(crate) fn metadata_to_transmit(
    source: &Path,
    template: Option<&TemplateUse>,
) -> Result<PhotoMetadata, SendError> {
    let current = read_photo_metadata(source).map_err(|failure| SendError::MetadataUnusable {
        path: source.to_owned(),
        message: failure.to_string(),
    })?;
    match template {
        Some(template) => apply_the_template(current, template),
        None => Ok(current),
    }
}

pub(crate) fn with_orientation_of_file(
    metadata: PhotoMetadata,
    file: &Path,
) -> Result<PhotoMetadata, SendError> {
    let own = read_photo_metadata(file).map_err(|failure| SendError::MetadataUnusable {
        path: file.to_owned(),
        message: failure.to_string(),
    })?;
    Ok(PhotoMetadata {
        orientation: own.orientation,
        ..metadata
    })
}

fn apply_the_template(
    current: PhotoMetadata,
    template: &TemplateUse,
) -> Result<PhotoMetadata, SendError> {
    let loaded = load_template(&template.path).map_err(|failure| SendError::TemplateUnusable {
        path: template.path.clone(),
        message: failure.to_string(),
    })?;
    let context = ExpansionContext {
        fields: Some(current.fields.clone()),
        ..template.expansion.clone()
    };
    let applied = apply_template(&loaded, &current.fields, &context, Some(&template.codes));
    Ok(metadata_after_template(current, applied))
}

pub(crate) fn embed_in_upright_jpeg(
    encoded: &[u8],
    metadata: &PhotoMetadata,
) -> Result<Vec<u8>, photorig_meta::MetaError> {
    let upright = PhotoMetadata {
        orientation: Some(Orientation::Normal),
        ..metadata.clone()
    };
    let embed = JpegMetadataEmbed {
        xmp_packet: packet_for(&upright).into_bytes(),
        iim_block: encode_iim(&upright.fields).unwrap_or_default(),
    };
    let mut embedded = Vec::with_capacity(encoded.len() + embed.xmp_packet.len());
    embed_metadata(&mut &encoded[..], &mut embedded, &embed)?;
    Ok(embedded)
}
