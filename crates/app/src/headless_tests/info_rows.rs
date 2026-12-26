use photorig_core::Action;
use rune::render::KIND_RECT;
use rune::{ElementInfo, WheelEvent};
use tempfile::TempDir;

use super::*;
use crate::info_rows::InfoRow;
use crate::shooting_info::tests::jpeg_with_exposure;
use crate::theme::size;

const STRIKE_THICKNESS: f32 = 2.5;

fn folder_with_an_exposure_jpeg() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("a.jpg"), jpeg_with_exposure(1)).unwrap();
    folder
}

fn open_the_exposure_jpeg(folder: &TempDir) -> Harness {
    open_the_exposure_jpeg_with_config(folder, tempfile::tempdir().unwrap())
}

fn open_the_exposure_jpeg_with_config(folder: &TempDir, config: TempDir) -> Harness {
    let mut app = launch_with_config(
        Options {
            folder: Some(folder.path().to_owned()),
            ..Options::default()
        },
        config,
    );
    app.wait_until("the photo", |state| {
        state
            .photos
            .has_read_shooting_info_of(state.photos.records()[0].id)
    });
    app
}

fn config_hiding(rows: &str) -> TempDir {
    let config = tempfile::tempdir().unwrap();
    let settings = format!("[general]\nhidden_info_rows = [{rows}]\n");
    std::fs::write(config.path().join("settings.toml"), settings).unwrap();
    config
}

impl Harness {
    fn open_display_tab(&mut self) {
        self.command_key(',');
        self.click("tab-display");
    }

    fn scroll_display_settings(&mut self, distance: f32) {
        let (x, y) = self.position("display-settings");
        self.runtime
            .wheel_event(WheelEvent::new(0.0, distance).at(x, y).notch(true));
        self.settle();
    }

    fn scroll_display_settings_to(&mut self, key: &str) {
        self.scroll_display_settings(2000.0);
        for _ in 0..40 {
            let [_, page_top, _, page_height] = rect_of(self, "display-settings");
            let [_, top, _, height] = rect_of(self, key);
            if top >= page_top && top + height <= page_top + page_height {
                return;
            }
            self.scroll_display_settings(-40.0);
        }
    }

    fn switch_off(&mut self, row: InfoRow) {
        let switch = format!("{}-switch", row.key());
        self.scroll_display_settings_to(&switch);
        self.click(&switch);
        self.settle();
    }

    fn element_in(&self, container: &str, key: &str) -> Option<ElementInfo> {
        let elements = self.runtime.elements();
        let inside = |element: &ElementInfo| {
            let mut parent = element.parent;
            while let Some(index) = parent {
                if elements[index].key.as_deref() == Some(container) {
                    return true;
                }
                parent = elements[index].parent;
            }
            false
        };
        (elements.iter())
            .find(|element| element.key.as_deref() == Some(key) && inside(element))
            .cloned()
    }

    fn inspector_shows(&self, row: InfoRow) -> bool {
        self.element_in("inspector", row.key()).is_some()
    }

    fn preview_row(&self, row: InfoRow) -> ElementInfo {
        self.element_in("info-preview", row.key())
            .unwrap_or_else(|| panic!("no {row:?} row in the preview"))
    }

    fn inspector_tops(&self) -> Vec<(InfoRow, f32)> {
        InfoRow::ALL
            .into_iter()
            .filter_map(|row| Some((row, self.element_in("inspector", row.key())?.rect[1])))
            .collect()
    }

    fn texts_in(&self, container: &str) -> Vec<String> {
        let elements = self.runtime.elements();
        let keyed = |index: usize| elements[index].key.as_deref() == Some(container);
        let inside = |element: &ElementInfo| {
            let mut parent = element.parent;
            while let Some(index) = parent {
                if keyed(index) {
                    return true;
                }
                parent = elements[index].parent;
            }
            false
        };
        (elements.iter())
            .filter(|element| inside(element))
            .filter_map(|element| element.text.clone())
            .collect()
    }

    fn is_struck_through(&self, row: &ElementInfo) -> bool {
        let [x, y, width, height] = row.rect;
        let middle = y + height / 2.0;
        let value_starts = x + size::KV_KEY;
        self.runtime.instances.iter().any(|instance| {
            let [left, top, line_width, thickness] = instance.rect;
            instance.params[1] == KIND_RECT
                && thickness <= STRIKE_THICKNESS
                && line_width > 2.0 * thickness
                && left >= value_starts
                && left + line_width <= x + width + 1.0
                && (top - middle).abs() <= height / 4.0
        })
    }
}

