use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use photorig_core::{Action, MetadataFields, Rating};
use photorig_ingest::{Card, MetadataWriter};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::{CloseResponse, Key};

use super::problem_details::shown_details;
use super::videos::movie_of;
use super::*;
use crate::clip_picture::tests::{grey_jpeg, movie_with_picture};
use crate::facts::tests::{exif_tiff, nef_rated_in_camera};
use crate::ingest::IngestFileTypes;
use crate::ingest::{CardOrigin, CardStatus, IngestMessage, Media, WriterWrapper};
use crate::metadata::Field;
use crate::state::{Overlay, Placeholder};
use crate::voice_memo::{Speaker, wav_of};

mod pairs;
mod presence;
mod watched;

const LONGEST_HELD: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Released {
    names: HashSet<String>,
    everything: bool,
}

#[derive(Clone, Default)]
struct Gate(Arc<(Mutex<Released>, Condvar)>);

impl Gate {
    fn release(&self, names: &[&str]) {
        let mut released = self.0.0.lock().unwrap();
        released
            .names
            .extend(names.iter().map(|name| (*name).to_owned()));
        self.0.1.notify_all();
    }

    fn release_everything(&self) {
        self.0.0.lock().unwrap().everything = true;
        self.0.1.notify_all();
    }

    fn wait_for(&self, name: &str) {
        let released = self.0.0.lock().unwrap();
        let _released = self
            .0
            .1
            .wait_timeout_while(released, LONGEST_HELD, |released| {
                !released.everything && !released.names.contains(name)
            })
            .unwrap();
    }

    fn holding_each_photo(&self) -> WriterWrapper {
        let gate = self.clone();
        Box::new(move |writer: MetadataWriter| -> MetadataWriter {
            let gate = gate.clone();
            Box::new(move |file| {
                let source = &file.record.source.as_ref().unwrap().original_path;
                gate.wait_for(&source.file_name().unwrap().to_string_lossy());
                writer(file)
            })
        })
    }
}

struct Shoot {
    root: TempDir,
}

impl Shoot {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    fn card(&self, card: &str, photos: &[(&str, u32)]) -> PathBuf {
        let root = self.root.path().join(card);
        let folder = root.join("DCIM/100NCZ_6");
        std::fs::create_dir_all(&folder).unwrap();
        for &(name, second) in photos {
            let taken = format!("2026:12:01 14:{:02}:{:02}", second / 60, second % 60);
            let contents = match name.ends_with(".jpg") {
                true => jpeg_taken_with("NIKON Z 6", &taken, 1),
                false => exif_tiff("NIKON D5", &taken, 1),
            };
            std::fs::write(folder.join(name), contents).unwrap();
        }
        root
    }

    fn card_rated_in_camera(&self, card: &str, photos: &[(&str, u32, u8)]) -> PathBuf {
        let root = self.root.path().join(card);
        let folder = root.join("DCIM/100NCZ_6");
        std::fs::create_dir_all(&folder).unwrap();
        for &(name, second, stars) in photos {
            let taken = format!("2026:12:01 14:{:02}:{:02}", second / 60, second % 60);
            std::fs::write(
                folder.join(name),
                nef_rated_in_camera("NIKON Z 6", &taken, stars),
            )
            .unwrap();
        }
        root
    }

    fn destination(&self) -> PathBuf {
        self.root.path().join("match day")
    }

    fn template(&self, toml: &str) -> PathBuf {
        let path = self.root.path().join("template.toml");
        std::fs::write(&path, toml).unwrap();
        path
    }
}

const LEIPZIG_TEMPLATE: &str = r#"
[[entry]]
field = "city"
mode = "replace"
value = "Leipzig"

[[entry]]
field = "creator"
mode = "replace"
value = "Alex Example"

[[entry]]
field = "description"
mode = "replace"
value = "{camera} frame {seq}"
"#;

fn ready_to_ingest(shoot: &Shoot, cards: &[&Path], gate: &Gate) -> Harness {
    let mut app = synthetic(5);
    let destination = shoot.destination();
    let wrapper = gate.holding_each_photo();
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destination);
        state.ingest.writer_wrapper_for_tests = Some(wrapper);
        state.voice_memos.speaker = Speaker::Silent;
        for card in cards {
            state.add_card_folder(card);
        }
    });
    app.settle();
    app
}

fn start_ingest(app: &mut Harness) {
    app.command_key('g');
    app.click("start-ingest");
}

fn names_still_copying(state: &State) -> Vec<String> {
    state
        .browsing
        .order()
        .grid()
        .iter()
        .filter(|&&index| state.photos.placeholders().get(index) == Some(Placeholder::Copying))
        .map(|&index| state.photos.image_name(index))
        .collect()
}

fn index_of(state: &State, name: &str) -> usize {
    (0..state.photos.image_count())
        .find(|&index| {
            state.photos.image_name(index) == name
                && !state.photos.placeholders().is_withdrawn(index)
        })
        .unwrap_or_else(|| panic!("no photo {name}"))
}

fn wait_for_photos(app: &mut Harness, count: usize) {
    app.wait_until("photos to land", |state| {
        state.browsing.order().len() == count
    });
}

fn wait_until_idle(app: &mut Harness) {
    app.wait_until("the cards to finish", |state| {
        !state.ingest.runs.is_empty() && state.ingest.is_idle()
    });
}

#[test]
fn placeholders_appear_at_once_and_fill_in_filename_order_per_card() {
    let shoot = Shoot::new();
    let first = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 3), ("a3.NEF", 5)]);
    let second = shoot.card("B", &[("b1.NEF", 2), ("b2.NEF", 4), ("b3.NEF", 6)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first, &second], &gate);
    assert!(!app.shows_text("Cards"));

    start_ingest(&mut app);
    app.wait_until("placeholders", |state| {
        names_still_copying(state).len() == 6
    });

    assert_eq!(app.state().folder.name, "match day");
    assert!(app.shows_text("copying") && app.shows_text("Cards"));
    assert_eq!(app.state().browsing.focused_index(), None);

    gate.release(&["a1.NEF", "b1.NEF"]);
    wait_for_photos(&mut app, 2);
    assert_eq!(app.visible_names(), ["a1.NEF", "b1.NEF"]);
    assert_eq!(
        names_still_copying(app.state()),
        ["a2.NEF", "a3.NEF", "b2.NEF", "b3.NEF"]
    );
    assert!(app.shows_text("1 of 3"));

    gate.release(&["a2.NEF"]);
    wait_for_photos(&mut app, 3);
    assert_eq!(app.visible_names(), ["a1.NEF", "b1.NEF", "a2.NEF"]);

    gate.release_everything();
    wait_until_idle(&mut app);
    assert_eq!(
        app.visible_names(),
        ["a1.NEF", "b1.NEF", "a2.NEF", "b2.NEF", "a3.NEF", "b3.NEF"]
    );
    let landed = &app.state().photos.records()[index_of(app.state(), "b2.NEF")];
    assert_eq!(landed.camera.model.as_deref(), Some("NIKON D5"));
    assert!(
        landed
            .path
            .starts_with(crate::state::canonical(&shoot.destination()))
    );
    assert!(app.shows_text("6 copied"));
    assert!(app.shows_text("2 cards"));
    app.click("ingest-summary");
    assert!(!app.shows_text("Cards"));
}

