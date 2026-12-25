use std::path::{Path, PathBuf};

use photorig_meta::{is_dng_path, is_tiff_path, write_metadata_into_tiff, write_photo_metadata};

use super::error::SendError;
use super::metadata::{TemplateUse, metadata_to_transmit, with_orientation_of_file};
use super::plan::{Content, PlannedFile};
use super::render::{RenderSpec, render_jpeg};
use super::scratch::new_scratch_file;
use crate::durable_copy;

#[derive(Debug)]
pub(crate) struct PreparedFile {
    pub(crate) local_path: PathBuf,
    pub(crate) is_temporary: bool,
}

pub(crate) fn discard_prepared_file(prepared: &PreparedFile) {
    if prepared.is_temporary {
        std::fs::remove_file(&prepared.local_path).ok();
    }
}

pub(crate) fn prepare_file(planned: &PlannedFile) -> Result<PreparedFile, SendError> {
    match &planned.content {
        Content::Original => Ok(PreparedFile {
            local_path: planned.source.clone(),
            is_temporary: false,
        }),
        Content::TemplatedCopy(template) => {
            templated_copy(&planned.source, planned.metadata_path(), template)
        }
        Content::TemplatedSidecar(template) => sidecar_of_raw(&planned.source, Some(template)),
        Content::SidecarOfDng => sidecar_of_raw(&planned.source, None),
        Content::Rendered { spec, template } => rendered_jpeg(
            &planned.source,
            planned.metadata_path(),
            spec,
            template.as_ref(),
        ),
    }
}

fn templated_copy(
    source: &Path,
    metadata_source: &Path,
    template: &TemplateUse,
) -> Result<PreparedFile, SendError> {
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    write_scratch_file(&extension, |copy| {
        copy_the_original(source, copy)?;
        let shown = metadata_to_transmit(metadata_source, Some(template))?;
        // why: a DNG's or TIFF's own turn may be in its sidecar, which does not travel with the
        // copy; a JPEG keeps its own beside the metadata of its raw
        let written = match is_dng_path(source) || is_tiff_path(source) {
            true => write_metadata_into_tiff(copy, &shown),
            false => write_photo_metadata(copy, &with_orientation_of_file(shown, copy)?),
        };
        written.map_err(|failure| SendError::MetadataUnusable {
            path: copy.to_owned(),
            message: failure.to_string(),
        })
    })
}

// A new file, so that a read-only original does not make its copy unwritable.
fn copy_the_original(source: &Path, copy: &Path) -> Result<(), SendError> {
    let mut copied =
        std::fs::File::create(copy).map_err(|failure| SendError::unwritable(copy, failure))?;
    durable_copy::copy_a_file_that_holds_still(source, &mut copied)
        .map(drop)
        .map_err(|failure| SendError::unreadable(source, failure))
}

fn sidecar_of_raw(raw: &Path, template: Option<&TemplateUse>) -> Result<PreparedFile, SendError> {
    write_scratch_file("xmp", |sidecar| {
        let current_sidecar = photorig_meta::sidecar_path_for(raw);
        if current_sidecar.is_file() {
            std::fs::copy(&current_sidecar, sidecar)
                .map_err(|failure| SendError::unreadable(&current_sidecar, failure))?;
        }
        let metadata = metadata_to_transmit(raw, template)?;
        write_photo_metadata(sidecar, &metadata).map_err(|failure| SendError::MetadataUnusable {
            path: sidecar.to_owned(),
            message: failure.to_string(),
        })
    })
}

fn rendered_jpeg(
    source: &Path,
    metadata_source: &Path,
    spec: &RenderSpec,
    template: Option<&TemplateUse>,
) -> Result<PreparedFile, SendError> {
    write_scratch_file("jpg", |target| {
        let metadata = metadata_to_transmit(metadata_source, template)?;
        let jpeg = render_jpeg(source, spec, &metadata)?;
        std::fs::write(target, jpeg).map_err(|failure| SendError::unwritable(target, failure))
    })
}

fn write_scratch_file(
    extension: &str,
    write: impl FnOnce(&Path) -> Result<(), SendError>,
) -> Result<PreparedFile, SendError> {
    let path = new_scratch_file(extension)?;
    match write(&path) {
        Ok(()) => Ok(PreparedFile {
            local_path: path,
            is_temporary: true,
        }),
        Err(failure) => {
            std::fs::remove_file(&path).ok();
            Err(failure)
        }
    }
}