#[test]
fn each_switch_hides_its_row_in_the_inspector_while_the_preview_fades_and_strikes_it() {
    let folder = folder_with_an_exposure_jpeg();
    for row in InfoRow::ALL {
        let mut app = open_the_exposure_jpeg(&folder);
        app.open_display_tab();
        assert!(app.inspector_shows(row), "{row:?} starts shown");
        assert!(!app.is_struck_through(&app.preview_row(row)), "{row:?}");

        app.switch_off(row);

        assert!(
            !app.inspector_shows(row),
            "{row:?} is hidden in the inspector"
        );
        let previewed = app.preview_row(row);
        assert!(
            (previewed.opacity - size::UNCHECKED).abs() < 0.01,
            "{row:?} is faded, not {}",
            previewed.opacity
        );
        assert!(
            app.is_struck_through(&previewed),
            "{row:?} is struck through"
        );
    }
}

#[test]
fn the_preview_shows_the_values_of_the_photo_under_the_cursor() {
    let folder = folder_with_an_exposure_jpeg();
    let mut app = open_the_exposure_jpeg(&folder);

    app.open_display_tab();

    let shown = app.texts_in("info-preview");
    for value in ["a.jpg", "1/500  f/4  ISO 1600  \u{2212}0.3", "35 mm"] {
        assert!(
            shown.iter().any(|text| text == value),
            "{value} in {shown:?}"
        );
    }
}

#[test]
fn with_no_photo_open_the_preview_shows_sample_values() {
    let mut app = launch(Options::default());
    assert!(app.state().photos.records().is_empty());

    app.open_display_tab();

    let today = chrono::Local::now().format("%Y-%m-%d");
    let shown = app.texts_in("info-preview");
    for value in [
        "DSC_0001.NEF".to_owned(),
        "6048 × 4024".to_owned(),
        format!("{today} 14:00:00.000"),
        "NIKON Z 6".to_owned(),
        "NIKKOR Z 24-70mm f/2.8 S".to_owned(),
        "1/1000  f/2.8  ISO 400".to_owned(),
        "50 mm".to_owned(),
    ] {
        assert!(shown.contains(&value), "{value} in {shown:?}");
    }
    assert!(app.element_in("info-preview", "marks-row").is_some());
    assert!(app.element_in("info-preview", "histogram").is_some());
}

#[test]
fn hidden_rows_leave_the_rest_in_order_with_no_gaps() {
    let folder = folder_with_an_exposure_jpeg();
    let mut app = open_the_exposure_jpeg(&folder);
    let all_rows = app.inspector_tops();
    app.open_display_tab();

    app.switch_off(InfoRow::Size);
    app.switch_off(InfoRow::Lens);

    let remaining = app.inspector_tops();
    let remaining_rows: Vec<InfoRow> = remaining.iter().map(|&(row, _)| row).collect();
    assert_eq!(
        remaining_rows,
        [
            InfoRow::File,
            InfoRow::Taken,
            InfoRow::Camera,
            InfoRow::Exposure,
            InfoRow::Focal,
            InfoRow::Rating,
            InfoRow::Histogram,
        ]
    );
    let top_of = |rows: &[(InfoRow, f32)], wanted: InfoRow| {
        rows.iter()
            .find(|&&(row, _)| row == wanted)
            .map(|&(_, top)| top)
            .unwrap()
    };
    assert_eq!(
        top_of(&remaining, InfoRow::Taken),
        top_of(&all_rows, InfoRow::Size)
    );
    assert_eq!(
        top_of(&remaining, InfoRow::Exposure),
        top_of(&all_rows, InfoRow::Camera)
    );
}

#[test]
fn rows_stay_hidden_in_single_view_and_compare() {
    let mut app = synthetic(3);
    app.runtime
        .update(|state, _| state.toggle_info_row(InfoRow::Lens));
    app.settle();

    for view in [Action::SingleView, Action::CompareView, Action::GridView] {
        app.runtime.update(|state, transaction| {
            state.apply(view, transaction);
        });
        app.settle();
        assert!(!app.inspector_shows(InfoRow::Lens), "{view:?}");
        assert!(app.inspector_shows(InfoRow::Exposure), "{view:?}");
    }
}

