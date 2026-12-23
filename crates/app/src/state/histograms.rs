use std::collections::HashMap;

use photorig_core::ImageId;

use rune::Pixels;

use super::State;
use crate::histogram::{Histogram, PictureKind};
use crate::info_rows::InfoRow;
use crate::loader::HistogramRequest;

const READ_FROM_THE_FILE: u64 = u64::MAX;

struct KeptHistogram {
    histogram: Histogram,
    kind: PictureKind,
}

impl KeptHistogram {
    fn fineness(&self) -> Fineness {
        Fineness {
            kind: self.kind,
            pixel_count: self.histogram.pixel_count(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Fineness {
    kind: PictureKind,
    pixel_count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AwaitedHistogram {
    photo: ImageId,
    fineness: Fineness,
}

#[derive(Default)]
pub(crate) struct Histograms {
    kept: HashMap<ImageId, KeptHistogram>,
    awaited: Option<AwaitedHistogram>,
}

impl Histograms {
    pub(crate) fn of_photo(&self, photo: ImageId) -> Option<&Histogram> {
        self.kept.get(&photo).map(|kept| &kept.histogram)
    }

    pub(super) fn forget(&mut self, photo: ImageId) {
        self.kept.remove(&photo);
        if self.awaited.is_some_and(|awaited| awaited.photo == photo) {
            self.awaited = None;
        }
    }

    pub(super) fn forget_all(&mut self) {
        *self = Self::default();
    }

    fn would_be_finer(&self, wanted: &AwaitedHistogram) -> bool {
        let awaited = self
            .awaited
            .filter(|awaited| awaited.photo == wanted.photo)
            .map(|awaited| awaited.fineness);
        let kept = self.kept.get(&wanted.photo).map(KeptHistogram::fineness);
        match awaited.max(kept) {
            Some(finest_so_far) => wanted.fineness > finest_so_far,
            None => true,
        }
    }
}

impl State {
    pub(super) fn want_histogram_of_cursor(&mut self) {
        if !self.settings.shows_info_row(InfoRow::Histogram) {
            return;
        }
        let Some(photo) = self.current_photo() else {
            return;
        };
        if self.photos.placeholders().contains(self.browsing.cursor()) {
            return;
        }
        let request = self.histogram_request_of_cursor();
        let wanted = AwaitedHistogram {
            photo,
            fineness: fineness_of(&request),
        };
        if !self.histograms.would_be_finer(&wanted) {
            return;
        }
        self.histograms.awaited = Some(wanted);
        self.loader.want_histogram(request);
    }

    fn histogram_request_of_cursor(&self) -> HistogramRequest {
        match self.picture_shown_of_cursor() {
            Some((picture, kind)) => HistogramRequest {
                index: self.browsing.cursor(),
                shown: Some(picture),
                kind,
            },
            None => HistogramRequest::from_the_file(self.browsing.cursor()),
        }
    }

    fn picture_shown_of_cursor(&self) -> Option<(Pixels, PictureKind)> {
        let loupe_picture = (self.loupe.images.get(&self.browsing.cursor()))
            .filter(|image| image.textures.holds_the_screen_picture())
            .map(|image| (image.textures.screen.clone(), PictureKind::LoupeScreen));
        let grid_thumbnail = || {
            (self.thumbnails.peek(self.browsing.cursor()))
                .filter(|picture| picture.size().0 > 0)
                .map(|picture| (picture, PictureKind::GridThumbnail))
        };
        loupe_picture.or_else(grid_thumbnail)
    }

    pub(crate) fn keep_histogram(
        &mut self,
        index: usize,
        histogram: Box<Histogram>,
        kind: PictureKind,
    ) {
        let Some(photo) = self.photos.record(index).map(|record| record.id) else {
            return;
        };
        let arrived = KeptHistogram {
            histogram: *histogram,
            kind,
        };
        if self
            .histograms
            .awaited
            .is_some_and(|awaited| awaited.photo == photo && awaited.fineness.kind <= arrived.kind)
        {
            self.histograms.awaited = None;
        }
        let keeps_a_finer_one = (self.histograms.kept.get(&photo))
            .is_some_and(|kept| kept.fineness() > arrived.fineness());
        if !keeps_a_finer_one {
            self.histograms.kept.insert(photo, arrived);
        }
    }
}

fn fineness_of(request: &HistogramRequest) -> Fineness {
    let pixel_count = request
        .shown
        .as_ref()
        .map_or(READ_FROM_THE_FILE, |picture| {
            let (width, height) = picture.size();
            u64::from(width) * u64::from(height)
        });
    Fineness {
        kind: request.kind,
        pixel_count,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use photorig_core::Action;
    use photorig_preview::RgbaImage;
    use rune::Tx;

    use super::*;
    use crate::library::Item;
    use crate::loader::SCREEN_EDGE;
    use crate::loader::tests::wait_until;
    use crate::state::reading_without_blocking_tests::state_over;
    use crate::state::tests::five_column_state;

    fn grey_histogram(pixel_count: usize, level: u8) -> Box<Histogram> {
        Box::new(Histogram::of_rgba_luminance(
            &[level, level, level, 255].repeat(pixel_count),
        ))
    }

    #[test]
    fn a_histogram_still_on_its_way_when_its_file_changed_is_not_kept() {
        let folder = tempfile::tempdir().unwrap();
        write_grey_jpeg(&folder.path().join("a.jpg"), (640, 480), 40);
        let mut state = state_over(folder.path(), true);
        state.apply(Action::OpenLoupe, &mut Tx::default());
        state.want_histogram_of_cursor();

        write_grey_jpeg(&folder.path().join("a.jpg"), (64, 48), 220);
        refresh_and_wait(&mut state);
        state.apply_loader_events(&mut Tx::default());
        state.want_histogram_of_cursor();
        state.apply_loader_events(&mut Tx::default());

        let photo = state.current_photo().unwrap();
        let shown = state.histograms.of_photo(photo).unwrap();
        assert_eq!(*shown, histogram_of_file(&folder.path().join("a.jpg")));
    }

    fn write_grey_jpeg(path: &Path, (width, height): (u32, u32), grey: u8) {
        let picture = RgbaImage {
            width,
            height,
            pixels: [grey, grey, grey, 255].repeat((width * height) as usize),
        };
        std::fs::write(path, photorig_preview::encode_jpeg(&picture, 90).unwrap()).unwrap();
    }

    fn histogram_of_file(path: &Path) -> Histogram {
        let photo = Item::File {
            path: path.to_owned(),
            companion: None,
            voice_memo: None,
        };
        Histogram::of_luminance(&photo.thumbnail(SCREEN_EDGE).unwrap())
    }

    fn refresh_and_wait(state: &mut State) {
        state.rescan_in_background();
        wait_until("the refresh", || {
            state.apply_refresh_messages(&mut Tx::default());
            !state.refresh.is_running()
        });
    }

    #[test]
    fn a_forgotten_photo_can_be_asked_for_its_histogram_again() {
        let photo = ImageId(1);
        let wanted = AwaitedHistogram {
            photo,
            fineness: Fineness {
                kind: PictureKind::File,
                pixel_count: READ_FROM_THE_FILE,
            },
        };
        let mut histograms = Histograms {
            awaited: Some(wanted),
            ..Histograms::default()
        };

        histograms.forget(photo);

        assert!(histograms.would_be_finer(&wanted));
    }

    #[test]
    fn the_histogram_comes_from_the_render_not_from_the_small_preview() {
        let mut state = five_column_state(3);
        state.loader.hold_loupe_renders();
        state.apply(Action::OpenLoupe, &mut Tx::default());
        wait_until("the small preview", || {
            state.apply_loader_events(&mut Tx::default());
            state.loupe.images[&0].textures.screen.size() != (0, 0)
        });

        assert!(state.picture_shown_of_cursor().is_none());

        state.loader.release_loupe_renders();
        let photo = state.photos.records()[0].id;
        wait_until("the histogram of the render", || {
            state.apply_loader_events(&mut Tx::default());
            let (width, height) = state.loupe.images[&0].textures.screen.size();
            (state.histograms.of_photo(photo))
                .is_some_and(|histogram| histogram.pixel_count() == u64::from(width * height))
                && width == SCREEN_EDGE
        });
    }

    #[test]
    fn a_histogram_from_a_coarser_picture_never_replaces_a_finer_one() {
        let mut state = five_column_state(3);
        let from_the_screen = grey_histogram(400, 200);
        state.keep_histogram(0, from_the_screen.clone(), PictureKind::LoupeScreen);

        state.keep_histogram(0, grey_histogram(16, 20), PictureKind::GridThumbnail);

        let photo = state.photos.records()[0].id;
        assert_eq!(state.histograms.of_photo(photo), Some(&*from_the_screen));
    }

    #[test]
    fn the_screen_picture_replaces_a_file_histogram_of_the_same_size() {
        let mut state = five_column_state(3);
        state.keep_histogram(0, grey_histogram(400, 20), PictureKind::File);
        let from_the_screen = grey_histogram(400, 200);

        state.keep_histogram(0, from_the_screen.clone(), PictureKind::LoupeScreen);

        let photo = state.photos.records()[0].id;
        assert_eq!(state.histograms.of_photo(photo), Some(&*from_the_screen));
    }
}
