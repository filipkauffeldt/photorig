mod overlay;

use std::sync::{Arc, Mutex};

use photorig_core::Orientation;
use photorig_preview::{LumaImage, RgbaImage};
use rune::Pixels;

use self::overlay::overlay_over;
use super::loupe::{LoupeRequest, LoupeResolution, LoupeTextures};
use super::{LoaderEvent, Shared, lock};
use crate::contained_panic::contain_a_panic;
use crate::error::{AppError, describe};
use crate::library::Item;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum MarksPriority {
    UnderCursor,
    OnScreen,
    Prefetched,
}

impl MarksPriority {
    pub(super) fn is_on_screen(self) -> bool {
        self != MarksPriority::Prefetched
    }
}

#[derive(Clone, Default)]
pub(crate) struct PeakingMarks(Arc<Mutex<Option<MadeMarks>>>);

struct MadeMarks {
    picture: (u64, u64),
    overlay: Pixels,
}

impl PeakingMarks {
    pub(crate) fn over(&self, picture: &Pixels) -> Option<Pixels> {
        (lock(&self.0).as_ref())
            .filter(|made| made.picture == picture.signature() && made.overlay.size().0 > 0)
            .map(|made| made.overlay.clone())
    }

    pub(crate) fn release(&self) {
        *lock(&self.0) = None;
    }

    fn are_made_for(&self, picture: &Pixels) -> bool {
        (lock(&self.0).as_ref()).is_some_and(|made| made.picture == picture.signature())
    }

    fn are_the_same_as(&self, other: &PeakingMarks) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

#[derive(Default)]
pub(super) struct MarksWanted(Vec<LoupeRequest>);

impl MarksWanted {
    pub(super) fn replace(&mut self, requests: &[LoupeRequest]) {
        let (mut wanted, unwanted): (Vec<LoupeRequest>, Vec<LoupeRequest>) = requests
            .iter()
            .cloned()
            .partition(|request| request.marks.is_some());
        for request in unwanted {
            request.textures.release_marks();
        }
        wanted.sort_by_key(|request| request.marks);
        self.0 = wanted;
    }

    // Nothing while a picture on screen is still to come, so that marks never delay one.
    pub(super) fn next_job(
        &self,
        mut pictures_to_come: impl Iterator<Item = usize>,
    ) -> Option<MarksJob> {
        let is_on_screen = |index: usize| {
            (self.0.iter()).any(|request| {
                request.index == index && request.marks.is_some_and(MarksPriority::is_on_screen)
            })
        };
        if pictures_to_come.any(is_on_screen) {
            return None;
        }
        self.0.iter().find_map(MarksJob::still_to_make)
    }

    pub(super) fn includes(&self, job: &MarksJob) -> bool {
        self.0.iter().any(|request| job.is_for(request))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MarkedPicture {
    Screen,
    Detail,
}

pub(super) struct MarksJob {
    index: usize,
    textures: LoupeTextures,
    of: MarkedPicture,
}

impl MarksJob {
    pub(super) fn still_to_make(request: &LoupeRequest) -> Option<MarksJob> {
        let textures = &request.textures;
        let (of, is_there) = match request.resolution {
            LoupeResolution::Screen | LoupeResolution::Stage => {
                (MarkedPicture::Screen, textures.holds_the_screen_picture())
            }
            LoupeResolution::Detail(_) => (MarkedPicture::Detail, textures.full.size().0 > 0),
        };
        let job = MarksJob {
            index: request.index,
            textures: textures.clone(),
            of,
        };
        let (picture, marks) = job.picture_and_marks();
        (is_there && !marks.are_made_for(picture)).then_some(job)
    }

    pub(super) fn is_for(&self, request: &LoupeRequest) -> bool {
        request.index == self.index
            && (request.textures.screen_marks).are_the_same_as(&self.textures.screen_marks)
    }

    fn picture_and_marks(&self) -> (&Pixels, &PeakingMarks) {
        match self.of {
            MarkedPicture::Screen => (&self.textures.screen, &self.textures.screen_marks),
            MarkedPicture::Detail => (&self.textures.full, &self.textures.detail_marks),
        }
    }
}

pub(super) fn work(shared: &Shared) {
    while let Some(job) = shared.loupe.wait_for_marks_job() {
        make_marks(shared, &job);
    }
}

pub(super) fn make_marks(shared: &Shared, job: &MarksJob) {
    let (picture, marks) = job.picture_and_marks();
    let made_for = picture.signature();
    let overlay = contain_a_panic(|| overlay_for(shared, job, picture)).unwrap_or_else(|stopped| {
        eprintln!("focus peaking: {stopped}");
        Some(Pixels::default())
    });
    let Some(overlay) = overlay else {
        return;
    };
    let is_still_wanted = shared.loupe.while_still_wanted(job, || {
        *lock(&marks.0) = Some(MadeMarks {
            picture: made_for,
            overlay,
        });
    });
    if is_still_wanted {
        shared.publish(LoaderEvent::MarksMade);
    }
}

// `None` when the marks are no longer wanted. Marks that cannot be made are stored empty, so that
// the same job does not come straight back.
fn overlay_for(shared: &Shared, job: &MarksJob, picture: &Pixels) -> Option<Pixels> {
    let Some(item) = shared.item(job.index) else {
        return Some(Pixels::default());
    };
    match job.of {
        MarkedPicture::Screen => overlay_of_the_file(shared, job, &item, picture.size())
            .unwrap_or_else(|error| {
                eprintln!("focus peaking {}: {}", item.name(), describe(&error));
                Some(Pixels::default())
            }),
        MarkedPicture::Detail => Some(overlay_of_the_crop(picture).unwrap_or_default()),
    }
}

// The screen picture looks sharp even when the photo is not, so this reads the full-size one.
fn overlay_of_the_file(
    shared: &Shared,
    job: &MarksJob,
    item: &Item,
    shown: (u32, u32),
) -> Result<Option<Pixels>, AppError> {
    let (luma, orientation) = item.full_luma()?;
    let is_still_wanted = shared.loupe.while_still_wanted(job, || {});
    Ok(is_still_wanted.then(|| as_texture(overlay_over(&luma, orientation, shown))))
}

fn overlay_of_the_crop(crop: &Pixels) -> Option<Pixels> {
    let luma = crop.with_rgba(LumaImage::from_rgba)?;
    let size = (luma.width, luma.height);
    Some(as_texture(overlay_over(&luma, Orientation::Normal, size)))
}

fn as_texture(picture: RgbaImage) -> Pixels {
    Pixels::from_rgba(picture.width, picture.height, picture.pixels)
}
