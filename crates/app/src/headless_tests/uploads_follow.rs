use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use photorig_core::{Action, Rating};
use photorig_meta::fields::FieldName;
use photorig_meta::{
    FieldMode, MetadataTemplate, PhotoMetadata, TemplateEntry, TemplateValue, read_photo_metadata,
    write_photo_metadata,
};
use photorig_preview::{RgbaImage, decode_jpeg, encode_jpeg};
use photorig_transfer::{Credential, Protocol, ResolvedDestination, keychain};
use rune::{Shell, TextEdit};

use super::background_file_operations::{hold_the_file_operation, release_the_file_operation};
use super::ftp_server::{ScriptedFtpServer, ServerBehavior};
use super::*;
use crate::facts::tests::exif_tiff;
use crate::send::{SendOptions, Transmit};
use crate::state::{UploadMark, UploadPhase};
use crate::upload::queue_file;
use crate::upload::work::run_prepare_work;

const PASSWORD: &str = "correct horse";
const ACCOUNT: &str = "uploads-follow";
const CREATOR: &str = "Jane Doe";
const GREY_TOLERANCE: u8 = 8;

#[derive(Clone, Copy)]
struct Marked {
    first_name: &'static str,
    captured_at: &'static str,
    caption: &'static str,
    stars: u8,
    grey: u8,
}

const PHOTOS: [Marked; 2] = [
    Marked {
        first_name: "2.jpg",
        captured_at: "2026:12:01 10:00:00",
        caption: "Photo A",
        stars: 1,
        grey: 60,
    },
    Marked {
        first_name: "3.jpg",
        captured_at: "2026:12:01 10:00:01",
        caption: "Photo B",
        stars: 2,
        grey: 200,
    },
];

#[derive(Clone, Copy)]
enum Step {
    RenameAll(&'static str),
    Rename(&'static str, &'static str),
    Undo,
}

// One takes the other's old name: 3 becomes 2 while 2 becomes 1.
const CHAIN: &[Step] = &[Step::RenameAll("{seqn}")];
const SWAP: &[Step] = &[
    Step::Rename("2.jpg", "t"),
    Step::Rename("3.jpg", "2"),
    Step::Rename("t.jpg", "3"),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Original,
    Templated,
    Rendered,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Moment {
    ConnectedButNotYetOpened,
    BeforeItIsPlanned,
    BeforeItIsPrepared,
}

fn marked_jpeg(photo: Marked) -> Vec<u8> {
    let picture = RgbaImage {
        width: 48,
        height: 32,
        pixels: [photo.grey, photo.grey, photo.grey, 255].repeat(48 * 32),
    };
    let jpeg = encode_jpeg(&picture, 90).unwrap();
    let tiff = exif_tiff("NIKON Z 6", photo.captured_at, 1);
    let segment_length = (tiff.len() as u16 + 8).to_be_bytes();
    [
        &jpeg[..2],
        &[0xff, 0xe1],
        &segment_length,
        b"Exif\0\0",
        &tiff,
        &jpeg[2..],
    ]
    .concat()
}

fn marked_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for photo in PHOTOS {
        let path = folder.path().join(photo.first_name);
        std::fs::write(&path, marked_jpeg(photo)).unwrap();
        let mut metadata = PhotoMetadata {
            rating: Rating::new(photo.stars).unwrap(),
            ..PhotoMetadata::default()
        };
        metadata.fields.description = Some(photo.caption.to_owned());
        write_photo_metadata(&path, &metadata).unwrap();
    }
    folder
}

fn photo_in(file: &Path) -> Marked {
    let caption = read_photo_metadata(file).unwrap().fields.description;
    PHOTOS
        .into_iter()
        .find(|photo| Some(photo.caption) == caption.as_deref())
        .unwrap_or_else(|| panic!("{} holds {caption:?}", file.display()))
}

fn photos_by_name(folder: &Path) -> BTreeMap<String, Marked> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| (crate::library::file_name(&path), photo_in(&path)))
        .collect()
}

fn options_for(kind: Kind, template: &Path) -> SendOptions {
    match kind {
        Kind::Original => SendOptions::default(),
        Kind::Templated => SendOptions {
            metadata_template: Some(template.to_owned()),
            ..SendOptions::default()
        },
        Kind::Rendered => SendOptions {
            transmit: Transmit::SavedAsJpeg,
            resize_long_edge: Some(24),
            ..SendOptions::default()
        },
    }
}

fn write_creator_template(path: &Path) {
    let template = MetadataTemplate {
        entries: vec![TemplateEntry {
            field: FieldName::Creator,
            mode: FieldMode::Replace,
            value: TemplateValue::Text(CREATOR.into()),
        }],
        ..MetadataTemplate::default()
    };
    std::fs::write(path, template.to_toml().unwrap()).unwrap();
}