#[test]
fn no_caption_shows_an_arriving_photo_only_once_it_has_landed_without_one() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a.jpg", 1), ("b.jpg", 3)]);
    let captioned = PhotoMetadata {
        fields: MetadataFields {
            description: Some("Fans arrive".to_owned()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&card.join("DCIM/100NCZ_6/a.jpg"), &captioned).unwrap();
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    app.wait_until("placeholders", |state| {
        names_still_copying(state).len() == 2
    });

    app.click("detail-filter-button");
    app.click("filter-no-caption");
    app.press(Key::Escape);
    assert!(names_still_copying(app.state()).is_empty());
    gate.release_everything();
    wait_until_idle(&mut app);

    assert_eq!(app.visible_names(), ["b.jpg"]);
}

#[test]
fn a_photo_captioned_while_others_copy_keeps_the_template_and_the_edits() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.jpg", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    let template = shoot.template(LEIPZIG_TEMPLATE);
    app.runtime.update(|state, _| {
        state.set_metadata_template(Some(template));
    });
    start_ingest(&mut app);
    gate.release(&["a1.NEF", "a2.jpg"]);
    wait_for_photos(&mut app, 2);

    app.type_text("t");
    app.type_text("3");
    app.command_key('i');
    app.type_text("Kickoff. ");
    app.key_with(
        Key::Right,
        Mods {
            alt: true,
            ..Mods::default()
        },
    );
    app.type_text("Corner. ");
    app.press(Key::Escape);
    app.command_key('k');
    app.type_text("derby");
    app.press(Key::Enter);
    app.press(Key::Escape);
    app.type_text("t");

    assert_eq!(names_still_copying(app.state()), ["a3.NEF"]);
    gate.release_everything();
    wait_until_idle(&mut app);
    app.runtime.update(|state, _| state.save_before_closing());

    let saved = |name: &str| -> PhotoMetadata {
        let path = app.state().photos.records()[index_of(app.state(), name)]
            .path
            .clone();
        read_photo_metadata(&path).unwrap()
    };
    let raw = saved("a1.NEF");
    assert_eq!(raw.fields.city.as_deref(), Some("Leipzig"));
    assert_eq!(raw.fields.creator.as_deref(), Some("Alex Example"));
    assert_eq!(
        raw.fields.description.as_deref(),
        Some("Kickoff. NIKON D5 frame 1")
    );
    assert!(raw.tagged);
    assert_eq!(raw.rating, Rating::new(3).unwrap());
    let jpeg = saved("a2.jpg");
    assert_eq!(jpeg.fields.city.as_deref(), Some("Leipzig"));
    assert_eq!(
        jpeg.fields.description.as_deref(),
        Some("Corner. NIKON Z 6 frame 2")
    );
    assert_eq!(jpeg.fields.keywords, ["derby"]);
    assert!(jpeg.tagged);
    assert_eq!(saved("a3.NEF").fields.city.as_deref(), Some("Leipzig"));
    assert!(!saved("a3.NEF").tagged);
}

#[test]
fn photos_landing_above_the_view_leave_the_focus_where_it_was() {
    let shoot = Shoot::new();
    let late: Vec<String> = (0..60)
        .map(|number| format!("late{number:02}.NEF"))
        .collect();
    let early: Vec<String> = (0..23)
        .map(|number| format!("early{number:02}.NEF"))
        .collect();
    let timed = |names: &'static [String], from: u32| -> Vec<(&'static str, u32)> {
        names
            .iter()
            .zip(from..)
            .map(|(name, second)| (name.as_str(), second))
            .collect()
    };
    let late: &'static [String] = late.leak();
    let early: &'static [String] = early.leak();
    let first = shoot.card("A", &timed(late, 600));
    let second = shoot.card("B", &timed(early, 0));
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first, &second], &gate);
    start_ingest(&mut app);
    gate.release(&late.iter().map(String::as_str).collect::<Vec<_>>());
    wait_for_photos(&mut app, 60);
    let focused = index_of(app.state(), "late07.NEF");
    app.click(&format!("c{focused}"));
    let before = app.position(&format!("c{focused}"));

    gate.release_everything();
    wait_until_idle(&mut app);
    app.settle();

    assert_eq!(app.state().browsing.cursor(), focused);
    assert_eq!(app.selected(), [focused]);
    assert_eq!(app.state().browsing.order().position_of(focused), Some(30));
    let after = app.position(&format!("c{focused}"));
    assert!(
        (before.1 - after.1).abs() < 1.0,
        "{before:?} became {after:?}"
    );
}

fn taken_one_second_apart(names: &[String], from: u32) -> Vec<(&str, u32)> {
    names
        .iter()
        .zip(from..)
        .map(|(name, second)| (name.as_str(), second))
        .collect()
}

#[test]
fn a_card_listed_after_the_first_leaves_the_grid_at_the_top() {
    let shoot = Shoot::new();
    let late: Vec<String> = (0..60)
        .map(|number| format!("late{number:02}.NEF"))
        .collect();
    let early: Vec<String> = (0..23)
        .map(|number| format!("early{number:02}.NEF"))
        .collect();
    let first = shoot.card("A", &taken_one_second_apart(&late, 600));
    let second = shoot.card("B", &taken_one_second_apart(&early, 0));
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first], &gate);
    start_ingest(&mut app);
    app.wait_until("the first card's placeholders", |state| {
        names_still_copying(state).len() == 60
    });

    app.runtime
        .update(|state, _| state.add_card_folder(&second));
    app.settle();
    app.command_key('g');
    app.click("start-ingest");
    app.wait_until("the second card's placeholders", |state| {
        names_still_copying(state).len() == 83
    });

    assert_eq!(app.state().browsing.grid().scroll_offset(), 0.0);
}

