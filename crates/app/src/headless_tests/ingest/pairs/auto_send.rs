use std::sync::{Arc, Mutex, MutexGuard};

use photorig_transfer::keychain::store_password;

use super::*;
use crate::headless_tests::durable_uploads::{address_nobody_listens_on, keychain_destination};
use crate::headless_tests::upload::ftp_preset;
use crate::send::{PairedFiles, Transmit};
use crate::upload::marks_file::KeptMark;
use crate::upload::work::run_prepare_work;

#[derive(Debug, Clone, Copy, PartialEq)]
enum FirstSend {
    // Connected to nothing yet: the server holds its greeting back.
    NotStarted,
    Sent,
    Failed,
    Canceled,
}

struct Agency {
    name: String,
    root: tempfile::TempDir,
    greeting: Arc<Mutex<()>>,
    server: ScriptedFtpServer,
}

impl Agency {
    fn new(name: &str) -> Self {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("incoming")).unwrap();
        let greeting = Arc::new(Mutex::new(()));
        let server = ScriptedFtpServer::spawn(
            root.path(),
            ServerBehavior {
                expected_password: Some(PASSWORD.into()),
                greeting_gate: Some(greeting.clone()),
                ..ServerBehavior::default()
            },
        );
        Self {
            name: name.to_owned(),
            root,
            greeting,
            server,
        }
    }

    fn hold(&self) -> MutexGuard<'_, ()> {
        self.greeting.lock().unwrap()
    }

    fn take_password(&self, password: &str) {
        store_password(&format!("{}-id", self.name), password).unwrap();
    }

    fn auto_send_to_it(&self, app: &mut Harness, options: SendOptions) {
        self.take_password(PASSWORD);
        let port = Some(self.server.address.port());
        let preset = ftp_preset(&self.name, "127.0.0.1", port, true, false);
        let name = self.name.clone();
        app.runtime.update(move |state, _| {
            state.uploads_ui.stage_presets(vec![preset]);
            state
                .uploads_ui
                .stage_send_options(&format!("{name}-id"), options);
        });
        app.settle();
    }

    fn received(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.root.path().join("incoming"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }
}

fn sending(paired_files: PairedFiles, transmit: Transmit) -> SendOptions {
    SendOptions {
        paired_files,
        transmit,
        ..SendOptions::default()
    }
}

fn tag(app: &mut Harness) {
    app.press(Key::Text("t".into()));
    app.settle();
}

fn wait_for_the_sends(app: &mut Harness) {
    app.wait_until("the sends to end", |state| {
        !state.uploads.preparations.is_preparing()
            && (state.uploads.jobs().iter()).all(|job| job.phase.is_finished())
    });
}

fn phases(app: &Harness) -> Vec<(String, UploadPhase)> {
    (app.state().uploads.jobs().iter())
        .map(|job| (job.file_name.clone(), job.phase))
        .collect()
}

// Tags the first half, brings the other in while its send is as `first_send` says, and lets
// everything end.
fn second_half_lands(
    case: &str,
    first: HalfOf,
    options: SendOptions,
    first_send: FirstSend,
) -> (Agency, Harness, TwoCards) {
    let agency = Agency::new(case);
    let cards = TwoCards::landing_first(first);
    let mut app = cards.ingest_the_first();
    agency.auto_send_to_it(&mut app, options);
    if first_send == FirstSend::Failed {
        agency.take_password("another");
    }
    let greeting = agency.greeting.clone();
    let held = matches!(first_send, FirstSend::NotStarted | FirstSend::Canceled)
        .then(|| greeting.lock().unwrap());
    tag(&mut app);
    match first_send {
        FirstSend::NotStarted | FirstSend::Canceled => app.wait_until(case, |state| {
            job_phase_of(state) == Some(UploadPhase::Sending)
        }),
        FirstSend::Sent | FirstSend::Failed => wait_for_the_sends(&mut app),
    }
    if first_send == FirstSend::Canceled {
        let job = app.state().uploads.jobs()[0].job;
        app.runtime.update(|state, _| state.cancel_upload_job(job));
        app.wait_until(case, |state| {
            job_phase_of(state) == Some(UploadPhase::Canceled)
        });
    }

    cards.ingest_the_second(&mut app);
    app.wait_until("the second half to be planned", |state| {
        !state.uploads.preparations.is_planning()
    });
    drop(held);
    if first_send == FirstSend::Failed {
        agency.take_password(PASSWORD);
        wait_for_the_sends(&mut app);
        app.runtime.update(|state, _| state.retry_failed_uploads());
    }
    wait_for_the_sends(&mut app);
    (agency, app, cards)
}

fn job_phase_of(state: &State) -> Option<UploadPhase> {
    state.uploads.jobs().first().map(|job| job.phase)
}