fn take_step(app: &mut Harness, step: Step) {
    match step {
        Step::RenameAll(template) => {
            app.command_key('a');
            rename_the_selection(app, template);
        }
        Step::Rename(name, template) => {
            let index = index_of_named_photo(app, name);
            app.runtime
                .update(move |state, _| state.click(index, Mods::default()));
            rename_the_selection(app, template);
        }
        Step::Undo => {
            app.runtime.update(|state, transaction| {
                state.apply(Action::Undo, transaction);
            });
        }
    }
    app.wait_for_the_file_operation();
}

fn rename_the_selection(app: &mut Harness, template: &'static str) {
    app.runtime.update(move |state, transaction| {
        state.apply(Action::RenameSelection, transaction);
        *state.rename_template_mut().unwrap() = TextEdit::new(template);
        state.apply_rename();
    });
}

fn send_every_photo(app: &mut Harness, server: &ScriptedFtpServer, options: SendOptions) {
    let destination = ResolvedDestination {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: server.address.port(),
        username: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        credential: Credential::Keychain {
            account: ACCOUNT.into(),
        },
        pinned_certificate: None,
    };
    app.command_key('a');
    app.runtime
        .update(move |state, _| state.send_selection(destination, "agency", options, false));
    app.settle();
}

fn run_held_back_work(app: &mut Harness) {
    app.runtime.update(|state, _| {
        for work in state.uploads.preparations.take_held_back_work() {
            if let Some(notice) = run_prepare_work(work) {
                state.uploads.sink().deliver(notice);
            }
        }
    });
    app.settle();
}

fn assert_sent_as_it_was_when_send_was_pressed(
    app: &Harness,
    case: &str,
    kind: Kind,
    at_send: &BTreeMap<String, Marked>,
    received: &Path,
    folder: &Path,
) {
    for (name, photo) in at_send {
        let file = received.join(name);
        let sent = photo_in(&file);
        assert_eq!(sent.caption, photo.caption, "{case}: caption of {name}");
        let metadata = read_photo_metadata(&file).unwrap();
        assert_eq!(metadata.rating.stars(), photo.stars, "{case}: {name}");
        let picture = decode_jpeg(&std::fs::read(&file).unwrap(), None).unwrap();
        assert!(
            picture.pixels[0].abs_diff(photo.grey) <= GREY_TOLERANCE,
            "{case}: the picture in {name}"
        );
        if kind == Kind::Templated {
            assert_eq!(metadata.fields.creator.as_deref(), Some(CREATOR), "{case}");
        }
    }
    let mut listed: Vec<(&str, UploadPhase)> = (app.state().uploads.jobs().iter())
        .map(|job| (job.file_name.as_str(), job.phase))
        .collect();
    listed.sort_by_key(|(name, _)| *name);
    let expected: Vec<(&str, UploadPhase)> = (at_send.keys())
        .map(|name| (name.as_str(), UploadPhase::Succeeded))
        .collect();
    assert_eq!(listed, expected, "{case}");

    for (name, photo) in photos_by_name(folder) {
        let path = crate::state::canonical(folder).join(name);
        let mark = app.state().uploads.marks.mark_of(&path);
        assert_eq!(mark, Some(UploadMark::Sent), "{case}: {}", photo.caption);
    }
}

fn check_one_case(
    moment: Moment,
    kind: Kind,
    change: &str,
    before_send: &[Step],
    after_send: &[Step],
) {
    let case = format!("{kind:?}, {moment:?}, {change}");
    let folder = marked_folder();
    let server_root = tempfile::tempdir().unwrap();
    let greeting = Arc::new(Mutex::new(()));
    let server = ScriptedFtpServer::spawn(
        server_root.path(),
        ServerBehavior {
            greeting_gate: Some(greeting.clone()),
            ..ServerBehavior::default()
        },
    );
    let template_folder = tempfile::tempdir().unwrap();
    let template = template_folder.path().join("creator.toml");
    write_creator_template(&template);
    let mut app = open(&folder);
    keychain::store_password(ACCOUNT, PASSWORD).unwrap();
    for &step in before_send {
        take_step(&mut app, step);
    }
    let at_send = photos_by_name(folder.path());
    let held_greeting =
        (moment == Moment::ConnectedButNotYetOpened).then(|| greeting.lock().unwrap());
    if moment != Moment::ConnectedButNotYetOpened {
        app.runtime
            .update(|state, _| state.uploads.preparations.hold_back_preparation());
    }

    send_every_photo(&mut app, &server, options_for(kind, &template));
    match moment {
        Moment::ConnectedButNotYetOpened => {
            let connections = server.connections.clone();
            app.wait_until("both jobs are connecting", move |_| {
                connections.load(std::sync::atomic::Ordering::SeqCst) == PHOTOS.len()
            });
        }
        Moment::BeforeItIsPlanned => {}
        Moment::BeforeItIsPrepared => run_held_back_work(&mut app),
    }
    for &step in after_send {
        take_step(&mut app, step);
    }
    drop(held_greeting);
    if moment != Moment::ConnectedButNotYetOpened {
        run_held_back_work(&mut app);
        run_held_back_work(&mut app);
    }
    app.wait_until("every job ends", |state| {
        state.uploads.unfinished_count() == 0
    });

    assert_sent_as_it_was_when_send_was_pressed(
        &app,
        &case,
        kind,
        &at_send,
        &server_root.path().join("incoming"),
        folder.path(),
    );
}