#[test]
fn the_first_photo_stays_focused_until_the_user_does_something() {
    let shoot = Shoot::new();
    let first = shoot.card("A", &[("a1.NEF", 50)]);
    let second = shoot.card("B", &[("b1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first, &second], &gate);
    start_ingest(&mut app);
    gate.release(&["a1.NEF"]);
    wait_for_photos(&mut app, 1);
    assert_eq!(
        app.state().browsing.cursor(),
        index_of(app.state(), "a1.NEF")
    );

    gate.release_everything();
    wait_until_idle(&mut app);

    assert_eq!(
        app.state().browsing.cursor(),
        index_of(app.state(), "b1.NEF")
    );
}

#[test]
fn an_earlier_photo_landing_does_not_take_over_from_a_field_being_typed_in() {
    let shoot = Shoot::new();
    let first = shoot.card("A", &[("a1.NEF", 50)]);
    let second = shoot.card("B", &[("b1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first, &second], &gate);
    start_ingest(&mut app);
    gate.release(&["a1.NEF"]);
    wait_for_photos(&mut app, 1);
    app.wait_until("the fields of the photo", |state| {
        state.current_fields().is_some()
    });
    app.click("field-description");
    app.type_text("Kickoff");

    gate.release_everything();
    wait_until_idle(&mut app);

    assert_eq!(
        app.state().browsing.cursor(),
        index_of(app.state(), "a1.NEF")
    );
    assert_eq!(app.state().focused_field(), Some(Field::Description));
}

#[test]
fn ingest_with_a_folder_template_opens_the_folder_that_received_the_photos() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "{date}".into();
    });
    start_ingest(&mut app);
    gate.release(&["a1.NEF"]);
    wait_for_photos(&mut app, 1);
    let day_folder = crate::state::canonical(&shoot.destination()).join("2026-12-01");

    assert_eq!(
        app.state().folder.path.as_deref(),
        Some(day_folder.as_path())
    );
    assert_eq!(app.visible_names(), ["a1.NEF"]);
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
        state.open_folder(&day_folder, transaction);
    });
    app.settle();
    assert_eq!(app.visible_names(), ["a1.NEF"]);
    gate.release_everything();
    wait_until_idle(&mut app);
    assert_eq!(app.visible_names(), ["a1.NEF", "a2.NEF"]);
}

#[test]
fn ingest_leaves_the_user_where_they_went_when_photos_land_in_a_subfolder() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "{date}".into();
    });
    start_ingest(&mut app);
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
    });
    app.settle();

    gate.release_everything();
    wait_until_idle(&mut app);

    assert_eq!(app.visible_names(), ["x.jpg"]);
}

#[test]
fn a_folder_being_opened_is_not_left_for_the_subfolder_that_receives_photos() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    let chosen = elsewhere.path().to_owned();
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "{date}".into();
    });
    start_ingest(&mut app);
    let held = gate.clone();

    // One update, so the photo lands before the listing of the chosen folder can arrive.
    app.runtime.update(move |state, transaction| {
        state.open_folder(&chosen, transaction);
        held.release_everything();
        let deadline = Instant::now() + LONGEST_HELD;
        while !state.ingest.is_idle() {
            assert!(Instant::now() < deadline, "the card did not finish");
            std::thread::sleep(Duration::from_millis(2));
            state.apply_ingest_messages(transaction);
        }
    });
    app.settle();

    assert_eq!(app.visible_names(), ["x.jpg"]);
    let day_folder = shoot.destination().join("2026-12-01");
    assert!(day_folder.join("a1.NEF").is_file());
}

#[test]
fn a_scrolled_grid_is_not_left_for_the_subfolder_that_receives_photos() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let destination = shoot.destination();
    std::fs::create_dir_all(&destination).unwrap();
    for number in 0..200 {
        let contents = jpeg_taken_with("NIKON D5", "2026:11:01 10:00:00", 1);
        std::fs::write(destination.join(format!("x{number:03}.jpg")), contents).unwrap();
    }
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "{date}".into();
    });
    start_ingest(&mut app);
    // Capture times arriving after a scroll take the grid back to the first photo.
    app.wait_until("the destination's capture times", |state| {
        state.photos.has_read_every_photo()
    });
    super::grid_scrollbar::wheel_grid(&mut app, -400.0);
    assert!(app.state().browsing.grid().scroll_offset() > 0.0);

    gate.release_everything();
    wait_until_idle(&mut app);

    assert!(
        app.state()
            .folder
            .path
            .as_ref()
            .unwrap()
            .ends_with("match day")
    );
}

#[test]
fn navigation_and_selection_pass_over_photos_still_copying() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    gate.release(&["a1.NEF", "a2.NEF"]);
    wait_for_photos(&mut app, 2);
    let copying = index_of(app.state(), "a3.NEF");

    app.click(&format!("c{copying}"));
    app.press(Key::End);
    app.command_key('a');
    app.type_text("t");

    assert_eq!(
        app.state().browsing.cursor(),
        index_of(app.state(), "a2.NEF")
    );
    assert_eq!(app.selected().len(), 2);
    assert!(!app.state().photos.records()[copying].tagged);
    gate.release_everything();
    wait_until_idle(&mut app);
}

#[test]
fn photos_with_voice_memos_are_marked_and_play() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.jpg", 1), ("a2.jpg", 2)]);
    let silence = wav_of(16, &[0; 32_000]);
    std::fs::write(card.join("DCIM/100NCZ_6/a1.WAV"), silence).unwrap();
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    let with_memo = index_of(app.state(), "a1.jpg");
    let without = index_of(app.state(), "a2.jpg");

    assert!(app.shows(&format!("memo{with_memo}")));
    assert!(!app.shows(&format!("memo{without}")));

    app.type_text("e");
    assert!(app.shows(&format!("strip-memo{with_memo}")));
    assert!(app.shows("play-memo"));
    let memo = app.state().photos.records()[with_memo]
        .voice_memo
        .clone()
        .unwrap();
    app.type_text("p");
    assert!(app.state().voice_memos.is_playing(&memo));
    app.click("play-memo");
    assert!(!app.state().voice_memos.is_playing(&memo));
    app.press(Key::Right);
    assert!(!app.shows("play-memo"));
}

#[test]
fn a_folder_opened_from_disk_still_marks_its_voice_memos() {
    let folder = photo_folder(&[("a.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    std::fs::write(folder.path().join("a.WAV"), wav_of(16, &[0; 16])).unwrap();

    let app = open(&folder);

    assert!(app.shows("memo0"));
}

#[test]
fn another_folder_can_be_opened_while_the_cards_keep_copying() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    gate.release(&["a1.NEF"]);
    wait_for_photos(&mut app, 1);

    app.command_key('o');
    app.answer_folder_dialog(Some(elsewhere.path()), false);
    assert_eq!(app.visible_names(), ["x.jpg"]);
    assert!(app.shows_text("1 of 3"));
    gate.release(&["a2.NEF"]);
    app.wait_until("the second photo", |state| {
        state.ingest.runs[0]
            .progress(std::time::Instant::now())
            .done
            == 2
    });
    assert_eq!(app.visible_names(), ["x.jpg"]);

    let destination = shoot.destination();
    app.runtime
        .update(|state, transaction| state.open_folder(&destination, transaction));
    app.settle();

    wait_for_photos(&mut app, 2);
    assert_eq!(names_still_copying(app.state()), ["a3.NEF"]);
    gate.release_everything();
    wait_until_idle(&mut app);
    assert_eq!(app.visible_names(), ["a1.NEF", "a2.NEF", "a3.NEF"]);
}

#[test]
fn cancelling_a_card_removes_its_unfinished_photos_only() {
    let shoot = Shoot::new();
    let first = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let second = shoot.card("B", &[("b1.NEF", 4)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first, &second], &gate);
    start_ingest(&mut app);
    app.wait_until("placeholders", |state| {
        names_still_copying(state).len() == 4
    });

    app.click("cancel-run0");
    gate.release_everything();
    wait_until_idle(&mut app);

    assert!(names_still_copying(app.state()).is_empty());
    assert!(app.visible_names().contains(&"b1.NEF".to_owned()));
    assert!(!app.visible_names().contains(&"a3.NEF".to_owned()));
    assert!(app.state().browsing.order().grid().len() == app.state().browsing.order().len());
}

#[test]
fn ingesting_a_card_again_adds_nothing() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.runtime
        .update(|state, _| state.ingest.dismiss_summary());
    app.settle();

    start_ingest(&mut app);
    wait_until_idle(&mut app);

    assert_eq!(app.visible_names(), ["a1.NEF", "a2.NEF"]);
    assert_eq!(app.state().browsing.order().grid().len(), 2);
    assert_eq!(app.state().photos.photo_count(), 2);
}

#[test]
fn the_sheet_follows_cards_as_they_come_and_go() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let mut app = synthetic(5);

    app.command_key('g');
    assert!(app.shows_text("No cards"));
    let post = app.state().ingest.inbox.post();
    let detected = Card::open(&card).unwrap();
    post.send(IngestMessage::VolumeAppeared {
        card: detected.clone(),
        media: Media::Xqd,
    });
    wait_for_file_count(&mut app, 2, 2);
    assert!(app.shows_text("NIKON D5") && app.shows_text("XQD") && app.shows_text("2 files"));
    assert_eq!(
        app.state().ingest.available.all()[0].origin,
        CardOrigin::MountedVolume
    );

    post.send(IngestMessage::VolumeDisappeared(detected.id()));
    app.settle();
    assert!(app.shows_text("No cards"));
}

