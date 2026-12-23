use super::videos::label_of;
use super::*;
use crate::picture_file::tests::{PSD_CMYK, png_of, psd_without_pixels};

#[test]
fn a_cmyk_file_stands_as_a_tile_that_says_why_and_a_damaged_one_as_unreadable() {
    let folder = tempfile::tempdir().unwrap();
    let whole = png_of((48, 32), &[90, 90, 90], None, None);
    let files = [
        ("broken.png", whole[..whole.len() / 2].to_vec()),
        ("cmyk.psd", psd_without_pixels(48, 32, PSD_CMYK)),
    ];
    for (name, bytes) in &files {
        std::fs::write(folder.path().join(name), bytes).unwrap();
    }
    let mut app = open_listed_folder(&folder, files.len());
    let [broken, cmyk] = files.map(|(name, _)| index_of_named_photo(&app, name));
    app.wait_until("the pictures were asked for", |state| {
        [broken, cmyk]
            .iter()
            .all(|&index| state.loader.is_unreadable(index))
    });
    app.settle();

    let grid = |index: usize| format!("unreadable{index}");
    assert_eq!(label_of(&app, &grid(broken)).as_deref(), Some("Unreadable"));
    assert_eq!(label_of(&app, &grid(cmyk)).as_deref(), Some("PSD"));

    app.click(&format!("c{cmyk}"));
    app.type_text("e");
    app.settle();
    assert_eq!(
        label_of(&app, "stage-unreadable").as_deref(),
        Some("PSD · it is CMYK, which PhotoRig can't open")
    );
}