#[test]
fn an_upload_sends_the_photo_it_was_made_for_when_another_takes_its_name() {
    let moments = [
        (Moment::ConnectedButNotYetOpened, Kind::Original),
        (Moment::BeforeItIsPlanned, Kind::Original),
        (Moment::BeforeItIsPrepared, Kind::Templated),
        (Moment::BeforeItIsPrepared, Kind::Rendered),
    ];
    let undo_swap = [Step::Undo; 3];
    let changes: [(&str, &[Step], &[Step]); 4] = [
        ("chain", &[], CHAIN),
        ("swap", &[], SWAP),
        ("chain undone", CHAIN, &[Step::Undo]),
        ("swap undone", SWAP, &undo_swap),
    ];
    for (moment, kind) in moments {
        for (change, before_send, after_send) in changes {
            check_one_case(moment, kind, change, before_send, after_send);
        }
    }
}

#[test]
fn a_send_pressed_while_a_rename_runs_waits_for_it_and_keeps_the_names_it_showed() {
    let folder = marked_folder();
    let server_root = tempfile::tempdir().unwrap();
    let server = ScriptedFtpServer::spawn(server_root.path(), ServerBehavior::default());
    let mut app = open(&folder);
    keychain::store_password(ACCOUNT, PASSWORD).unwrap();
    hold_the_file_operation(&mut app);
    app.command_key('a');
    rename_the_selection(&mut app, "{seqn}");
    let at_send = photos_by_name(folder.path());

    send_every_photo(&mut app, &server, SendOptions::default());
    assert!(app.state().uploads.preparations.has_parked_work());
    release_the_file_operation(&mut app);
    app.wait_until("every job ends", |state| {
        state.batch_jobs.is_idle() && state.uploads.unfinished_count() == 0
    });

    assert_sent_as_it_was_when_send_was_pressed(
        &app,
        "sent during a rename",
        Kind::Original,
        &at_send,
        &server_root.path().join("incoming"),
        folder.path(),
    );
}

fn rows(app: &Harness) -> Vec<(String, UploadPhase, Option<String>)> {
    let mut rows: Vec<_> = (app.state().uploads.jobs().iter())
        .map(|job| (job.file_name.clone(), job.phase, job.failure.clone()))
        .collect();
    rows.sort_by(|one, other| one.0.cmp(&other.0));
    rows
}

fn without_a_photo(name: &str) -> (String, UploadPhase, Option<String>) {
    let reason = Some("Photo deleted".to_owned());
    (name.to_owned(), UploadPhase::Unsendable, reason)
}

fn delete_photo(app: &mut Harness, name: &str) {
    let index = index_of_named_photo(app, name);
    app.runtime.update(move |state, transaction| {
        state.click(index, Mods::default());
        state.open_delete_confirmation();
        state.confirm_delete(transaction);
    });
    app.settle();
    let request = app.runtime.take_trash_requests().remove(0);
    for trashed in &request.paths {
        std::fs::remove_file(trashed).unwrap();
    }
    app.runtime.complete_trash(request.id, Ok(()));
    app.settle();
    app.wait_for_the_file_operation();
}

#[test]
fn a_photo_deleted_while_its_upload_connects_is_not_sent_and_cannot_be_retried() {
    let folder = marked_folder();
    let server_root = tempfile::tempdir().unwrap();
    let greeting = Arc::new(Mutex::new(()));
    let behavior = ServerBehavior {
        greeting_gate: Some(greeting.clone()),
        ..ServerBehavior::default()
    };
    let server = ScriptedFtpServer::spawn(server_root.path(), behavior);
    let mut app = open(&folder);
    keychain::store_password(ACCOUNT, PASSWORD).unwrap();
    let held_greeting = greeting.lock().unwrap();
    send_every_photo(&mut app, &server, SendOptions::default());

    delete_photo(&mut app, "2.jpg");
    drop(held_greeting);
    app.wait_until("every job ends", |state| {
        state.uploads.unfinished_count() == 0
    });

    let sent = ("3.jpg".to_owned(), UploadPhase::Succeeded, None::<String>);
    assert_eq!(rows(&app), [without_a_photo("2.jpg"), sent]);
    assert!(!server_root.path().join("incoming/2.jpg").exists());
    assert!(app.state().notices.toast().is_none());
}

