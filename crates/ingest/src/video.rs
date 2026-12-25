use std::fs::File;
use std::path::Path;
use std::time::Instant;

use photorig_core::ImageRecord;
use photorig_preview::MovieInfo;

use crate::Card;
use crate::clip_picture::write_clip_picture;
use crate::copy::{
    CopiedShot, CopyContext, PendingShot, SkippedMetadata, file_name_of, record_without_facts,
    sidecar_output,
};
use crate::destination::{OutputFile, Target, publish_missing_files};
use crate::metadata::{FileForMetadata, MetadataOutput};
use crate::presence::DESTINATION;
use crate::stream::StreamedCopy;

pub(crate) fn record_copied_video(
    context: &CopyContext,
    card: &Card,
    pending: &PendingShot,
    copy: StreamedCopy,
) -> CopiedShot {
    let directory = context.settings.roots[DESTINATION].join(&copy.folder);
    let record = describe_video(card, pending, &directory, &copy.stem);
    write_picture_beside_the_clip(context, pending, &copy);
    let metadata_started = Instant::now();
    let skipped_metadata = write_video_sidecar(context, pending, &record, &copy)
        .err()
        .map(|reason| SkippedMetadata {
            file_name: file_name_of(&record.path),
            reason,
        });
    let mut measures = copy.measures;
    measures.timing.metadata = metadata_started.elapsed();
    CopiedShot {
        record: pending.work[0].to_destination.then_some(record),
        partner: None,
        skipped_metadata: skipped_metadata.into_iter().collect(),
        preview_jpeg: None,
        measures,
    }
}

fn write_picture_beside_the_clip(
    context: &CopyContext,
    pending: &PendingShot,
    copy: &StreamedCopy,
) {
    let Some(picture) = &copy.clip_picture else {
        return;
    };
    let roots = context.settings.roots.iter().enumerate();
    for (_, root) in roots.filter(|(position, _)| pending.work[0].writes_to(*position)) {
        write_clip_picture(context, picture, root, &copy.folder, &copy.stem);
    }
}

fn describe_video(card: &Card, pending: &PendingShot, directory: &Path, stem: &str) -> ImageRecord {
    let mut record = record_without_facts(card, pending, directory, stem);
    record.file_size = pending.shot.primary.size;
    let movie = File::open(&pending.shot.primary.path)
        .ok()
        .and_then(|mut file| MovieInfo::from_reader(&mut file).ok());
    if let Some(movie) = movie {
        record.capture_time = movie.capture_time();
        record.camera = movie.camera;
    }
    record
}

fn write_video_sidecar(
    context: &CopyContext,
    pending: &PendingShot,
    record: &ImageRecord,
    copy: &StreamedCopy,
) -> Result<(), String> {
    let Some(write_metadata) = context.settings.metadata.as_ref() else {
        return Ok(());
    };
    let request = FileForMetadata {
        record,
        destination: &record.path,
        sequence_number: pending.sequence_number,
        // A video is never in memory as a whole.
        bytes: &[],
        card_sidecar: None,
    };
    let xmp = match write_metadata(request)? {
        MetadataOutput::Unchanged => return Ok(()),
        MetadataOutput::Sidecar(xmp) => xmp,
        MetadataOutput::RewrittenFile(_) | MetadataOutput::RewrittenFileAndCardSidecar { .. } => {
            return Err("a video is not rewritten".to_owned());
        }
        MetadataOutput::Skipped(reason) => return Err(reason),
    };
    let sidecar = sidecar_output(xmp);
    let sidecar = OutputFile {
        extension: pending.shot.sidecar_extension(&sidecar.extension),
        yields_to_existing: copy.keeps_existing_sidecar,
        ..sidecar
    };
    let targets: Vec<Target> = context
        .settings
        .roots
        .iter()
        .enumerate()
        .filter(|(position, _)| pending.work[0].writes_to(*position))
        .map(|(_, root)| Target {
            root,
            outputs: vec![&sidecar],
        })
        .collect();
    publish_missing_files(
        &targets,
        &copy.folder,
        &copy.stem,
        context.settings.verification,
    )
    .map(drop)
    .map_err(|failure| failure.to_string())
}
