use std::path::{Path, PathBuf};

use cull_meta::write_photo_metadata;

use super::copies::save_copy;
use super::error::SendError;
use super::metadata::{TemplateUse, metadata_to_transmit};
use super::plan::{Content, PlannedFile};
use super::render::{RenderSpec, render_jpeg};
use super::scratch::new_scratch_file;

#[derive(Debug)]
pub(crate) struct PreparedFile {
    pub(crate) local_path: PathBuf,
    pub(crate) is_temporary: bool,
}

pub(crate) fn prepare_file(
    planned: &PlannedFile,
    copy_folder: Option<&Path>,
) -> Result<PreparedFile, SendError> {
    let prepared = write_transmitted_file(planned)?;
    if let Some(folder) = copy_folder
        && let Err(failure) = save_copy(&prepared.local_path, folder, &planned.remote_file_name)
    {
        discard(&prepared);
        return Err(failure);
    }
    Ok(prepared)
}

pub(crate) fn discard(prepared: &PreparedFile) {
    if prepared.is_temporary {
        std::fs::remove_file(&prepared.local_path).ok();
    }
}

fn write_transmitted_file(planned: &PlannedFile) -> Result<PreparedFile, SendError> {
    match &planned.content {
        Content::Original => Ok(PreparedFile {
            local_path: planned.source.clone(),
            is_temporary: false,
        }),
        Content::TemplatedCopy(template) => templated_copy(&planned.source, template),
        Content::TemplatedSidecar(template) => templated_sidecar(&planned.source, template),
        Content::Rendered { spec, template } => {
            rendered_jpeg(&planned.source, spec, template.as_ref())
        }
    }
}

fn templated_copy(source: &Path, template: &TemplateUse) -> Result<PreparedFile, SendError> {
    let extension = source
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default();
    write_scratch_file(&extension, |copy| {
        std::fs::copy(source, copy).map_err(|failure| SendError::unreadable(source, failure))?;
        let metadata = metadata_to_transmit(source, Some(template))?;
        write_photo_metadata(copy, &metadata).map_err(|failure| SendError::MetadataUnusable {
            path: copy.to_owned(),
            message: failure.to_string(),
        })
    })
}

fn templated_sidecar(raw: &Path, template: &TemplateUse) -> Result<PreparedFile, SendError> {
    write_scratch_file("xmp", |sidecar| {
        let current_sidecar = cull_meta::sidecar_path_for(raw);
        if current_sidecar.is_file() {
            std::fs::copy(&current_sidecar, sidecar)
                .map_err(|failure| SendError::unreadable(&current_sidecar, failure))?;
        }
        let metadata = metadata_to_transmit(raw, Some(template))?;
        write_photo_metadata(sidecar, &metadata).map_err(|failure| SendError::MetadataUnusable {
            path: sidecar.to_owned(),
            message: failure.to_string(),
        })
    })
}

fn rendered_jpeg(
    source: &Path,
    spec: &RenderSpec,
    template: Option<&TemplateUse>,
) -> Result<PreparedFile, SendError> {
    write_scratch_file("jpg", |target| {
        let metadata = metadata_to_transmit(source, template)?;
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