#[test]
fn the_second_half_of_a_shot_gets_to_a_destination_that_took_the_first() {
    use FirstSend::{Canceled, Failed, NotStarted, Sent};
    use HalfOf::{Jpeg, Raw};
    use PairedFiles::{Both, JpegOnly, RawOnly};
    use Transmit::{Original, SavedAsJpeg};

    const NEF: &str = RAW;
    const JPG: &str = JPEG;
    const RENDERED: &str = "IMG_0001.jpg";
    let rows: &[(HalfOf, PairedFiles, Transmit, FirstSend, &[&str])] = &[
        (Raw, Both, Original, NotStarted, &[JPG, NEF]),
        (Jpeg, Both, Original, Sent, &[JPG, NEF]),
        (Raw, JpegOnly, Original, NotStarted, &[JPG]),
        (Raw, JpegOnly, Original, Sent, &[JPG, NEF]),
        (Jpeg, RawOnly, Original, NotStarted, &[NEF]),
        (Raw, RawOnly, Original, Sent, &[NEF]),
        (Raw, Both, Original, Failed, &[JPG, NEF]),
        (Raw, JpegOnly, Original, Failed, &[JPG]),
        (Raw, Both, Original, Canceled, &[]),
        (Raw, Both, SavedAsJpeg, NotStarted, &[RENDERED]),
        (Jpeg, RawOnly, SavedAsJpeg, NotStarted, &[RENDERED]),
        (Raw, Both, SavedAsJpeg, Sent, &[RENDERED]),
        (Raw, Both, SavedAsJpeg, Failed, &[RENDERED]),
    ];
    for (number, &(first, paired_files, transmit, first_send, expected)) in rows.iter().enumerate()
    {
        let case = format!("row-{number}");
        let options = sending(paired_files, transmit);

        let (agency, app, _cards) = second_half_lands(&case, first, options, first_send);

        let what = format!(
            "{case}: {} first, {paired_files:?}, {transmit:?}, {first_send:?}, {:?}",
            first.name(),
            phases(&app)
        );
        assert_eq!(agency.received(), expected, "{what}");
        let jobs = app.state().uploads.jobs().len();
        assert_eq!(jobs, expected.len().max(1), "{what}");
    }
}

#[test]
fn nothing_more_goes_for_a_photo_untagged_or_a_destination_that_stopped_auto_sending() {
    for untag in [true, false] {
        let agency = Agency::new(if untag { "untagged" } else { "stopped" });
        let cards = TwoCards::landing_first(HalfOf::Raw);
        let mut app = cards.ingest_the_first();
        agency.auto_send_to_it(&mut app, SendOptions::default());
        tag(&mut app);
        wait_for_the_sends(&mut app);
        if untag {
            tag(&mut app);
        } else {
            let port = Some(agency.server.address.port());
            let preset = ftp_preset(&agency.name, "127.0.0.1", port, false, false);
            app.runtime
                .update(|state, _| state.uploads_ui.stage_presets(vec![preset]));
        }

        cards.ingest_the_second(&mut app);
        wait_for_the_sends(&mut app);

        assert_eq!(agency.received(), [RAW], "untag: {untag}");
    }
}

#[test]
fn a_second_file_whose_first_name_is_gone_with_its_job_takes_the_next_number() {
    let agency = Agency::new("numbered");
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    let options = SendOptions {
        rename_template: "match-{seq:2}".into(),
        next_sequence: 5,
        ..SendOptions::default()
    };
    agency.auto_send_to_it(&mut app, options);
    let landed = cards.landed(HalfOf::Raw);
    tag(&mut app);
    wait_for_the_sends(&mut app);
    // What a restart leaves of a send that arrived: its mark, and no job.
    app.runtime.update(|state, _| {
        state.uploads.forget_every_job();
        (state.uploads.marks).record_send(landed, KeptMark::Sent, "numbered");
    });

    cards.ingest_the_second(&mut app);
    wait_for_the_sends(&mut app);

    assert_eq!(agency.received(), ["match-05.NEF", "match-06.JPG"]);
    let next = app
        .state()
        .uploads_ui
        .send_options_for(Some("numbered"))
        .next_sequence;
    assert_eq!(next, 7);
}

#[test]
fn a_second_file_is_named_like_the_first_and_uses_up_no_number() {
    let agency = Agency::new("same-name");
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    let options = SendOptions {
        rename_template: "match-{seq:2}".into(),
        next_sequence: 5,
        ..SendOptions::default()
    };
    agency.auto_send_to_it(&mut app, options);
    tag(&mut app);
    wait_for_the_sends(&mut app);

    cards.ingest_the_second(&mut app);
    wait_for_the_sends(&mut app);

    assert_eq!(agency.received(), ["match-05.JPG", "match-05.NEF"]);
    let next = app
        .state()
        .uploads_ui
        .send_options_for(Some("same-name"))
        .next_sequence;
    assert_eq!(next, 6);
}

