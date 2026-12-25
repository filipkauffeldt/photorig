use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use photorig_core::{Action, MetadataFields, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::{Mods, Tx};

use super::marking::{AutoAdvance, Mark};
use super::{Folder, Keys, State};
use crate::library::{self, Item};
use crate::loader::Loader;
use crate::metadata::{EditedPhotos, Field, SidecarStore};
use crate::shooting_info::tests::jpeg_with_exposure;
use crate::state::{Choice, FlagOption, MarkOption};

const CAPTION: &str = "Away fans arrive";

fn folder_with_a_captioned_jpeg() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    let jpeg = folder.path().join("a.jpg");
    std::fs::write(&jpeg, jpeg_with_exposure(1)).unwrap();
    let captioned = PhotoMetadata {
        fields: MetadataFields {
            description: Some(CAPTION.into()),
            ..MetadataFields::default()
        },
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&jpeg, &captioned).unwrap();
    folder
}

pub(super) fn state_over(folder: &Path, decode_inline: bool) -> State {
    let folder = Folder::at(folder);
    let listing = library::items_in_folders(&folder.members).unwrap();
    let items: Arc<[Item]> = listing.items.into();
    let loader = Arc::new(Loader::new(items.clone(), decode_inline));
    let mut state = State::new(&items, loader, Keys::new(None), 1440.0);
    state.browsing.stage_grid_width(868.0);
    state.folder = folder;
    state.folder.files_not_shown = listing.files_not_shown;
    state.metadata = EditedPhotos::new(SidecarStore::new());
    state
}

fn state_showing_the_first_photo(folder: &Path) -> State {
    let mut state = state_over(folder, false);
    state.show_current_photo_in_inspector();
    state
}

fn jpeg_of(folder: &Path) -> PathBuf {
    folder.join("a.jpg")
}

fn wait_until(state: &mut State, awaited: &str, done: impl Fn(&State) -> bool) {
    let give_up = Instant::now() + Duration::from_secs(30);
    while Instant::now() < give_up {
        state.apply_metadata_events(&mut Tx::default());
        if done(state) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("timed out waiting for {awaited}");
}

fn caption_in_the_inspector(state: &State) -> &str {
    &state.inspector.editor(Field::Description).text.text
}

#[test]
fn moving_the_cursor_to_a_jpeg_reads_nothing_before_it_returns() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;

    state.show_current_photo_in_inspector();

    assert!(!state.metadata.is_open(photo));
    assert_eq!(state.current_fields(), None);
    assert_eq!(state.photos.shooting_info_of(photo).unwrap().size, None);
}

#[test]
fn the_inspector_shows_the_caption_and_the_size_once_the_reads_land() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;
    state.show_current_photo_in_inspector();

    wait_until(&mut state, "the reads", |state| {
        state.current_fields().is_some() && state.photos.has_read_shooting_info_of(photo)
    });

    assert_eq!(caption_in_the_inspector(&state), CAPTION);
    assert_eq!(
        state.photos.shooting_info_of(photo).unwrap().size,
        Some((48, 32))
    );
    assert_eq!(state.photos.records()[0].shooting.iso, Some(1600));
}

#[test]
fn an_inline_loader_reads_the_photo_before_the_call_returns() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), true);
    let photo = state.photos.records()[0].id;

    state.show_current_photo_in_inspector();

    assert!(state.metadata.is_open(photo));
    assert_eq!(caption_in_the_inspector(&state), CAPTION);
    assert_eq!(
        state.photos.shooting_info_of(photo).unwrap().size,
        Some((48, 32))
    );
}

#[test]
fn rating_a_photo_before_its_read_lands_keeps_its_caption_on_disk_and_on_screen() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    state.click(0, Mods::default());

    state.mark(
        Mark::Rate(Rating::new(3).unwrap()),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );

    assert_eq!(caption_in_the_inspector(&state), CAPTION);
    state.metadata.wait_for_saves();
    let saved = read_photo_metadata(&jpeg_of(folder.path())).unwrap();
    assert_eq!(saved.fields.description.as_deref(), Some(CAPTION));
    assert_eq!(saved.rating, Rating::new(3).unwrap());
}

#[test]
fn a_late_read_does_not_replace_what_was_edited_in_the_meantime() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    state.click(0, Mods::default());
    state.mark(
        Mark::Rate(Rating::new(3).unwrap()),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );
    let photo = state.photos.records()[0].id;
    let mut edited = state.metadata.fields(photo).unwrap().clone();
    edited.city = Some("Bonn".into());
    state.metadata.write(vec![(photo, edited)]);

    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());

    assert_eq!(
        state.metadata.fields(photo).unwrap().city.as_deref(),
        Some("Bonn")
    );
}

#[test]
fn focusing_the_caption_before_the_read_lands_opens_the_photo_with_its_text() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    state.click(0, Mods::default());

    let focused = state.focus_caption();

    assert!(focused);
    assert_eq!(caption_in_the_inspector(&state), CAPTION);
}