#[test]
fn hiding_the_histogram_stops_computing_it_until_it_is_shown_again() {
    let folder = folder_with_an_exposure_jpeg();
    let mut app = open_the_exposure_jpeg_with_config(&folder, config_hiding("\"histogram\""));
    app.wait_until("the thumbnail", |state| {
        state
            .thumbnails
            .peek(0)
            .is_some_and(|picture| picture.size().0 > 0)
    });
    for _ in 0..20 {
        app.settle();
    }

    let photo = app.state().photos.records()[0].id;
    assert!(app.state().histograms.of_photo(photo).is_none());
    assert!(!app.inspector_shows(InfoRow::Histogram));

    app.runtime
        .update(|state, _| state.toggle_info_row(InfoRow::Histogram));
    app.wait_until("the histogram", |state| {
        state.histograms.of_photo(photo).is_some()
    });
    assert!(app.inspector_shows(InfoRow::Histogram));
}

#[test]
fn a_histogram_that_never_arrived_in_the_folder_left_does_not_stop_the_next_folder_getting_one() {
    let unreadable = tempfile::tempdir().unwrap();
    std::fs::write(unreadable.path().join("a.jpg"), b"not a picture").unwrap();
    let readable = folder_with_an_exposure_jpeg();
    let mut app = launch_with_config(
        Options {
            folder: Some(unreadable.path().to_owned()),
            ..Options::default()
        },
        tempfile::tempdir().unwrap(),
    );
    app.wait_until("the unreadable photo", |state| {
        state.photos.records().len() == 1
    });

    app.runtime.update(|state, transaction| {
        state.open_folder(readable.path(), transaction);
    });

    app.wait_until("the histogram of the readable photo", |state| {
        state
            .histograms
            .of_photo(state.photos.records()[0].id)
            .is_some()
    });
}

#[test]
fn the_several_photos_summary_follows_the_switches() {
    let mut app = synthetic(3);
    app.command_key('a');
    app.settle();
    assert!(app.texts_in("inspector").contains(&"3 selected".to_owned()));

    app.runtime.update(|state, _| {
        state.toggle_info_row(InfoRow::File);
        state.toggle_info_row(InfoRow::Camera);
    });
    app.settle();

    assert!(!app.inspector_shows(InfoRow::File));
    assert!(!app.inspector_shows(InfoRow::Camera));
    assert!(app.inspector_shows(InfoRow::Size));
    assert!(!app.texts_in("inspector").contains(&"3 selected".to_owned()));
}

#[test]
fn every_row_switched_on_stays_with_several_photos_selected() {
    let mut app = synthetic(3);
    let with_one_selected: Vec<InfoRow> =
        app.inspector_tops().iter().map(|&(row, _)| row).collect();

    app.command_key('a');
    app.settle();

    let with_several: Vec<InfoRow> = app.inspector_tops().iter().map(|&(row, _)| row).collect();
    assert_eq!(with_several, with_one_selected);
    assert!(app.texts_in("inspector").contains(&"–".to_owned()));
    assert!(app.runtime.elements().iter().any(|element| {
        element.text.as_deref() == Some("–") && element.label.as_deref() == Some("Differs")
    }));
}

#[test]
fn rows_stay_when_too_many_photos_are_selected_to_summarize() {
    let mut app = synthetic(600);
    app.command_key('a');
    app.settle();

    for row in InfoRow::ALL {
        assert!(app.inspector_shows(row), "{row:?}");
    }
}

#[test]
fn the_summary_of_too_many_photos_to_list_hides_its_count_with_the_file_row() {
    let mut app = synthetic(600);
    app.command_key('a');
    app.settle();
    assert!(app.inspector_shows(InfoRow::File));

    app.runtime
        .update(|state, _| state.toggle_info_row(InfoRow::File));
    app.settle();

    assert!(!app.inspector_shows(InfoRow::File));
}

#[test]
fn the_switches_are_remembered_across_a_restart() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:07 10:00:00")]);
    let mut app = open(&folder);
    app.open_display_tab();
    app.switch_off(InfoRow::Camera);
    app.switch_off(InfoRow::Histogram);
    app.click("close-settings");

    let app = restart(app);

    assert!(!app.inspector_shows(InfoRow::Camera));
    assert!(!app.inspector_shows(InfoRow::Histogram));
    assert!(app.inspector_shows(InfoRow::Lens));
}
