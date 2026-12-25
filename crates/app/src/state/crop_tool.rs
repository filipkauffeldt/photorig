use photorig_core::{Action, ImageId};
use photorig_meta::Crop;
use rune::{Tx, Waker};

use super::crop_paste::CropClipboard;
use super::{AutoAdvance, State};
use crate::crop_frame::Picture;
use crate::crop_geometry::sensor_size;
use crate::crop_picture::{
    CropPictureRead, CropPictureRequest, CropRefusal, crop_picture_worker, read_for_the_crop_tool,
};
use crate::crop_shape::LastShape;
use crate::crop_tool::CropTool;
use crate::inbox::Inbox;
use crate::latest_request_worker::LatestRequestWorker;
use crate::settings::CropSettings;

enum CropSession {
    ReadingThePicture(ImageId),
    Open(Box<CropTool>),
}

pub(crate) struct Cropping {
    pub(super) last_shape: LastShape,
    session: Option<CropSession>,
    reads: Inbox<CropPictureRead>,
    worker: LatestRequestWorker<CropPictureRequest>,
    pub(crate) clipboard: CropClipboard,
}

impl Cropping {
    pub(super) fn new() -> Self {
        let reads = Inbox::default();
        Self {
            last_shape: LastShape::default(),
            session: None,
            worker: crop_picture_worker(reads.post()),
            reads,
            clipboard: CropClipboard::default(),
        }
    }

    pub(crate) fn is_active(&self) -> bool {
        self.session.is_some()
    }

    pub(crate) fn tool(&self) -> Option<&CropTool> {
        match &self.session {
            Some(CropSession::Open(tool)) => Some(tool),
            _ => None,
        }
    }

    pub(crate) fn tool_mut(&mut self) -> Option<&mut CropTool> {
        match &mut self.session {
            Some(CropSession::Open(tool)) => Some(tool),
            _ => None,
        }
    }

    pub(crate) fn close(&mut self) -> Option<CropTool> {
        match self.session.take() {
            Some(CropSession::Open(tool)) => Some(*tool),
            _ => None,
        }
    }

    pub(super) fn wake_reads_through(&self, waker: Waker) {
        self.clipboard.wake_reads_through(waker.clone());
        self.reads.wake_through(waker);
    }

    fn is_waiting_for(&self, awaited: ImageId) -> bool {
        matches!(
            self.session,
            Some(CropSession::ReadingThePicture(photo)) if photo == awaited
        )
    }
}

impl State {
    pub(crate) fn crop_tool(&self) -> Option<&CropTool> {
        let tool = self.cropping.tool()?;
        let shown = self.photos.record(self.browsing.cursor())?;
        (self.browsing.is_single_view() && shown.id == tool.photo).then_some(tool)
    }

    pub(crate) fn change_crop_shape(
        &mut self,
        change: impl FnOnce(&mut CropTool, &mut CropSettings) -> bool,
    ) {
        let Some(tool) = self.cropping.tool_mut() else {
            return;
        };
        let settings_before = self.settings.general.crop.clone();
        if !change(tool, &mut self.settings.general.crop) {
            return;
        }
        let used = tool.shape_to_start_the_next_with();
        if used != self.cropping.last_shape {
            self.cropping.last_shape = used;
            self.save_last_crop_shape();
        }
        if settings_before != self.settings.general.crop {
            self.save_settings();
        }
    }

    pub(super) fn toggle_crop_tool(&mut self) -> bool {
        if self.cropping.is_active() {
            self.keep_open_crop();
            return true;
        }
        let Some(index) = self.browsing.focused_index() else {
            return false;
        };
        if !self.browsing.is_single_view() {
            self.open_single_view();
        }
        if self.browsing.zoomed_level().is_some() {
            self.zoom_to_fit();
        }
        self.start_cropping(index);
        true
    }

    pub(super) fn refusal_to_crop(&self, index: usize) -> Option<CropRefusal> {
        let has_no_picture = self.photos.placeholders().contains(index)
            || self.picture_sources().has_nothing_to_show_of(index);
        has_no_picture.then_some(CropRefusal::NoPicture)
    }

    fn start_cropping(&mut self, index: usize) {
        let Some(record) = self.photos.record(index) else {
            return;
        };
        if let Some(refusal) = self.refusal_to_crop(index) {
            self.notices.show_message(refusal.to_string());
            return;
        }
        let (photo, record) = (record.id, record.clone());
        self.cropping.session = Some(CropSession::ReadingThePicture(photo));
        if self.photos.shows_sample_content() {
            let size = Ok(crate::synthetic::full_picture_size(photo.0 as u32));
            self.adopt_crop_picture(CropPictureRead {
                photo,
                size,
                camera_crop: None,
            });
            return;
        }
        if self.reads_in_the_background() {
            let request = CropPictureRequest {
                record: record.clone(),
            };
            let Err(error) = self.cropping.worker.request(request) else {
                return;
            };
            eprintln!("crop: {error}; reading the picture on the UI thread");
        }
        self.adopt_crop_picture(read_for_the_crop_tool(&record));
    }