#[test]
fn a_quit_while_the_second_half_is_planned_leaves_the_first_job_as_it_was_saved() {
    let agency = Agency::new("quit");
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    agency.auto_send_to_it(&mut app, SendOptions::default());
    let _held = agency.hold();
    // Before any worker runs, so that the second half's planning never does.
    app.runtime
        .update(|state, _| state.uploads.preparations.hold_back_preparation());
    tag(&mut app);
    for work in app.state().uploads.preparations.take_held_back_work() {
        let notice = run_prepare_work(work).unwrap();
        app.runtime.state.uploads.sink().deliver(notice);
    }
    app.wait_until("the send to start", |state| {
        job_phase_of(state) == Some(UploadPhase::Sending)
    });
    let database = app.config_file("state.sqlite");
    let saved = |app: &mut Harness| {
        app.runtime.state.uploads.save_the_queue_and_wait();
        crate::saved_state::saved_in(&database).upload_queue
    };
    let before = saved(&mut app);

    cards.ingest_the_second(&mut app);

    assert_eq!(saved(&mut app), before);
    assert_eq!(phases(&app), [(RAW.to_owned(), UploadPhase::Sending)]);
}

#[test]
fn the_second_half_is_sent_when_its_folder_is_not_shown() {
    let agency = Agency::new("elsewhere");
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    agency.auto_send_to_it(&mut app, SendOptions::default());
    tag(&mut app);
    wait_for_the_sends(&mut app);
    let elsewhere = photo_folder(&[("x.jpg", "NIKON D5", "2026:12:01 10:00:00")]);
    let gate = Gate::default();
    cards.start_the_second(&mut app, &gate);
    app.runtime.update(|state, transaction| {
        state.open_folder(elsewhere.path(), transaction);
    });
    app.settle();

    gate.release_everything();
    cards.finish_the_second(&mut app);
    wait_for_the_sends(&mut app);

    assert_eq!(app.visible_names(), ["x.jpg"]);
    assert_eq!(agency.received(), [JPEG, RAW]);
}

#[test]
fn a_file_swapped_for_the_other_half_keeps_its_row_in_the_uploads_list() {
    let agency = Agency::new("row");
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    agency.auto_send_to_it(&mut app, sending(PairedFiles::JpegOnly, Transmit::Original));
    let _held = agency.hold();
    tag(&mut app);
    let later = keychain_destination(address_nobody_listens_on(), "row-id");
    app.runtime.update(|state, _| {
        state.send_selection(later, "later", SendOptions::default(), false);
    });
    app.wait_until("both sends to be listed", |state| {
        !state.uploads.preparations.is_preparing() && state.uploads.jobs().len() == 2
    });

    cards.ingest_the_second(&mut app);
    app.wait_until("the second half to take over", |state| {
        !state.uploads.preparations.is_planning()
    });

    let listed: Vec<(String, String)> = (app.state().uploads.jobs().iter())
        .map(|job| (job.file_name.clone(), job.destination_name.clone()))
        .collect();
    let row = |file: &str, destination: &str| (file.to_owned(), destination.to_owned());
    assert_eq!(listed, [row(JPEG, "row"), row(RAW, "later")]);
}

#[test]
fn a_first_file_that_cannot_be_sent_any_more_stays_listed_and_nothing_follows_it() {
    let agency = Agency::new("lost");
    let cards = TwoCards::landing_first(HalfOf::Raw);
    let mut app = cards.ingest_the_first();
    agency.auto_send_to_it(&mut app, SendOptions::default());
    let _held = agency.hold();
    tag(&mut app);
    app.wait_until("the send to start", |state| {
        job_phase_of(state) == Some(UploadPhase::Sending)
    });
    // As after closing while the photo was being moved: listed, with no file to send.
    let database = app.config_file("state.sqlite");
    app.runtime.state.uploads.save_the_queue_and_wait();
    let mut saved = crate::saved_state::saved_in(&database).upload_queue;
    saved.iter_mut().for_each(|(_, job)| job.moving = true);
    app.runtime.update(|state, _| {
        let codes = state.metadata_tools.codes().shared_set();
        state.uploads.forget_every_job();
        state.uploads.restore(saved, &codes);
    });

    cards.ingest_the_second(&mut app);

    assert_eq!(phases(&app), [(RAW.to_owned(), UploadPhase::Unsendable)]);
    assert!(app.state().uploads.jobs()[0].failure.is_some());
}