#[test]
fn the_sheet_remembers_its_choices_and_adds_a_folder_as_a_card() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let mut app = synthetic(5);
    app.command_key('g');

    app.click("add-card-folder");
    app.runtime.resolve_file_dialog(Some(card)).unwrap();
    app.settle();
    app.click("destination-browse");
    app.runtime
        .resolve_file_dialog(Some(shoot.destination()))
        .unwrap();
    app.settle();
    app.click("verify");

    assert!(app.shows_text("Subfolder") && app.state().ingest.can_start(None, &[]));
    let saved = app.saved_state().ingest_options;
    assert!(!saved.verify);
    assert_eq!(saved.destination, Some(shoot.destination()));
    app.click("card-check0");
    assert!(app.is_disabled("start-ingest"));
    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));
}

fn add_folder_as_card(app: &mut Harness, folder: PathBuf) {
    app.click("add-card-folder");
    app.runtime.resolve_file_dialog(Some(folder)).unwrap();
    app.settle();
}

fn wait_for_file_count(app: &mut Harness, kept: u32, total: u32) {
    app.wait_until("the file count", move |state| {
        let filters = state.ingest.options.ingest_filters();
        state.ingest.available.all().iter().any(|known| {
            known.selection(&filters).is_some_and(|selection| {
                (selection.count.kept, selection.count.total) == (kept, total)
            })
        })
    });
}

#[test]
fn a_folder_added_as_a_card_can_be_removed_but_a_mounted_card_cannot() {
    let shoot = Shoot::new();
    let folder = shoot.card("A", &[("a1.NEF", 1)]);
    let mounted = shoot.card("NIKON D5", &[("b1.NEF", 1)]);
    let mut app = synthetic(5);
    app.command_key('g');
    add_folder_as_card(&mut app, folder);
    app.state()
        .ingest
        .inbox
        .post()
        .send(IngestMessage::VolumeAppeared {
            card: Card::open(&mounted).unwrap(),
            media: Media::Xqd,
        });
    app.wait_until("both cards", |state| {
        state.ingest.available.all().len() == 2
    });
    assert!(app.shows("remove-card0") ^ app.shows("remove-card1"));

    let removable = if app.shows("remove-card0") {
        "remove-card0"
    } else {
        "remove-card1"
    };
    app.click(removable);

    let remaining = app.state().ingest.available.all();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].origin, CardOrigin::MountedVolume);
}

#[test]
fn refreshing_the_cards_counts_the_files_again() {
    let shoot = Shoot::new();
    let folder = shoot.card("A", &[("a1.NEF", 1)]);
    let mut app = synthetic(5);
    app.command_key('g');
    add_folder_as_card(&mut app, folder.clone());
    wait_for_file_count(&mut app, 1, 1);
    std::fs::write(folder.join("DCIM/100NCZ_6/a2.NEF"), b"x").unwrap();

    app.click("refresh-cards");

    wait_for_file_count(&mut app, 2, 2);
    assert!(app.shows_text("2 files"));
}

#[test]
fn the_file_count_shows_how_many_files_the_filters_keep() {
    let shoot = Shoot::new();
    let folder = shoot.card("A", &[("a1.NEF", 1), ("a2.jpg", 2), ("a3.jpg", 3)]);
    let mut app = synthetic(5);
    app.command_key('g');
    add_folder_as_card(&mut app, folder);
    wait_for_file_count(&mut app, 3, 3);

    app.runtime
        .update(|state, _| state.set_ingest_file_types(IngestFileTypes::Raw));

    wait_for_file_count(&mut app, 1, 3);
    app.settle();
    assert!(app.shows_text("1 of 3"));
}

#[test]
fn turning_rated_only_on_counts_the_rated_photos_and_is_remembered() {
    let shoot = Shoot::new();
    let folder =
        shoot.card_rated_in_camera("A", &[("a1.NEF", 1, 3), ("a2.NEF", 2, 0), ("a3.NEF", 3, 5)]);
    let mut app = synthetic(5);
    app.command_key('g');
    add_folder_as_card(&mut app, folder);
    wait_for_file_count(&mut app, 3, 3);

    app.click("rated-only");

    wait_for_file_count(&mut app, 2, 3);
    app.settle();
    assert!(app.shows_text("2 of 3"));
    assert!(app.saved_state().ingest_options.rated_only);
}

#[test]
fn a_destination_on_the_card_is_refused_before_anything_changes() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    let on_the_card = card.join("photos");
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(on_the_card.clone());
    });

    start_ingest(&mut app);

    assert!(app.shows_text("Destination is on a card"));
    assert!(!on_the_card.exists());
    assert!(app.state().ingest.runs.is_empty());
}

#[test]
fn ingest_has_its_own_settings_tab() {
    let mut app = synthetic(5);

    app.runtime.update(|state, transaction| {
        state.apply(Action::OpenSettings, transaction);
    });
    app.settle();
    app.click("tab-ingest");

    assert!(app.shows("destination-browse") && app.shows("rename-toggle"));
    assert!(!app.shows("rename-template"));
    app.click("rename-toggle");
    assert!(app.shows("rename-template"));
}

#[test]
fn cards_added_while_ingest_runs_join_it_with_the_settings_it_started_with() {
    let shoot = Shoot::new();
    let first = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let second = shoot.card("B", &[("b1.NEF", 3)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&first], &gate);
    start_ingest(&mut app);
    app.wait_until("placeholders", |state| {
        names_still_copying(state).len() == 2
    });
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "{date}".into();
        state.ingest.options.verify = true;
        state.add_card_folder(&second);
    });
    app.settle();

    app.command_key('g');
    app.click("destination-browse");
    let asked_for_a_destination = app
        .runtime
        .resolve_file_dialog(Some(shoot.root.path().into()));
    app.click("start-ingest");
    app.wait_until("the second card", |state| {
        names_still_copying(state).len() == 3
    });
    gate.release_everything();
    wait_until_idle(&mut app);

    assert!(asked_for_a_destination.is_err());
    let destination = crate::state::canonical(&shoot.destination());
    for name in ["a1.NEF", "a2.NEF", "b1.NEF"] {
        let landed = &app.state().photos.records()[index_of(app.state(), name)].path;
        assert_eq!(landed.parent(), Some(destination.as_path()), "{name}");
    }
}

