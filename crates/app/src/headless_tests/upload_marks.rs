use std::path::{Path, PathBuf};

use photorig_core::Action;
use rune::TextEdit;

use super::*;
use crate::state::{UploadMark, canonical};

const THREE_PHOTOS: &[(&str, &str, &str)] = &[
    ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
    ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
];

fn photo_in(folder: &TempDir, name: &str) -> PathBuf {
    canonical(folder.path()).join(name)
}

fn index_of(app: &Harness, photo: &Path) -> usize {
    (app.state().photos.records().iter())
        .position(|record| record.path == photo)
        .unwrap_or_else(|| panic!("{} is not shown", photo.display()))
}

fn mark_photo(app: &mut Harness, photo: &Path, mark: UploadMark) {
    app.runtime
        .update(|state, _| state.uploads.marks.set_mark(photo.to_owned(), mark));
    app.settle();
}

fn mark_of(app: &Harness, photo: &Path) -> Option<UploadMark> {
    app.state().uploads.marks.mark_of(photo)
}

fn show_folder(app: &mut Harness, folder: &TempDir) {
    app.runtime.update(|state, transaction| {
        state.open_folder(folder.path(), transaction);
    });
    app.wait_for_the_capture_facts();
}

fn start_again_on(app: Harness, folder: &TempDir) -> Harness {
    let Harness { runtime, config } = app;
    drop(runtime);
    let mut reopened = launch_with_config(
        Options {
            folder: Some(folder.path().to_owned()),
            ..Options::default()
        },
        config,
    );
    reopened.wait_for_the_capture_facts();
    reopened
}

#[test]
fn sent_and_failed_marks_survive_a_restart_and_show_on_their_cells() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open(&folder);
    mark_photo(&mut app, &photo_in(&folder, "a.jpg"), UploadMark::Sent);
    mark_photo(&mut app, &photo_in(&folder, "b.jpg"), UploadMark::Failed);

    let app = restart(app);

    assert_eq!(
        mark_of(&app, &photo_in(&folder, "a.jpg")),
        Some(UploadMark::Sent)
    );
    assert_eq!(
        mark_of(&app, &photo_in(&folder, "b.jpg")),
        Some(UploadMark::Failed)
    );
    assert_eq!(mark_of(&app, &photo_in(&folder, "c.jpg")), None);
    let sent_cell = index_of(&app, &photo_in(&folder, "a.jpg"));
    let failed_cell = index_of(&app, &photo_in(&folder, "b.jpg"));
    assert!(app.shows(&format!("upload-arrow{sent_cell}")));
    assert!(app.shows(&format!("upload-failed{failed_cell}")));
}

#[test]
fn a_photo_renamed_in_cull_keeps_its_mark_across_a_restart() {
    let folder = photo_folder(THREE_PHOTOS);
    let mut app = open(&folder);
    let photo = photo_in(&folder, "a.jpg");
    mark_photo(&mut app, &photo, UploadMark::Sent);
    let index = index_of(&app, &photo);

    app.runtime.update(|state, transaction| {
        state.select(index);
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new("renamed");
        state.apply_rename();
    });
    app.wait_for_the_file_operation();
    let renamed = photo_in(&folder, "renamed.jpg");
    assert!(renamed.is_file());
    assert_eq!(mark_of(&app, &renamed), Some(UploadMark::Sent));
    assert_eq!(mark_of(&app, &photo), None);

    let app = restart(app);

    assert_eq!(mark_of(&app, &renamed), Some(UploadMark::Sent));
    assert_eq!(mark_of(&app, &photo), None);
}

#[test]
fn a_photo_moved_by_cull_keeps_its_mark() {
    let folder = photo_folder(THREE_PHOTOS);
    let destination = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    let photo = photo_in(&folder, "a.jpg");
    mark_photo(&mut app, &photo, UploadMark::Failed);
    let index = index_of(&app, &photo);

    app.runtime.update(|state, _| {
        state.select(index);
        state.move_selection_to(&canonical(destination.path()));
    });
    app.wait_for_the_file_operation();

    assert_eq!(
        mark_of(&app, &photo_in(&destination, "a.jpg")),
        Some(UploadMark::Failed)
    );
    assert_eq!(mark_of(&app, &photo), None);
}

#[test]
fn a_mark_for_a_deleted_photo_is_dropped_once_its_folder_is_open() {
    let folder = photo_folder(THREE_PHOTOS);
    let elsewhere = photo_folder(&THREE_PHOTOS[..1]);
    let mut app = open(&folder);
    let deleted = photo_in(&folder, "a.jpg");
    let kept = photo_in(&folder, "b.jpg");
    mark_photo(&mut app, &deleted, UploadMark::Sent);
    mark_photo(&mut app, &kept, UploadMark::Sent);
    show_folder(&mut app, &elsewhere);

    std::fs::remove_file(&deleted).unwrap();
    assert_eq!(mark_of(&app, &deleted), Some(UploadMark::Sent));
    show_folder(&mut app, &folder);

    assert_eq!(mark_of(&app, &deleted), None);
    assert_eq!(mark_of(&app, &kept), Some(UploadMark::Sent));
    let app = start_again_on(app, &elsewhere);
    assert_eq!(mark_of(&app, &deleted), None);
    assert_eq!(mark_of(&app, &kept), Some(UploadMark::Sent));
}