    pub(super) fn take_crop_picture_reads(&mut self) -> bool {
        let arrived = self.cropping.reads.take();
        let any_arrived = !arrived.is_empty();
        for read in arrived {
            self.adopt_crop_picture(read);
        }
        any_arrived
    }

    fn adopt_crop_picture(&mut self, read: CropPictureRead) {
        if !self.cropping.is_waiting_for(read.photo) {
            return;
        }
        self.cropping.session = None;
        match read.size {
            Ok(size) => self.show_crop_tool(read.photo, size, read.camera_crop),
            Err(refusal) => self.notices.show_message(refusal.to_string()),
        }
    }

    fn show_crop_tool(
        &mut self,
        photo: ImageId,
        (stored_width, stored_height): (u32, u32),
        camera_read_with_it: Option<Crop>,
    ) {
        let Some(&index) = self.photos.indices_of(std::iter::once(photo)).first() else {
            return;
        };
        self.photos.read_camera_orientation_if_unknown(index);
        if self.open_metadata(index).is_none() {
            return;
        }
        let orientation = self.photos.orientation_of(index);
        let (width, height) = sensor_size(orientation, stored_width as f32, stored_height as f32);
        let held = self.photos.held_crop_of(index);
        let crop = (self.metadata.crop(photo))
            .unwrap_or(held.stated)
            .or_camera(held.camera.or(camera_read_with_it));
        let settings = &self.settings.general.crop;
        let tool = CropTool::new(
            photo,
            Picture { width, height },
            orientation,
            crop,
            self.cropping.last_shape,
            &settings.saved_ratios(),
        );
        self.cropping.session = Some(CropSession::Open(Box::new(tool)));
    }

    pub(crate) fn keep_open_crop(&mut self) {
        let Some(tool) = self.cropping.close() else {
            return;
        };
        let Some(crop) = tool.changed_crop() else {
            return;
        };
        let Some(&index) = self.photos.indices_of(std::iter::once(tool.photo)).first() else {
            return;
        };
        self.crop_photo(index, crop);
        if crop.is_some() && !self.settings.general.show_crop {
            self.notices.show_hidden_crop_notice();
        }
    }

    pub(super) fn apply_to_the_crop_tool(
        &mut self,
        action: Action,
        advance: AutoAdvance,
        transaction: &mut Tx,
    ) -> Option<bool> {
        match action {
            Action::Crop => {
                if !self.cropping.is_active() && transaction.text_focused() {
                    self.commit_open_field();
                    transaction.blur();
                }
                Some(self.toggle_crop_tool())
            }
            Action::PasteCrop if self.cropping.is_active() => {
                self.paste_crop_into_the_tool();
                Some(true)
            }
            Action::CloseLoupe if self.cropping.is_active() => {
                self.cropping.close();
                Some(true)
            }
            Action::SaveAndNextImage | Action::SaveAndPreviousImage
                if self.cropping.is_active() =>
            {
                self.keep_open_crop();
                let handled = self.apply_advancing(action, advance, transaction);
                self.toggle_crop_tool();
                Some(handled)
            }
            _ => {
                if !leaves_the_tool_open(action) {
                    self.keep_open_crop();
                }
                None
            }
        }
    }

    pub(crate) fn show_hidden_crop(&mut self) {
        if !self.settings.general.show_crop {
            self.toggle_show_crop();
        }
        self.notices.clear_toast();
    }
}

fn leaves_the_tool_open(action: Action) -> bool {
    matches!(
        action,
        Action::CopyCrop
            | Action::ToggleTag
            | Action::SetTag
            | Action::Rate0
            | Action::Rate1
            | Action::Rate2
            | Action::Rate3
            | Action::Rate4
            | Action::Rate5
            | Action::ToggleReject
            | Action::LabelRed
            | Action::LabelYellow
            | Action::LabelGreen
            | Action::LabelBlue
            | Action::LabelPurple
            | Action::LabelClear
            | Action::SetLabelRed
            | Action::SetLabelYellow
            | Action::SetLabelGreen
            | Action::SetLabelBlue
            | Action::SetLabelPurple
            | Action::ToggleAutoAdvance
            | Action::ToggleShowCrop
            | Action::ToggleFocusPoint
            | Action::ToggleFocusPeaking
            | Action::TogglePanels
            | Action::ToggleLeftSidebar
            | Action::ToggleMetadataSidebar
            | Action::ToggleFullScreen
            | Action::ShowShortcuts
            | Action::OpenSettings
            | Action::OpenKeymapEditor
            | Action::PlayVoiceMemo
    )
}