#[test]
fn the_sheet_fields_are_free_again_once_every_card_is_done() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    wait_until_idle(&mut app);

    app.command_key('g');

    assert!(!app.state().ingest.settings_are_locked());
    app.click("destination-browse");
    assert!(
        app.runtime
            .resolve_file_dialog(Some(shoot.root.path().into()))
            .is_ok()
    );
}

fn close_response_while(app: &mut Harness) -> CloseResponse {
    let answer = Rc::new(Cell::new(CloseResponse::Close));
    let given = answer.clone();
    app.runtime
        .update(move |state, _| given.set(state.ask_before_closing()));
    app.settle();
    answer.get()
}

#[test]
fn closing_while_ingest_runs_asks_first_and_keeps_running_leaves_it_alone() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    assert_eq!(close_response_while(&mut app), CloseResponse::Close);
    start_ingest(&mut app);
    app.wait_until("placeholders", |state| {
        names_still_copying(state).len() == 2
    });

    assert_eq!(close_response_while(&mut app), CloseResponse::Defer);
    assert!(app.shows_text("Ingest is running"));
    assert!(app.shows("quit") && app.shows("keep-running"));
    app.click("keep-running");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert!(!app.state().ingest.is_idle());
    close_response_while(&mut app);
    app.press(Key::Escape);
    assert!(matches!(app.state().overlay.top, Overlay::None));
    gate.release_everything();
    wait_until_idle(&mut app);
    assert_eq!(close_response_while(&mut app), CloseResponse::Close);
}

#[test]
fn the_question_goes_away_when_the_last_card_finishes() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    app.wait_until("a placeholder", |state| {
        names_still_copying(state).len() == 1
    });
    close_response_while(&mut app);

    gate.release_everything();
    wait_until_idle(&mut app);

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn quitting_from_the_question_closes_the_dialog() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    app.wait_until("a placeholder", |state| {
        names_still_copying(state).len() == 1
    });
    close_response_while(&mut app);

    app.click("quit");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    gate.release_everything();
}

#[test]
fn keep_running_dismisses_every_dialog_the_quit_question_covered() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    app.wait_until("a placeholder", |state| {
        names_still_copying(state).len() == 1
    });

    app.command_key(',');
    app.click("tab-metadata");
    app.click("template-edit");
    assert_eq!(close_response_while(&mut app), CloseResponse::Defer);
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));

    app.click("keep-running");
    assert!(matches!(app.state().overlay.top, Overlay::None));
    gate.release_everything();
    wait_until_idle(&mut app);

    app.click("c0");
    app.command_key('t');
    app.click("template-new");
    app.click("editor-close");

    assert!(matches!(app.state().overlay.top, Overlay::None));
}

#[test]
fn ingested_photos_are_numbered_by_the_template() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    let template = shoot.template(LEIPZIG_TEMPLATE);
    app.runtime.update(|state, _| {
        state.set_metadata_template(Some(template));
    });
    start_ingest(&mut app);
    wait_until_idle(&mut app);

    app.type_text("e");
    app.wait_for_the_current_fields();

    assert_eq!(
        app.state().current_fields().unwrap().description.as_deref(),
        Some("NIKON D5 frame 1")
    );
}

#[test]
fn a_photo_mechanic_template_reaches_the_sidecars_and_the_grid_while_ingesting() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a2.jpg", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    let template = shoot.root.path().join("agency.xmp");
    std::fs::write(&template, super::metadata::AGENCY_TEMPLATE).unwrap();
    app.runtime.update(move |state, _| {
        state.set_metadata_template(Some(template));
    });
    start_ingest(&mut app);
    gate.release(&["a1.NEF"]);
    wait_for_photos(&mut app, 1);

    let first = index_of(app.state(), "a1.NEF");
    let landed = &app.state().photos.records()[first];
    assert_eq!(landed.rating, Rating::new(4).unwrap());
    assert_eq!(landed.label, Some(photorig_core::ColorLabel::Red));
    assert!(!app.state().photos.records()[first].tagged);
    app.type_text("t");
    gate.release_everything();
    wait_until_idle(&mut app);
    app.runtime.update(|state, _| state.save_before_closing());

    let saved = |name: &str| -> PhotoMetadata {
        let path = app.state().photos.records()[index_of(app.state(), name)]
            .path
            .clone();
        read_photo_metadata(&path).unwrap()
    };
    for name in ["a1.NEF", "a2.jpg", "a3.NEF"] {
        let metadata = saved(name);
        assert_eq!(metadata.fields.city.as_deref(), Some("Degerfors"), "{name}");
        assert_eq!(metadata.rating, Rating::new(4).unwrap(), "{name}");
        assert_eq!(
            metadata.fields.creator_email.as_deref(),
            Some("agency@example.com"),
            "{name}"
        );
    }
    assert!(saved("a1.NEF").tagged);
    assert!(!saved("a3.NEF").tagged);
}

#[test]
fn a_video_on_the_card_lands_with_its_picture_and_the_template_in_its_own_sidecar() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let clip = movie_with_picture(75, &grey_jpeg(160, 90));
    std::fs::write(card.join("DCIM/100NCZ_6/a2.MOV"), clip).unwrap();
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    let template = shoot.template(LEIPZIG_TEMPLATE);
    app.runtime.update(|state, _| {
        state.set_metadata_template(Some(template));
    });
    start_ingest(&mut app);
    app.wait_until("placeholders", |state| {
        names_still_copying(state) == ["a1.NEF", "a2.MOV"]
    });

    gate.release_everything();
    wait_until_idle(&mut app);
    wait_for_photos(&mut app, 2);
    let video = index_of(app.state(), "a2.MOV");
    app.wait_until("the picture of the video", |state| {
        state.loader.video_picture_size(video).is_some()
    });
    app.settle();

    assert_eq!(app.visible_names(), ["a1.NEF", "a2.MOV"]);
    assert!(app.shows(&format!("video{video}-length")));
    assert!(app.shows_text("2 copied"));
    assert!(app.shows_text("1 card"));
    let path = app.state().photos.records()[video].path.clone();
    assert!(path.with_extension("MOV.xmp").is_file());
    let written = read_photo_metadata(&path).unwrap();
    assert_eq!(written.fields.city.as_deref(), Some("Leipzig"));
}

#[test]
fn a_video_whose_sidecar_cannot_be_written_still_lands_and_is_reported() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    std::fs::write(card.join("DCIM/100NCZ_6/a2.MOV"), movie_of(75)).unwrap();
    std::fs::create_dir_all(shoot.destination()).unwrap();
    let in_the_way = shoot.destination().join("a2.MOV.xmp");
    std::fs::write(&in_the_way, "another file's").unwrap();
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    let template = shoot.template(LEIPZIG_TEMPLATE);
    app.runtime.update(|state, _| {
        state.set_metadata_template(Some(template));
    });

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    wait_for_photos(&mut app, 2);

    assert_eq!(app.visible_names(), ["a1.NEF", "a2.MOV"]);
    assert!(app.shows_text("Metadata not applied: a2.MOV"));
    assert_eq!(
        std::fs::read_to_string(in_the_way).unwrap(),
        "another file's"
    );
}

