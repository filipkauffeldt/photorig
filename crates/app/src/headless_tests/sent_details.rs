use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};

use super::*;
use crate::state::canonical;
use crate::upload::marks_file::{KeptMark, SendAttempt, SendDetails};
use crate::view_text::local_minute;

const EARLIER: i64 = 1_765_116_300;
const LATER: i64 = 1_765_117_920;

fn at(seconds: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(seconds, 0).unwrap()
}

fn minute(seconds: i64) -> String {
    local_minute(at(seconds))
}

fn record_send(app: &mut Harness, index: usize, outcome: KeptMark, seconds: i64, place: &str) {
    app.runtime.update(|state, _| {
        let photo = state.photos.records()[index].path.clone();
        let attempt = SendAttempt {
            outcome,
            details: Some(SendDetails {
                finished_at: at(seconds),
                destination: Arc::from(place),
            }),
        };
        state.uploads.marks.add_send(photo, attempt);
    });
    app.settle();
}

fn sent_twice(app: &mut Harness, index: usize) {
    record_send(app, index, KeptMark::Sent, EARLIER, "Club Dropbox");
    record_send(app, index, KeptMark::Sent, LATER, "TT Bild FTP");
}

fn rest_the_pointer_on(app: &mut Harness, key: &str) -> Option<String> {
    let (x, y) = app.position(key);
    app.runtime.pointer_move(x, y);
    shown_card_after_a_while(app)
}

fn shown_card_after_a_while(app: &mut Harness) -> Option<String> {
    for _ in 0..180 {
        app.runtime.frame(1.0 / 60.0);
    }
    app.runtime
        .help_tooltip()
        .map(|(shown, _)| shown.to_owned())
}

fn two_sends_newest_first() -> String {
    format!(
        "Sent {}\nTT Bild FTP\nSent {}\nClub Dropbox",
        minute(LATER),
        minute(EARLIER)
    )
}

#[test]
fn hovering_a_sent_arrow_in_the_grid_lists_its_sends_newest_first() {
    let mut app = synthetic(40);
    sent_twice(&mut app, 3);

    let card = rest_the_pointer_on(&mut app, "upload-arrow3");

    assert_eq!(card, Some(two_sends_newest_first()));
}

#[test]
fn hovering_a_sent_arrow_in_the_filmstrip_lists_its_sends_newest_first() {
    let mut app = synthetic(40);
    sent_twice(&mut app, 2);
    app.type_text("e");
    app.wait_for_the_strip_pictures();

    let card = rest_the_pointer_on(&mut app, "strip-upload-arrow2");

    assert_eq!(card, Some(two_sends_newest_first()));
}

#[test]
fn a_failed_send_shows_failed_above_an_earlier_send() {
    let mut app = synthetic(40);
    record_send(&mut app, 5, KeptMark::Sent, EARLIER, "Club Dropbox");
    record_send(&mut app, 5, KeptMark::Failed, LATER, "TT Bild FTP");

    let card = rest_the_pointer_on(&mut app, "upload-arrow5");

    let expected = format!(
        "Failed {}\nTT Bild FTP\nSent {}\nClub Dropbox",
        minute(LATER),
        minute(EARLIER)
    );
    assert_eq!(card, Some(expected));
}

#[test]
fn a_photo_that_only_failed_shows_failed_on_its_mark() {
    let mut app = synthetic(40);
    record_send(&mut app, 6, KeptMark::Failed, LATER, "TT Bild FTP");

    let card = rest_the_pointer_on(&mut app, "upload-failed6");

    assert_eq!(card, Some(format!("Failed {}\nTT Bild FTP", minute(LATER))));
}

#[test]
fn leaving_the_arrow_hides_the_card() {
    let mut app = synthetic(40);
    sent_twice(&mut app, 3);
    assert!(rest_the_pointer_on(&mut app, "upload-arrow3").is_some());

    let (x, y) = app.position("upload-arrow3");
    app.runtime.pointer_move(x, y - 60.0);

    assert_eq!(shown_card_after_a_while(&mut app), None);
}

#[test]
fn a_photo_without_sends_has_no_card() {
    let mut app = synthetic(40);
    sent_twice(&mut app, 3);

    let (x, y) = app.position("marks4");
    app.runtime.pointer_move(x, y);

    assert_eq!(shown_card_after_a_while(&mut app), None);
}

#[test]
fn a_mark_saved_by_an_older_cull_shows_only_sent() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let photo: PathBuf = canonical(folder.path()).join("a.jpg");
    let Harness { runtime, config } = open(&folder);
    drop(runtime);
    std::fs::write(
        config.path().join("upload-marks.txt"),
        format!("cull upload marks 1\nsent {}\n", photo.display()),
    )
    .unwrap();
    let mut app = launch_with_config(
        Options {
            folder: Some(folder.path().to_owned()),
            ..Options::default()
        },
        config,
    );
    app.wait_for_the_capture_facts();

    let card = rest_the_pointer_on(&mut app, "upload-arrow0");

    assert_eq!(card.as_deref(), Some("Sent"));
}

#[test]
fn every_send_of_a_photo_comes_back_after_a_restart() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    sent_twice(&mut app, 0);

    let mut app = restart(app);

    let card = rest_the_pointer_on(&mut app, "upload-arrow0");
    assert_eq!(card, Some(two_sends_newest_first()));
}