#[test]
fn a_failed_upload_cannot_be_retried_once_its_photo_is_gone_or_replaced() {
    let folder = marked_folder();
    let server_root = tempfile::tempdir().unwrap();
    let behavior = ServerBehavior {
        refuse_login: true,
        ..ServerBehavior::default()
    };
    let server = ScriptedFtpServer::spawn(server_root.path(), behavior);
    let mut app = open(&folder);
    keychain::store_password(ACCOUNT, PASSWORD).unwrap();
    send_every_photo(&mut app, &server, SendOptions::default());
    app.wait_until("both jobs fail", |state| {
        state.uploads.unfinished_count() == 0
    });

    std::fs::remove_file(folder.path().join("2.jpg")).unwrap();
    take_step(&mut app, Step::Rename("3.jpg", "2"));
    let followed = (app.state().uploads.jobs().iter())
        .find(|job| job.file_name == "3.jpg")
        .map(|job| job.phase);
    assert_eq!(followed, Some(UploadPhase::Failed));
    delete_photo(&mut app, "2.jpg");

    assert_eq!(
        rows(&app),
        [without_a_photo("2.jpg"), without_a_photo("3.jpg")]
    );
    app.runtime
        .update(|state, _| state.uploads.save_the_queue_and_wait());
    let saved = queue_file::load(&app.config_file("upload-queue.toml")).unwrap();
    assert!(saved.is_none_or(|queue| queue.jobs.is_empty()));
}

#[test]
fn uploads_held_for_a_rename_that_panics_are_still_sent() {
    let folder = marked_folder();
    let server_root = tempfile::tempdir().unwrap();
    let greeting = Arc::new(Mutex::new(()));
    let behavior = ServerBehavior {
        greeting_gate: Some(greeting.clone()),
        ..ServerBehavior::default()
    };
    let server = ScriptedFtpServer::spawn(server_root.path(), behavior);
    let mut app = open(&folder);
    keychain::store_password(ACCOUNT, PASSWORD).unwrap();
    let at_send = photos_by_name(folder.path());
    let held_greeting = greeting.lock().unwrap();
    send_every_photo(&mut app, &server, SendOptions::default());
    hold_the_file_operation(&mut app);
    app.command_key('a');
    rename_the_selection(&mut app, "{seqn}");
    drop(held_greeting);
    app.settle();
    assert_eq!(app.state().uploads.unfinished_count(), PHOTOS.len());

    app.runtime
        .update(|state, _| state.file_operations.release_workers_into_a_panic());
    app.wait_until("every job ends", |state| {
        state.batch_jobs.is_idle() && state.uploads.unfinished_count() == 0
    });

    assert_sent_as_it_was_when_send_was_pressed(
        &app,
        "held for a rename that panics",
        Kind::Original,
        &at_send,
        &server_root.path().join("incoming"),
        folder.path(),
    );
}

#[test]
fn quitting_during_a_rename_waits_until_the_waiting_uploads_know_where_their_photos_are() {
    let folder = marked_folder();
    let server_root = tempfile::tempdir().unwrap();
    let greeting = Arc::new(Mutex::new(()));
    let behavior = ServerBehavior {
        greeting_gate: Some(greeting.clone()),
        ..ServerBehavior::default()
    };
    let server = ScriptedFtpServer::spawn(server_root.path(), behavior);
    let mut app = open(&folder);
    keychain::store_password(ACCOUNT, PASSWORD).unwrap();
    let _held_greeting = greeting.lock().unwrap();
    send_every_photo(&mut app, &server, SendOptions::default());
    hold_the_file_operation(&mut app);
    app.command_key('a');
    rename_the_selection(&mut app, "final-{seqn}");
    app.runtime.update(|state, _| {
        state.ask_before_closing();
    });
    app.settle();

    app.click("quit");
    let closed_before_the_rename_ended = app.runtime.take_shell_request();
    release_the_file_operation(&mut app);
    app.wait_until("the rename ends", |state| state.batch_jobs.is_idle());

    assert_eq!(closed_before_the_rename_ended, None);
    assert_eq!(app.runtime.take_shell_request(), Some(Shell::Close));
    app.runtime
        .update(|state, _| state.uploads.save_the_queue_and_wait());
    let saved = queue_file::load(&app.config_file("upload-queue.toml")).unwrap();
    let jobs = saved.unwrap().jobs;
    assert_eq!(jobs.len(), PHOTOS.len());
    assert!(jobs.iter().all(|job| job.photo.exists()), "{jobs:?}");
}
