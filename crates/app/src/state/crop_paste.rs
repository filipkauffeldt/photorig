use std::collections::HashMap;

use photorig_core::{ImageId, ImageRecord};
use photorig_meta::Crop;
use rune::{Tx, Waker};

use super::{BatchJobHandle, BatchJobId, JobProgress, State};
use crate::crop_clipboard::{
    CopiedCrop, SizeReader, SkipReason, Skipped, TargetRead, pasted_message, read_target,
    read_targets_in_background,
};
use crate::crop_picture::read_picture_to_crop;
use crate::crop_tool::CropTool;
use crate::inbox::Inbox;
use crate::library;
use crate::work_gate::WorkGate;

const READING_JOB_LABEL: &str = "Reading pictures";
const PASTING_JOB_LABEL: &str = "Pasting crop";
const COPIED_CROP: &str = "Copied crop";
const NO_CROP_TO_COPY: &str = "No crop to copy";
const NO_CROP_COPIED: &str = "No crop copied";

#[derive(Default)]
pub(crate) struct CropClipboard {
    copied: Option<CopiedCrop>,
    // Copied, but the size of its picture is still being read: it may yet be refused.
    copying: Option<CopiedCrop>,
    pasting: Option<PendingPaste>,
    copy_reads: Inbox<()>,
    gate: WorkGate,
}

struct PendingPaste {
    copied: CopiedCrop,
    job: BatchJobHandle,
    reads: Inbox<TargetRead>,
    awaited: usize,
    arrived: Vec<TargetRead>,
    skipped: Skipped,
}

impl CropClipboard {
    pub(crate) fn holds_a_crop(&self) -> bool {
        self.newest().is_some()
    }

    pub(super) fn is_pasting(&self) -> bool {
        self.pasting.is_some()
    }

    pub(super) fn stop_pasting(&mut self) -> bool {
        self.pasting.take().is_some()
    }

    pub(super) fn wake_reads_through(&self, waker: Waker) {
        self.copy_reads.wake_through(waker);
    }

    #[cfg(test)]
    pub(super) fn gate(&self) -> &WorkGate {
        &self.gate
    }

    fn newest(&self) -> Option<&CopiedCrop> {
        self.copying.as_ref().or(self.copied.as_ref())
    }
}

impl State {
    pub(crate) fn copy_crop(&mut self) {
        let Some(index) = self.browsing.focused_index() else {
            return;
        };
        if let Some(refusal) = self.refusal_to_crop(index) {
            self.notices.show_message(refusal.to_string());
            return;
        }
        self.photos.read_camera_orientation_if_unknown(index);
        let Some(photo) = self.open_fields_of(index) else {
            return;
        };
        let Some(record) = self.photos.record(index).cloned() else {
            return;
        };
        let camera = self.photos.held_crop_of(index).camera;
        let applied = (self.metadata.crop(photo)).and_then(|stated| stated.or_camera(camera));
        let as_drawn = (self.cropping.tool())
            .filter(|tool| tool.photo == photo)
            .map(CropTool::drawn_crop);
        let Some(crop) = as_drawn.unwrap_or(applied) else {
            self.notices.show_message(NO_CROP_TO_COPY.to_owned());
            return;
        };
        let orientation = self.photos.orientation_of(index);
        let copied = CopiedCrop::new(crop, orientation, record, self.picture_size_reader());
        self.notices.clear_toast();
        self.cropping.clipboard.copying = Some(copied.clone());
        if self.reads_in_the_background() {
            let post = self.cropping.clipboard.copy_reads.post();
            let started = std::thread::Builder::new()
                .name("crop-copy-size".into())
                .spawn(move || {
                    let _read_and_kept = copied.source_size();
                    post.send(());
                });
            let Err(error) = started else {
                return;
            };
            eprintln!("crop: {error}; reading the picture on the UI thread");
        }
        if let Some(copying) = &self.cropping.clipboard.copying {
            let _read_and_kept = copying.source_size();
        }
        self.adopt_the_copied_crop_once_read();
    }