fn rating_on_disk(app: &Harness, name: &str) -> Rating {
    let path = app.state().photos.records()[index_of(app.state(), name)]
        .path
        .clone();
    read_photo_metadata(&path).unwrap().rating
}

#[test]
fn the_rating_set_in_the_camera_reaches_the_sidecar_and_the_grid_without_any_template() {
    let shoot = Shoot::new();
    let card =
        shoot.card_rated_in_camera("A", &[("a1.NEF", 1, 3), ("a2.NEF", 2, 0), ("a3.NEF", 3, 5)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.runtime.update(|state, _| state.save_before_closing());

    assert_eq!(rating_on_disk(&app, "a1.NEF"), Rating::new(3).unwrap());
    assert_eq!(rating_on_disk(&app, "a2.NEF"), Rating::default());
    assert_eq!(rating_on_disk(&app, "a3.NEF"), Rating::new(5).unwrap());
    app.wait_until("the camera ratings in the grid", |state| {
        let shown = |name: &str| state.photos.records()[index_of(state, name)].rating;
        (shown("a1.NEF"), shown("a2.NEF"), shown("a3.NEF"))
            == (
                Rating::new(3).unwrap(),
                Rating::default(),
                Rating::new(5).unwrap(),
            )
    });
}

#[test]
fn a_rating_the_card_sidecar_already_holds_beats_the_one_set_in_the_camera() {
    let shoot = Shoot::new();
    let card = shoot.card_rated_in_camera("A", &[("a1.NEF", 1, 3), ("a2.NEF", 2, 3)]);
    let on_card = card.join("DCIM/100NCZ_6/a1.xmp");
    std::fs::write(
        on_card,
        photorig_meta::packet_for(&PhotoMetadata {
            rating: Rating::new(1).unwrap(),
            ..PhotoMetadata::default()
        }),
    )
    .unwrap();
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);

    start_ingest(&mut app);
    wait_until_idle(&mut app);

    assert_eq!(rating_on_disk(&app, "a1.NEF"), Rating::new(1).unwrap());
    assert_eq!(rating_on_disk(&app, "a2.NEF"), Rating::new(3).unwrap());
}

#[test]
fn a_rating_set_while_photos_are_still_copying_is_not_replaced_by_the_cameras() {
    let shoot = Shoot::new();
    let card = shoot.card_rated_in_camera("A", &[("a1.NEF", 1, 3), ("a2.NEF", 2, 3)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    start_ingest(&mut app);
    gate.release(&["a1.NEF"]);
    wait_for_photos(&mut app, 1);
    let first = index_of(app.state(), "a1.NEF");
    app.wait_until("the camera rating of the first photo", |state| {
        state.photos.records()[first].rating == Rating::new(3).unwrap()
    });

    app.type_text("5");
    gate.release_everything();
    wait_until_idle(&mut app);
    app.runtime.update(|state, _| state.save_before_closing());

    assert_eq!(
        app.state().photos.records()[first].rating,
        Rating::new(5).unwrap()
    );
    assert_eq!(rating_on_disk(&app, "a1.NEF"), Rating::new(5).unwrap());
    assert_eq!(rating_on_disk(&app, "a2.NEF"), Rating::new(3).unwrap());
}

fn wait_for_first_file_of_every_card(app: &mut Harness) {
    app.wait_until("the first file of each card", |state| {
        let filters = state.ingest.options.ingest_filters();
        let cards = state.ingest.available.all();
        !cards.is_empty()
            && cards
                .iter()
                .all(|known| known.first_file(&filters).is_some())
    });
}

#[test]
fn the_sheet_says_where_the_first_file_will_land() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a2.NEF", 2), ("a1.NEF", 1)]);
    let mut app = synthetic(5);
    let destination = shoot.destination();
    app.runtime
        .update(|state, _| state.ingest.options.destination = Some(destination));
    app.command_key('g');
    assert!(!app.shows("landing-line"));

    add_folder_as_card(&mut app, card);
    wait_for_first_file_of_every_card(&mut app);
    app.settle();

    assert!(app.shows_text("→ …/match day/a1.NEF"));
}

#[test]
fn the_landing_line_follows_the_subfolder_template() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let mut app = synthetic(5);
    let destination = shoot.destination();
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destination);
        state.ingest.options.folder_template = "{date}".into();
    });
    app.command_key('g');

    add_folder_as_card(&mut app, card);
    wait_for_first_file_of_every_card(&mut app);
    app.settle();

    assert!(app.shows_text("→ …/match day/2026-12-01/a1.NEF"));
}

#[test]
fn the_eject_choice_is_remembered() {
    let mut app = synthetic(5);
    app.command_key('g');

    app.click("eject-when-done");

    assert!(app.state().ingest.options.eject_when_done);
    assert!(app.saved_state().ingest_options.eject_when_done);
}

fn mounted_card_ready_to_ingest(shoot: &Shoot, gate: &Gate) -> (Harness, photorig_core::CardId) {
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1)]);
    let mut app = synthetic(5);
    let destination = shoot.destination();
    let wrapper = gate.holding_each_photo();
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destination);
        state.ingest.writer_wrapper_for_tests = Some(wrapper);
        state.voice_memos.speaker = Speaker::Silent;
    });
    let mounted = Card::open(&card).unwrap();
    let id = mounted.id();
    app.state()
        .ingest
        .inbox
        .post()
        .send(IngestMessage::VolumeAppeared {
            card: mounted,
            media: Media::Xqd,
        });
    app.wait_until("the card", |state| state.ingest.available.all().len() == 1);
    (app, id)
}

fn notice_of(app: &Harness) -> String {
    app.state()
        .notices
        .toast()
        .as_ref()
        .map(|toast| toast.message.clone())
        .unwrap_or_default()
}

// The test card is on the system drive, so this would ask Windows to eject C:.
#[cfg(not(windows))]
#[test]
fn a_card_that_cannot_be_ejected_says_so_in_a_terse_notice() {
    let shoot = Shoot::new();
    let (mut app, _) = mounted_card_ready_to_ingest(&shoot, &Gate::default());
    app.command_key('g');

    app.click("eject-card0");

    app.wait_until("the eject notice", |state| {
        state
            .notices
            .toast()
            .as_ref()
            .is_some_and(|toast| toast.message == "Cannot eject NIKON D5")
    });
    assert!(app.state().ingest.ejecting.is_empty());
    app.click("toast-details");
    assert!(shown_details(&app).is_some_and(|reason| !reason.is_empty()));
    assert!(matches!(app.state().overlay.top, Overlay::Ingest));
}

#[test]
fn a_card_cannot_be_ejected_while_it_is_copying() {
    let shoot = Shoot::new();
    let gate = Gate::default();
    let (mut app, card) = mounted_card_ready_to_ingest(&shoot, &gate);
    start_ingest(&mut app);
    app.wait_until("the copy to start", |state| state.ingest.is_copying(card));

    assert!(!app.state().ingest.can_eject_card(card));
    app.runtime
        .update(|state, _| state.eject_card_in_background(card));

    assert!(app.state().ingest.ejecting.is_empty());
    gate.release_everything();
    wait_until_idle(&mut app);
}

