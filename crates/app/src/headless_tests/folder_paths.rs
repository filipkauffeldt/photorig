use std::path::{Path, PathBuf};

use super::*;
use crate::state::canonical;

fn shoot_of_five() -> TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
        ("d.jpg", "NIKON Z 6", "2026:12:01 10:00:03"),
        ("e.jpg", "NIKON Z 6", "2026:12:01 10:00:04"),
    ])
}

fn another_shoot() -> TempDir {
    photo_folder(&[("x.jpg", "NIKON D5", "2026:12:02 10:00:00")])
}

fn open_path_in_app(app: &mut Harness, folder: &Path) {
    app.runtime.update(|state, transaction| {
        state.open_folder(folder, transaction);
    });
    app.wait_until_the_folder_is_shown();
}

fn shown_folder(app: &Harness) -> Option<PathBuf> {
    app.state().folder.path.clone()
}

fn photo_paths(app: &Harness) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = (app.state().photos.records().iter())
        .map(|record| record.path.clone())
        .collect();
    paths.sort();
    paths
}

fn five_photos_in(folder: &Path) -> Vec<PathBuf> {
    ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"]
        .map(|name| folder.join(name))
        .into()
}

#[test]
fn a_folder_without_symlinks_opens_under_the_path_it_was_given() {
    let shoot = shoot_of_five();
    let without_symlinks = canonical(shoot.path());
    let other = another_shoot();
    let mut app = open(&other);

    open_path_in_app(&mut app, &without_symlinks);

    assert_eq!(shown_folder(&app), Some(without_symlinks.clone()));
    assert_eq!(photo_paths(&app), five_photos_in(&without_symlinks));
}

#[test]
fn a_subfolder_opens_under_the_path_it_was_given() {
    let parent = another_shoot();
    let subfolder = canonical(parent.path()).join("day two");
    std::fs::create_dir(&subfolder).unwrap();
    for name in ["a.jpg", "b.jpg", "c.jpg", "d.jpg", "e.jpg"] {
        std::fs::write(
            subfolder.join(name),
            jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
        )
        .unwrap();
    }
    let other = another_shoot();
    let mut app = open(&other);

    open_path_in_app(&mut app, &subfolder);

    assert_eq!(shown_folder(&app), Some(subfolder.clone()));
    assert_eq!(photo_paths(&app), five_photos_in(&subfolder));
}

#[cfg(unix)]
#[test]
fn a_folder_opened_again_through_a_symlink_is_the_same_folder_with_its_selection() {
    let shoot = shoot_of_five();
    let links = tempfile::tempdir().unwrap();
    let link_to_the_shoot = links.path().join("shoot");
    std::os::unix::fs::symlink(shoot.path(), &link_to_the_shoot).unwrap();
    let other = another_shoot();
    let mut app = open(&shoot);
    app.click("c1");
    app.click_holding("c3", shift());
    let before = (
        app.selected(),
        app.state().browsing.cursor(),
        shown_folder(&app),
        photo_paths(&app),
    );

    open_path_in_app(&mut app, other.path());
    open_path_in_app(&mut app, &link_to_the_shoot);

    let after = (
        app.selected(),
        app.state().browsing.cursor(),
        shown_folder(&app),
        photo_paths(&app),
    );
    assert_eq!(after, before);
}