    pub(crate) fn paste_crop_into_the_tool(&mut self) {
        let Some(copied) = self.cropping.clipboard.newest().cloned() else {
            self.notices.show_message(NO_CROP_COPIED.to_owned());
            return;
        };
        let Some(Ok(source_size)) = usable_source_size(&copied) else {
            return;
        };
        let Some(tool) = self.cropping.tool_mut() else {
            return;
        };
        let Some(crop) = copied.on(tool.orientation(), tool.stored_size(), source_size) else {
            let mut skipped = Skipped::default();
            skipped.add(SkipReason::DifferentShape);
            self.notices
                .show_message(pasted_message(0, &skipped, false));
            return;
        };
        tool.lay(crop, &self.settings.general.crop.saved_ratios());
    }

    pub(super) fn paste_crop(&mut self, transaction: &mut Tx) {
        let Some(copied) = self.cropping.clipboard.newest().cloned() else {
            self.notices.show_message(NO_CROP_COPIED.to_owned());
            return;
        };
        if self.refuse_while_a_batch_waits_for_opens() {
            return;
        }
        self.commit_typing();
        let (targets, skipped) = self.photos_to_paste_a_crop_on();
        if !targets.is_empty() && self.reads_in_the_background() {
            let reads = Inbox::default();
            if let Some(waker) = &self.waker {
                reads.wake_through(waker.clone());
            }
            let awaited = targets.len();
            let started = read_targets_in_background(
                copied.clone(),
                targets.clone(),
                self.cropping.clipboard.gate.clone(),
                reads.post(),
            );
            match started {
                Ok(()) => {
                    let progress = JobProgress::Determinate {
                        done: 0,
                        total: awaited,
                    };
                    self.cropping.clipboard.pasting = Some(PendingPaste {
                        copied,
                        job: self.batch_jobs.start(READING_JOB_LABEL, progress, true),
                        reads,
                        awaited,
                        arrived: Vec::with_capacity(awaited),
                        skipped,
                    });
                    return;
                }
                Err(error) => eprintln!("crop: {error}; reading the pictures on the UI thread"),
            }
        }
        if !targets.is_empty() {
            let _read_and_kept = copied.source_size();
        }
        let reads = (targets.iter())
            .map(|record| read_target(record, copied.size_reader()))
            .collect();
        self.paste_crop_onto_read(copied, reads, skipped, transaction);
    }

    pub(super) fn take_crop_clipboard_reads(&mut self, transaction: &mut Tx) -> bool {
        let copy_read = !self.cropping.clipboard.copy_reads.take().is_empty();
        if copy_read {
            self.adopt_the_copied_crop_once_read();
        }
        let Some(mut paste) = self.cropping.clipboard.pasting.take() else {
            return copy_read;
        };
        let arrived = paste.reads.take();
        let Some(last) = arrived.last().map(|read| read.photo) else {
            self.cropping.clipboard.pasting = Some(paste);
            return copy_read;
        };
        paste.arrived.extend(arrived);
        let detail = self
            .photos
            .record_of(last)
            .map(|record| library::file_name(&record.path));
        paste.job.advance(paste.arrived.len(), detail);
        if paste.arrived.len() < paste.awaited {
            self.cropping.clipboard.pasting = Some(paste);
            return true;
        }
        self.paste_crop_onto_read(paste.copied, paste.arrived, paste.skipped, transaction);
        paste.job.finish();
        true
    }

    pub(super) fn cancel_the_crop_paste_being_read(&mut self) -> bool {
        let cancelled = self.cropping.clipboard.stop_pasting();
        if cancelled {
            self.notices.show_notice("Cancelled".to_owned());
        }
        cancelled
    }

    pub(super) fn stop_the_crop_paste_cancelled(&mut self, job: BatchJobId) {
        let is_the_paste =
            (self.cropping.clipboard.pasting.as_ref()).is_some_and(|paste| paste.job.id() == job);
        if is_the_paste {
            self.cancel_the_crop_paste_being_read();
        }
    }

    fn adopt_the_copied_crop_once_read(&mut self) {
        let clipboard = &mut self.cropping.clipboard;
        let Some(size) = clipboard.copying.as_ref().and_then(usable_source_size) else {
            return;
        };
        let copied = clipboard.copying.take();
        match size {
            Ok(_) => {
                clipboard.copied = copied;
                let nothing_newer_was_said = self.notices.toast().is_none();
                if nothing_newer_was_said {
                    self.notices.show_notice(COPIED_CROP.to_owned());
                }
            }
            Err(why_not) => self.notices.show_message(why_not),
        }
    }