// The test card is on the system drive, so this would ask Windows to eject C:.
#[cfg(not(windows))]
#[test]
fn a_finished_card_is_ejected_when_the_switch_is_on() {
    let shoot = Shoot::new();
    let gate = Gate::default();
    gate.release_everything();
    let (mut app, _) = mounted_card_ready_to_ingest(&shoot, &gate);
    app.runtime
        .update(|state, _| state.ingest.options.eject_when_done = true);

    start_ingest(&mut app);
    wait_until_idle(&mut app);

    app.wait_until("the eject attempt", |state| {
        state
            .notices
            .toast()
            .as_ref()
            .is_some_and(|toast| toast.message == "Cannot eject NIKON D5")
    });
}

#[test]
fn a_finished_card_stays_when_the_switch_is_off() {
    let shoot = Shoot::new();
    let gate = Gate::default();
    gate.release_everything();
    let (mut app, _) = mounted_card_ready_to_ingest(&shoot, &gate);

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.state().ingest.ejecting.is_empty());
    assert!(!notice_of(&app).contains("eject"));
}

fn remove_the_card_after_adding_it(card: &Path) {
    std::fs::remove_dir_all(card).unwrap();
}

#[test]
fn an_unreadable_card_reads_short_in_the_summary_with_its_reason_behind_the_icon() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1)]);
    let shown_card =
        photorig_core::path::display_path(&photorig_core::path::canonicalize(&card).unwrap());
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    remove_the_card_after_adding_it(&card);

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();

    assert_eq!(notice_of(&app), "Card unreadable");
    app.click("ingest-summary-details");
    let reason = shown_details(&app).expect("the details are open");
    assert!(reason.starts_with("NIKON D5: "), "{reason}");
    assert!(reason.contains(&shown_card), "{reason}");
    assert!(app.shows("ingest-summary"));
}

#[test]
fn a_rejected_card_among_copying_ones_keeps_its_reason_behind_the_icon_on_its_row() {
    let shoot = Shoot::new();
    let missing = shoot.card("A", &[("a1.NEF", 1)]);
    let shown_missing =
        photorig_core::path::display_path(&photorig_core::path::canonicalize(&missing).unwrap());
    let copying = shoot.card("B", &[("b1.NEF", 2)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&missing, &copying], &gate);
    remove_the_card_after_adding_it(&missing);

    start_ingest(&mut app);
    app.wait_until("the rejection", |state| {
        state
            .ingest
            .runs
            .iter()
            .any(|run| run.rejection().is_some())
    });
    app.settle();
    let rejected = app
        .state()
        .ingest
        .runs
        .iter()
        .find(|run| run.rejection().is_some())
        .map(|run| run.card)
        .unwrap();

    assert!(app.shows_text("Card unreadable"));
    app.click(&format!("card{}-details", rejected.0));
    let reason = shown_details(&app).expect("the details are open");
    assert!(reason.contains(&shown_missing), "{reason}");

    gate.release_everything();
    wait_until_idle(&mut app);
}

fn refusing_files(names: &[&str], gate: &Gate) -> WriterWrapper {
    let refused: HashSet<String> = names.iter().map(|name| (*name).to_owned()).collect();
    let held = gate.holding_each_photo();
    Box::new(move |writer: MetadataWriter| -> MetadataWriter {
        let refused = refused.clone();
        let held = held(writer);
        Box::new(move |file| {
            let source = &file.record.source.as_ref().unwrap().original_path;
            let name = source.file_name().unwrap().to_string_lossy().into_owned();
            match refused.contains(&name) {
                true => Err(format!("{name} was refused")),
                false => held(file),
            }
        })
    })
}

fn ingest_refusing(shoot: &Shoot, cards: &[&Path], refused: &[&str], gate: &Gate) -> Harness {
    let mut app = ready_to_ingest(shoot, cards, gate);
    let wrapper = refusing_files(refused, gate);
    app.runtime
        .update(|state, _| state.ingest.writer_wrapper_for_tests = Some(wrapper));
    start_ingest(&mut app);
    app
}

#[test]
fn the_summary_reads_the_count_and_keeps_each_failed_file_and_its_reason_behind_the_icon() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ingest_refusing(&shoot, &[&card], &["a1.NEF", "a3.NEF"], &gate);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.shows_text("1 copied, 2 failed"));
    assert!(app.shows_text("1 card"));
    assert_eq!(shown_details(&app), None);
    app.click("ingest-summary-details");

    assert_eq!(
        shown_details(&app).as_deref(),
        Some("a1.NEF\nmetadata: a1.NEF was refused\n\na3.NEF\nmetadata: a3.NEF was refused")
    );
    assert!(app.shows("ingest-summary"));
}

#[test]
fn a_card_row_with_failures_lists_them_while_other_cards_still_copy() {
    let shoot = Shoot::new();
    let failing = shoot.card("A", &[("a1.NEF", 1)]);
    let copying = shoot.card("B", &[("b1.NEF", 2)]);
    let gate = Gate::default();
    let mut app = ingest_refusing(&shoot, &[&failing, &copying], &["a1.NEF"], &gate);
    app.wait_until("the first card to finish", |state| {
        state
            .ingest
            .runs
            .iter()
            .filter(|run| run.is_copying())
            .count()
            == 1
    });
    app.settle();
    let failed = app.state().ingest.runs[0].card;

    assert!(app.shows_text("1 failed"));
    app.click(&format!("card{}-details", failed.0));

    assert_eq!(
        shown_details(&app).as_deref(),
        Some("a1.NEF\nmetadata: a1.NEF was refused")
    );
    gate.release_everything();
    wait_until_idle(&mut app);
}

#[test]
fn a_long_list_of_failed_files_is_cut_off_and_says_how_many_more_there_are() {
    let shoot = Shoot::new();
    let names: Vec<String> = (1..=23).map(|number| format!("a{number:02}.NEF")).collect();
    let photos: Vec<(&str, u32)> = names.iter().map(String::as_str).zip(1..).collect();
    let card = shoot.card("NIKON D5", &photos);
    let refused: Vec<&str> = names.iter().map(String::as_str).collect();
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ingest_refusing(&shoot, &[&card], &refused, &gate);
    wait_until_idle(&mut app);
    app.settle();

    app.click("ingest-summary-details");

    let details = shown_details(&app).expect("the details are open");
    assert!(details.contains("a20.NEF\n"), "{details}");
    assert!(!details.contains("a21.NEF"), "{details}");
    assert!(details.ends_with("\n\nand 3 more"), "{details}");
}

#[cfg(unix)]
#[test]
fn a_file_the_card_will_not_give_up_is_listed_with_the_systems_reason() {
    use std::os::unix::fs::PermissionsExt;

    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let unreadable = card.join("DCIM/100NCZ_6/a2.NEF");
    std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();
    app.click("ingest-summary-details");

    let details = shown_details(&app).expect("the details are open");
    assert!(details.starts_with("a2.NEF\ncannot read "), "{details}");
    assert!(details.contains("Permission denied"), "{details}");
}

