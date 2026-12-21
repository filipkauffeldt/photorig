use photorig_core::Rating;
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};
use rune::Key;

use super::*;

fn rating_on_disk(app: &mut Harness, folder: &TempDir, name: &str) -> Rating {
    app.runtime.state.metadata.wait_for_saves();
    read_photo_metadata(&folder.path().join(name))
        .unwrap_or_default()
        .rating
}

#[test]
fn tagging_a_photo_keeps_a_rating_another_program_wrote_since_the_grid_showed_it() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let jpeg = folder.path().join("b.jpg");
    let rated = |stars| PhotoMetadata {
        rating: Rating(stars),
        ..PhotoMetadata::default()
    };
    write_photo_metadata(&jpeg, &rated(2)).unwrap();
    let mut app = open(&folder);
    app.wait_until("the marks to be read", |state| {
        state.photos.records()[1].rating == Rating(2)
    });
    write_photo_metadata(&jpeg, &rated(5)).unwrap();
    app.press(Key::Right);

    app.press(Key::Text("t".into()));

    assert_eq!(rating_on_disk(&mut app, &folder, "b.jpg"), Rating(5));
    assert!(read_photo_metadata(&jpeg).unwrap().tagged);
    assert_eq!(app.state().photos.records()[1].rating, Rating(5));
}