    fn picture_size_reader(&self) -> SizeReader {
        match self.photos.shows_sample_content() {
            true => |record| Ok(crate::synthetic::full_picture_size(record.id.0 as u32)),
            false => read_picture_to_crop,
        }
    }

    fn photos_to_paste_a_crop_on(&self) -> (Vec<ImageRecord>, Skipped) {
        let mut targets = Vec::new();
        let mut skipped = Skipped::default();
        for index in self.browsing.action_targets() {
            if self.photos.is_video(index) {
                skipped.add(SkipReason::Video);
            } else if let Some(refusal) = self.refusal_to_crop(index) {
                skipped.add(SkipReason::Refused(refusal));
            } else if let Some(record) = self.photos.record(index) {
                targets.push(record.clone());
            }
        }
        (targets, skipped)
    }

    fn paste_crop_onto_read(
        &mut self,
        copied: CopiedCrop,
        reads: Vec<TargetRead>,
        mut skipped: Skipped,
        transaction: &mut Tx,
    ) {
        // Nothing was read where every photo was skipped by what is known without reading.
        let source_size = match usable_source_size(&copied) {
            Some(Err(why_not)) => {
                self.notices.show_message(why_not);
                return;
            }
            Some(Ok(size)) => Some(size),
            None => None,
        };
        let mut sizes: HashMap<ImageId, (u32, u32)> = HashMap::new();
        let mut targets = Vec::new();
        for read in reads {
            let Some(&index) = self.photos.indices_of(std::iter::once(read.photo)).first() else {
                continue;
            };
            if self.photos.placeholders().is_withdrawn(index) {
                continue;
            }
            if let Some(orientation) = read.camera_orientation {
                self.photos.adopt_camera_orientation(index, orientation);
            }
            match read.stored_size {
                Ok(size) => {
                    sizes.insert(read.photo, size);
                    targets.push(index);
                }
                Err(refusal) => skipped.add(SkipReason::Refused(refusal)),
            }
        }
        self.apply_once_opened(
            targets,
            PASTING_JOB_LABEL,
            transaction,
            move |state, targets, _| {
                state.paste_crop_onto_opened(&copied, source_size, &sizes, &targets, skipped);
            },
        );
    }

    fn paste_crop_onto_opened(
        &mut self,
        copied: &CopiedCrop,
        source_size: Option<(u32, u32)>,
        sizes: &HashMap<ImageId, (u32, u32)>,
        targets: &[usize],
        mut skipped: Skipped,
    ) {
        let photo_in_the_tool = self.cropping.tool().map(|tool| tool.photo);
        let in_the_tool = self.photos.indices_of(photo_in_the_tool.into_iter());
        if in_the_tool.iter().any(|index| targets.contains(index)) {
            self.keep_open_crop();
        }
        let mut crops: Vec<(usize, Option<Crop>)> = Vec::new();
        for &index in targets {
            let Some(record) = self.photos.record(index) else {
                continue;
            };
            let (Some(&size), Some(source_size)) = (sizes.get(&record.id), source_size) else {
                continue;
            };
            if !self.metadata.is_open(record.id) {
                skipped.add(SkipReason::UnreadableMetadata);
                continue;
            }
            match copied.on(self.photos.orientation_of(index), size, source_size) {
                Some(crop) => crops.push((index, Some(crop))),
                None => skipped.add(SkipReason::DifferentShape),
            }
        }
        let step = self.crop_photos(&crops);
        let is_hidden = !self.settings.general.show_crop;
        let message = pasted_message(crops.len(), &skipped, is_hidden);
        let offers_to_show = is_hidden && !crops.is_empty();
        self.notices
            .show_crop_paste_toast(message, step, offers_to_show);
    }
}

// The size the copied crop is measured against, or why there is nothing to paste from it.
fn usable_source_size(copied: &CopiedCrop) -> Option<Result<(u32, u32), String>> {
    Some(match copied.source_size_if_read()? {
        Ok(size) if copied.frames_something(size) => Ok(size),
        Ok(_) => Err(NO_CROP_TO_COPY.to_owned()),
        Err(refusal) => Err(refusal.to_string()),
    })
}