#[test]
fn an_ingest_without_failures_offers_no_details() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.shows("ingest-summary"));
    assert!(!app.shows("ingest-summary-details"));
}

#[test]
fn the_ingest_sheet_stays_inside_a_short_window() {
    let options = Options {
        synthetic_count: 5,
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), SHORT_WINDOW);
    app.runtime.update(|state, transaction| {
        state.apply(Action::Ingest, transaction);
    });
    app.settle();

    for key in ["ingest-sheet", "start-ingest"] {
        assert_inside_window(key, rect_of(&app, key));
    }
}

#[test]
fn the_card_list_ends_under_its_last_card() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let mut app = synthetic(5);
    app.command_key('g');

    add_folder_as_card(&mut app, card);

    let [_, list_top, _, list_height] = rect_of(&app, "card-list");
    let [_, row_top, _, row_height] = rect_of(&app, "card0");
    assert_eq!(list_top + list_height, row_top + row_height);
}

#[test]
fn a_card_stays_listed_in_a_short_window_with_rename_on() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let options = Options {
        synthetic_count: 5,
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), SHORT_WINDOW);
    let destination = shoot.destination();
    app.runtime
        .update(|state, _| state.ingest.options.destination = Some(destination));
    app.command_key('g');
    add_folder_as_card(&mut app, card);
    wait_for_first_file_of_every_card(&mut app);

    app.click("rename-toggle");

    let [.., list_height] = rect_of(&app, "card-list");
    let [.., row_height] = rect_of(&app, "card0");
    assert!(
        list_height >= row_height,
        "the card list is {list_height} high"
    );
    assert!(app.shows("landing-line"));
    assert_inside_window("start-ingest", rect_of(&app, "start-ingest"));
}

// A TIFF whose Exif directory carries the body serial number (tag 0xA431, ASCII).
fn nef_from_camera(serial: &str) -> Vec<u8> {
    const EXIF_DIRECTORY_AT: u32 = 8 + 2 + 12 + 4;
    const SERIAL_AT: u32 = EXIF_DIRECTORY_AT + 2 + 12 + 4;
    let serial = format!("{serial:\0<8}");
    let entry = |tag: u16, kind: u16, count: u32, value: u32| {
        let mut entry = tag.to_le_bytes().to_vec();
        entry.extend(kind.to_le_bytes());
        entry.extend(count.to_le_bytes());
        entry.extend(value.to_le_bytes());
        entry
    };
    [
        b"II*\0\x08\0\0\0\x01\0".to_vec(),
        entry(0x8769, 4, 1, EXIF_DIRECTORY_AT),
        vec![0; 4],
        vec![1, 0],
        entry(0xA431, 2, serial.len() as u32, SERIAL_AT),
        vec![0; 4],
        serial.into_bytes(),
    ]
    .concat()
}

#[test]
fn hot_codes_sort_and_caption_two_cameras_by_serial_and_by_the_name_on_the_card() {
    let shoot = Shoot::new();
    let card_of = |card: &str, name: &str, serial: &str| {
        let root = shoot.root.path().join(card);
        let folder = root.join("DCIM/100NCZ_6");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(name), nef_from_camera(serial)).unwrap();
        root
    };
    let by_serial = card_of("A", "DSC_0001.NEF", "6012345");
    let by_name = card_of("B", "JDX_0001.NEF", "999");
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&by_serial, &by_name], &gate);
    let codes = shoot.root.path().join("codes.txt");
    std::fs::write(
        &codes,
        "//==\t{serial}\n//==\t{fbas:0,3}\n//##\tfull\tlast\n\
         6012345\tAlex Example\tExample\nJDX\tJane Doe\tDoe\n",
    )
    .unwrap();
    let template = shoot.template(
        "[[entry]]\nfield = \"description\"\nmode = \"replace\"\nvalue = \"[full], {fbas}\"\n",
    );
    app.runtime.update(|state, _| {
        state.settings.code_replacement_files = vec![codes];
        state.apply_metadata_settings();
        state.set_metadata_template(Some(template));
        state.ingest.options.folder_template = "[last]/selects".into();
        state.ingest.options.rename = true;
        state.ingest.options.file_name_template = "shot_{seq}".into();
    });
    start_ingest(&mut app);
    wait_until_idle(&mut app);

    for (folder, full_name) in [("Example", "Alex Example"), ("Doe", "Jane Doe")] {
        let landed = shoot.destination().join(folder).join("selects");
        let photo = std::fs::read_dir(&landed)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|kind| kind == "NEF"))
            .unwrap();
        let stem = photo.file_stem().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            read_photo_metadata(&photo).unwrap().fields.description,
            Some(format!("{full_name}, {stem}"))
        );
    }
}

// The wrapper lasts as long as the engine, so what it fails is failed only the first time.
fn panicking_once_on(name: &'static str) -> WriterWrapper {
    let failed = Arc::new(AtomicBool::new(false));
    Box::new(move |writer: MetadataWriter| -> MetadataWriter {
        let failed = failed.clone();
        Box::new(move |file| {
            let source = &file.record.source.as_ref().unwrap().original_path;
            let fails = source.ends_with(name) && !failed.swap(true, Ordering::SeqCst);
            assert!(!fails, "writing the metadata fails");
            writer(file)
        })
    })
}

fn status_of<'a>(app: &'a Harness, name: &str) -> &'a CardStatus {
    let run = app.state().ingest.runs.iter().find(|run| run.name == name);
    &run.unwrap().status
}

#[test]
fn a_card_whose_copy_panics_fails_and_the_others_and_the_next_ingest_go_on() {
    let shoot = Shoot::new();
    let failing = shoot.card("FIRST", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let other = shoot.card("SECOND", &[("b1.NEF", 3)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&failing, &other], &gate);
    app.runtime.update(|state, _| {
        state.ingest.writer_wrapper_for_tests = Some(panicking_once_on("a1.NEF"))
    });

    start_ingest(&mut app);
    wait_until_idle(&mut app);

    assert!(matches!(status_of(&app, "FIRST"), CardStatus::Failed(_)));
    assert_eq!(status_of(&app, "SECOND"), &CardStatus::Done);
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    assert_eq!(status_of(&app, "FIRST"), &CardStatus::Done);
}

#[test]
fn an_ingest_that_panics_before_any_card_starts_fails_them_and_the_next_one_runs() {
    let shoot = Shoot::new();
    let card = shoot.card("FIRST", &[("a1.NEF", 1)]);
    let gate = Gate::default();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    app.runtime.update(|state, _| {
        let failed = AtomicBool::new(false);
        state.ingest.writer_wrapper_for_tests = Some(Box::new(move |writer| {
            assert!(failed.swap(true, Ordering::SeqCst), "starting fails");
            writer
        }));
    });

    start_ingest(&mut app);
    wait_until_idle(&mut app);

    assert!(matches!(status_of(&app, "FIRST"), CardStatus::Rejected(_)));
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    assert_eq!(status_of(&app, "FIRST"), &CardStatus::Done);
}