#[test]
fn copying_the_metadata_before_the_read_lands_copies_the_caption() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    state.click(0, Mods::default());

    state.apply(Action::CopyMetadataDefault, &mut Tx::default());

    assert!(state.metadata_tools.copied_metadata().is_some());
}

#[test]
fn a_photo_whose_reads_were_forgotten_gets_no_stale_info_when_they_land() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;
    state.show_current_photo_in_inspector();

    state.photos.forget_what_was_read_of(0);
    state.metadata.forget_what_was_read_of(photo);
    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());

    assert!(state.photos.shooting_info_of(photo).is_none());
    assert!(!state.metadata.is_open(photo));
}

#[test]
fn a_photo_edited_while_its_info_was_being_read_gets_the_full_info_when_the_edit_reads_it_first() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;
    state.show_current_photo_in_inspector();

    state.open_metadata(0);
    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());

    assert!(state.photos.has_read_shooting_info_of(photo));
    assert_eq!(
        state.photos.shooting_info_of(photo).unwrap().size,
        Some((48, 32))
    );
}

fn type_into_the_caption(state: &mut State, text: &str) {
    let caption = &mut state.inspector.editor_mut(Field::Description).text;
    caption.set_caret(caption.text.len());
    caption.insert(text);
    state.field_typed(Field::Description, None);
}

#[test]
fn focusing_a_field_before_the_read_lands_opens_the_photo_so_typing_extends_its_caption() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    let photo = state.photos.records()[0].id;

    state.field_focus_changed(Field::Description, true);
    type_into_the_caption(&mut state, " late");
    std::thread::sleep(Duration::from_millis(200));
    state.apply_metadata_events(&mut Tx::default());

    let expected = format!("{CAPTION} late");
    assert_eq!(
        state.metadata.fields(photo).unwrap().description.as_deref(),
        Some(expected.as_str())
    );
    assert_eq!(caption_in_the_inspector(&state), expected);
}

#[test]
fn typing_into_a_field_before_the_read_lands_keeps_the_caption_on_disk() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    let photo = state.photos.records()[0].id;

    type_into_the_caption(&mut state, "x");
    state.commit_open_field();
    state.metadata.wait_for_saves();

    assert_eq!(caption_in_the_inspector(&state), CAPTION);
    assert_eq!(
        state.metadata.fields(photo).unwrap().description.as_deref(),
        Some(CAPTION)
    );
    let saved = read_photo_metadata(&jpeg_of(folder.path())).unwrap();
    assert_eq!(saved.fields.description.as_deref(), Some(CAPTION));
}

#[test]
fn a_read_that_lands_during_a_typing_session_does_not_reset_the_editor() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_showing_the_first_photo(folder.path());
    let photo = state.photos.records()[0].id;
    state.field_focus_changed(Field::Description, true);
    type_into_the_caption(&mut state, " late");
    state.inspector.awaiting_fields_of = Some(photo);

    state.show_in_inspector_once_opened(photo);

    assert_eq!(caption_in_the_inspector(&state), format!("{CAPTION} late"));
}

#[test]
fn a_photo_whose_marks_arrive_with_its_read_leaves_a_filter_that_hides_those_marks() {
    let folder = folder_with_a_captioned_jpeg();
    let tagged = folder.path().join("b.jpg");
    std::fs::write(&tagged, jpeg_with_exposure(1)).unwrap();
    let tagged_marks = PhotoMetadata {
        tagged: true,
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&tagged, &tagged_marks).unwrap();
    let mut state = state_over(folder.path(), false);
    state.change_mark_filter(
        |filter| filter.choose(MarkOption::Flag(FlagOption::Tagged), Choice::Hide),
        &mut Tx::default(),
    );
    assert_eq!(state.browsing.order().visible().len(), 2);

    state.click(1, Mods::default());

    wait_until(&mut state, "the tagged photo to leave the grid", |state| {
        state.browsing.order().visible().len() == 1
    });
}

#[test]
fn rating_a_photo_reads_its_metadata_but_not_its_camera_data() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;
    state.click(0, Mods::default());

    state.mark(
        Mark::Rate(Rating::new(3).unwrap()),
        AutoAdvance::Suppressed,
        &mut Tx::default(),
    );

    assert!(state.metadata.is_open(photo));
    assert!(!state.photos.has_read_shooting_info_of(photo));
}

#[test]
fn rotating_a_photo_reads_no_camera_data() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;
    state.click(0, Mods::default());

    state.apply(Action::RotateRight, &mut Tx::default());

    assert!(state.metadata.is_open(photo));
    assert!(!state.photos.has_read_shooting_info_of(photo));
}

#[test]
fn pasting_metadata_reads_no_camera_data() {
    let folder = folder_with_a_captioned_jpeg();
    let mut state = state_over(folder.path(), false);
    let photo = state.photos.records()[0].id;
    state.click(0, Mods::default());
    state.apply(Action::CopyMetadataDefault, &mut Tx::default());

    state.apply(Action::PasteMetadata, &mut Tx::default());

    assert!(state.metadata.is_open(photo));
    assert!(!state.photos.has_read_shooting_info_of(photo));
}
