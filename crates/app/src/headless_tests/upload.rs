use std::path::Path;

use photorig_core::Rating;
use photorig_transfer::{
    AuthMethod, Credential, DestinationPreset, IfExists, JobId, Protocol, ResolvedDestination,
    UploadJob,
};
use rune::Key;

use super::problem_details::shown_details;
use super::upload_spinner::is_still_to_be_sent;
use super::*;
use crate::send::{SendOptions, Transmit};
use crate::state::{Overlay, QueuedUpload, UploadJobView, UploadMark, UploadPhase};
use crate::upload::work::PrepareWork;

fn raw_pair_folder() -> TempDir {
    let folder = tempfile::tempdir().unwrap();
    for (name, bytes) in [
        ("a.NEF", b"raw bytes of a".as_slice()),
        (
            "a.jpg",
            &jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1),
        ),
        ("a.xmp", b"<x:xmpmeta/>"),
        ("b.NEF", b"raw bytes of b"),
        ("b.xmp", b"<x:xmpmeta/>"),
    ] {
        std::fs::write(folder.path().join(name), bytes).unwrap();
    }
    folder
}

pub(super) fn ftp_preset(
    name: &str,
    host: &str,
    port: Option<u16>,
    auto_send_tagged: bool,
    include_xmp_sidecar: bool,
) -> DestinationPreset {
    DestinationPreset {
        id: format!("{name}-id"),
        name: name.into(),
        protocol: Protocol::Ftp,
        host: host.into(),
        port,
        user: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        auth: AuthMethod::Password,
        auto_send_tagged,
        include_xmp_sidecar,
        default_destination: false,
        pinned_certificate: None,
    }
}

fn job_names(app: &mut Harness) -> Vec<String> {
    app.wait_until("the photos to be planned", |state| {
        !state.uploads.preparations.is_planning()
    });
    listed_names(app)
}

fn listed_names(app: &Harness) -> Vec<String> {
    app.state()
        .uploads
        .jobs()
        .iter()
        .map(|job| job.file_name.clone())
        .collect()
}

fn scroll_upload_settings_down(app: &mut Harness) {
    let rect = app
        .runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some("upload-settings"))
        .unwrap()
        .rect;
    let [left, top, width, height] = rect;
    app.runtime
        .wheel_xy(left + width / 2.0, top + height / 2.0, 0.0, -3000.0);
    app.settle();
}

#[test]
fn upload_presets_are_added_edited_and_removed_and_persist() {
    let mut app = synthetic(5);
    app.command_key(',');
    app.click("tab-upload");

    app.click("preset-add");
    app.click("preset-name");
    app.type_text("agency");
    app.click("preset-host");
    app.type_text("ftp.example");
    app.click("preset-user");
    app.type_text("photographer");
    scroll_upload_settings_down(&mut app);
    app.click("preset-save");

    let saved = app.saved_state().destinations;
    assert_eq!(saved[0].0.host, "ftp.example");
    assert_eq!(saved[0].0.protocol, Protocol::Ftp);

    app.click("preset-edit0");
    app.click("preset-host");
    app.type_text("2");
    scroll_upload_settings_down(&mut app);
    app.click("preset-save");

    let presets = &app.state().uploads_ui.presets().presets;
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].host, "ftp.example2");
    assert_eq!(presets[0].name, "agency");

    app.wait_for_the_settings_to_be_written();
    let config = app.config;
    let reopened = launch_with_config(Options::default(), config);
    let presets = &reopened.state().uploads_ui.presets().presets;
    assert_eq!(presets.len(), 1);
    assert_eq!(presets[0].host, "ftp.example2");

    let mut reopened = reopened;
    reopened.command_key(',');
    reopened.click("tab-upload");
    reopened.click("preset-remove0");

    assert!(reopened.state().uploads_ui.presets().presets.is_empty());
}

#[test]
fn the_upload_dialog_enqueues_the_raw_and_its_sidecar_for_the_selection() {
    let folder = raw_pair_folder();
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            true,
        )]);
    });

    app.command_key('a');
    app.key_with(Key::Command('u'), alt_command());

    assert!(app.shows("upload-dialog"));
    app.click("send-rename");
    app.type_text("{filenamebase}-final");
    app.click("upload-send");

    assert!(matches!(app.state().overlay.top, Overlay::None));
    assert_eq!(
        job_names(&mut app),
        [
            "a-final.NEF",
            "a-final.xmp",
            "a-final.jpg",
            "b-final.NEF",
            "b-final.xmp",
        ]
    );
    assert_eq!(app.state().uploads.unfinished_count(), 5);
    assert!(
        app.state()
            .uploads
            .jobs()
            .iter()
            .all(|job| job.destination_name == "agency")
    );
}

#[test]
fn choosing_the_jpeg_of_a_pair_sends_the_companion_without_a_sidecar() {
    let folder = raw_pair_folder();
    let mut app = launch(Options {
        folder: Some(folder.path().to_owned()),
        ..Options::default()
    });
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            true,
        )]);
    });

    app.select_photo(0);
    app.key_with(Key::Command('u'), alt_command());
    app.runtime.update(|state, _| {
        state
            .overlay
            .upload_dialog_mut()
            .unwrap()
            .options
            .paired_files = crate::send::PairedFiles::JpegOnly
    });
    app.click("upload-send");

    assert_eq!(job_names(&mut app), ["a.jpg"]);
    assert!(
        app.state()
            .uploads
            .jobs()
            .iter()
            .all(|job| !job.file_name.ends_with(".xmp"))
    );
}

#[test]
fn the_uploads_panel_follows_queue_events() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ]);
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    std::fs::create_dir(server_root.path().join("incoming")).unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );

    app.runtime.update(|state, _| {
        for (photo, name) in [(0, "a.jpg"), (1, "b.jpg")] {
            state.uploads.enqueue(QueuedUpload::an_untouched_file(
                state.photos.records()[photo].path.clone(),
                UploadJob {
                    local_path: folder.path().join(name),
                    destination: password_destination(server.address),
                    remote_file_name: None,
                    if_exists: Default::default(),
                },
                name,
                "agency",
            ));
        }
    });

    app.wait_until("uploads succeed", |state| {
        state.uploads.jobs().len() == 2
            && state
                .uploads
                .jobs()
                .iter()
                .all(|job| job.phase == UploadPhase::Succeeded)
    });
    assert!(app.state().uploads.unfinished_count() == 0);
    let uploaded = std::fs::read(server_root.path().join("incoming/a.jpg")).unwrap();
    assert_eq!(
        uploaded,
        std::fs::read(folder.path().join("a.jpg")).unwrap()
    );

    app.click("nav-uploads");
    assert!(app.shows("uploads-panel"));
    for job in app.state().uploads.jobs() {
        assert!(app.shows(&format!("job{}-sent", job.job.0)));
    }

    let refusing_root = tempfile::tempdir().unwrap();
    let refusing = super::ftp_server::ScriptedFtpServer::spawn(
        refusing_root.path(),
        super::ftp_server::ServerBehavior {
            refuse_login: true,
            ..super::ftp_server::ServerBehavior::default()
        },
    );
    app.runtime.update(|state, _| {
        state.uploads.enqueue(QueuedUpload::an_untouched_file(
            state.photos.records()[0].path.clone(),
            UploadJob {
                local_path: folder.path().join("a.jpg"),
                destination: password_destination(refusing.address),
                remote_file_name: None,
                if_exists: Default::default(),
            },
            "a.jpg",
            "agency",
        ));
    });

    app.wait_until("the failed job shows its reason", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.phase == UploadPhase::Failed)
    });
    let failed = app
        .state()
        .uploads
        .jobs()
        .iter()
        .find(|job| job.phase == UploadPhase::Failed)
        .unwrap();
    assert!(
        failed
            .failure
            .as_deref()
            .unwrap_or_default()
            .contains("login refused"),
        "{:?}",
        failed.failure
    );
    let failed_job = (app.state().uploads.jobs().iter())
        .find(|job| job.phase == UploadPhase::Failed)
        .map(|job| job.job.0)
        .expect("waited for a failed job above");
    assert!(app.shows(&format!("job{failed_job}-retry")));
}

#[test]
fn only_the_photo_being_sent_has_a_progress_line() {
    let folder = tempfile::tempdir().unwrap();
    let mut app = open(&folder);
    queue_of_queued_jobs(&mut app, 2);
    app.runtime.update(|state, _| {
        let mut jobs = state.uploads.jobs().to_vec();
        jobs[0].phase = UploadPhase::Sending;
        state.uploads.replace_jobs(jobs);
    });
    app.click("nav-uploads");

    assert!(app.shows("job0-bar"));
    assert!(!app.shows("job1-bar"));
}

const QUEUED_JOBS: u64 = 3_000;

pub(super) fn queue_of_queued_jobs(app: &mut Harness, count: u64) {
    app.runtime.update(|state, _| {
        state.uploads.replace_jobs(
            (0..count)
                .map(|id| UploadJobView {
                    job: photorig_transfer::JobId(id),
                    file_name: format!("photo{id}.jpg"),
                    destination_name: "agency".into(),
                    phase: UploadPhase::Queued,
                    bytes_sent: 0,
                    bytes_total: 1024,
                    failure: None,
                })
                .collect(),
        );
    });
}

pub(super) fn mounted_job_rows(app: &Harness) -> usize {
    (app.runtime.elements().iter())
        .filter(|element| {
            element.key.as_deref().is_some_and(|key| {
                key.strip_prefix("job")
                    .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()))
            })
        })
        .count()
}

#[test]
fn a_long_queue_builds_only_the_jobs_in_view_newest_first() {
    let mut app = synthetic(5);
    queue_of_queued_jobs(&mut app, QUEUED_JOBS);

    app.click("nav-uploads");

    assert!(app.shows("job2999") && app.shows("job2999-cancel"));
    assert!(!app.shows("job0"));
    assert!(mounted_job_rows(&app) < 40, "{}", mounted_job_rows(&app));
}

#[test]
fn scrolling_a_long_queue_reaches_its_oldest_job_and_a_new_job_waits_on_top() {
    let mut app = synthetic(5);
    queue_of_queued_jobs(&mut app, QUEUED_JOBS);
    app.click("nav-uploads");

    app.runtime
        .update(|_, transaction| transaction.scroll_into_view("job0"));
    app.settle();

    assert!(app.shows("job0"));
    assert!(!app.shows("job2999"));
    app.runtime.update(|state, _| {
        state.uploads.push_job(UploadJobView {
            job: photorig_transfer::JobId(QUEUED_JOBS),
            file_name: "latest.jpg".into(),
            destination_name: "agency".into(),
            phase: UploadPhase::Queued,
            bytes_sent: 0,
            bytes_total: 1024,
            failure: None,
        })
    });
    app.settle();

    assert!(app.shows("job0") && !app.shows("job3000"));
    app.runtime
        .update(|_, transaction| transaction.scroll_into_view("job3000"));
    app.settle();
    assert!(app.shows("job3000") && !app.shows("job0"));
}

#[test]
fn a_failed_job_keeps_its_whole_reason_behind_the_icon_beside_failed() {
    let reason = "the server rejected the request: 421 Could not listen for passive connection: invalid passive IP";
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.uploads.replace_jobs(vec![UploadJobView {
            job: photorig_transfer::JobId(7),
            file_name: "a.jpg".into(),
            destination_name: "agency".into(),
            phase: UploadPhase::Failed,
            bytes_sent: 0,
            bytes_total: 1024,
            failure: Some(reason.into()),
        }]);
    });
    app.click("nav-uploads");
    assert!(app.shows_text("failed") && app.shows("job7-retry"));
    assert!(!app.shows_text(reason));

    app.click("job7-details");

    assert_eq!(shown_details(&app).as_deref(), Some(reason));
}

#[test]
fn a_photo_that_cannot_be_prepared_says_upload_failed_with_the_reason_behind_the_icon() {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.uploads.preparations.hold_back_preparation();
        let photo = state.photos.records()[0].path.clone();
        let destination = password_destination("127.0.0.1:21".parse().unwrap());
        let job = state
            .uploads
            .start_preparing(a_jpeg_to_render(&photo, &destination))
            .unwrap();
        state
            .uploads
            .sink()
            .deliver(crate::upload::work::WorkNotice::PrepareFailed {
                photo,
                file_name: "a.jpg".into(),
                reason: "cannot read the photo: permission denied".into(),
                target: crate::upload::work::UploadTarget {
                    destination,
                    destination_name: "agency".into(),
                    preset_id: None,
                    if_exists: IfExists::Skip,
                    log_folder: None,
                },
                job,
                cancel: Default::default(),
            });
    });
    app.wait_until("the notice", |state| state.notices.toast().is_some());

    assert!(app.shows_text("Upload failed"));
    app.click("toast-details");

    assert_eq!(
        shown_details(&app).as_deref(),
        Some("a.jpg: cannot read the photo: permission denied")
    );
    assert_eq!(app.state().uploads.jobs()[0].phase, UploadPhase::Failed);
}

#[test]
fn an_upload_that_fails_for_good_is_announced_and_a_retry_is_not() {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state
            .uploads
            .replace_jobs(vec![upload_job_view(7, "a.jpg")])
    });
    app.settle();

    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Retrying {
            job: photorig_transfer::JobId(7),
            file_name: "a.jpg".into(),
            attempt: 2,
            delay: std::time::Duration::from_secs(1),
        },
    );
    assert!(!app.shows("toast"));

    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Failed {
            job: photorig_transfer::JobId(7),
            file_name: "a.jpg".into(),
            reason: "connection refused".into(),
            trust_problem: None,
        },
    );

    assert!(app.shows_text("Upload failed"));
    app.click("toast-details");
    assert_eq!(
        shown_details(&app).as_deref(),
        Some("a.jpg: connection refused")
    );
}

#[test]
fn failed_uploads_count_up_until_a_file_is_sent() {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.uploads.replace_jobs(
            (0..14)
                .map(|number| upload_job_view(number, &format!("photo{number}.jpg")))
                .collect(),
        );
    });

    for number in 0..12 {
        deliver_upload_event(
            &mut app,
            photorig_transfer::UploadEvent::Failed {
                job: photorig_transfer::JobId(number),
                file_name: format!("photo{number}.jpg"),
                reason: "connection refused".into(),
                trust_problem: None,
            },
        );
        let toast = app.state().notices.toast().expect("a failure notice");
        if number == 0 {
            assert_eq!(toast.message, "Upload failed");
            assert_eq!(
                toast.detail.as_deref(),
                Some("photo0.jpg: connection refused")
            );
        } else if number == 1 {
            assert_eq!(toast.message, "2 uploads failed");
            assert_eq!(
                toast.detail.as_deref(),
                Some("photo0.jpg: connection refused\nphoto1.jpg: connection refused")
            );
        } else if number == 11 {
            assert_eq!(toast.message, "12 uploads failed");
            let detail = toast.detail.as_deref().expect("all reasons");
            for earlier in 0..12 {
                assert!(
                    detail.contains(&format!("photo{earlier}.jpg: connection refused")),
                    "{detail}"
                );
            }
        }
    }
    assert!(app.shows_text("12 uploads failed"));
    let diagnostics = app.state().diagnostics_text();
    assert_eq!(
        diagnostics.matches("- Upload failed: photo").count(),
        12,
        "{diagnostics}"
    );
    assert!(!diagnostics.contains("12 uploads failed"), "{diagnostics}");

    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Succeeded {
            job: photorig_transfer::JobId(12),
            file_name: "photo12.jpg".into(),
            remote_file_name: "photo12.jpg".into(),
        },
    );
    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Failed {
            job: photorig_transfer::JobId(13),
            file_name: "photo13.jpg".into(),
            reason: "disk full".into(),
            trust_problem: None,
        },
    );

    let toast = app.state().notices.toast().expect("a new failure notice");
    assert_eq!(toast.message, "Upload failed");
    assert_eq!(toast.detail.as_deref(), Some("photo13.jpg: disk full"));
}

#[test]
fn a_running_upload_can_be_canceled() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior {
            read_delay: std::time::Duration::from_millis(20),
            ..super::ftp_server::ServerBehavior::default()
        },
    );
    let more_than_the_loopback_buffers_hold: Vec<u8> =
        (0..4 * 1024 * 1024).map(|byte| byte as u8).collect();
    let big_path = folder.path().join("big.jpg");
    std::fs::write(&big_path, &more_than_the_loopback_buffers_hold).unwrap();

    let mut enqueued: Vec<photorig_transfer::JobId> = Vec::new();
    app.runtime.update(|state, _| {
        let job_id = state.uploads.enqueue(QueuedUpload::an_untouched_file(
            state.photos.records()[0].path.clone(),
            UploadJob {
                local_path: big_path.clone(),
                destination: password_destination(server.address),
                remote_file_name: Some("big.jpg".into()),
                if_exists: Default::default(),
            },
            "big.jpg",
            "agency",
        ));
        enqueued.push(job_id);
    });
    app.wait_until("the upload is sending", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.phase == UploadPhase::Sending)
    });

    let job_id = enqueued[0];
    app.click("nav-uploads");
    app.click(&format!("job{}-cancel", job_id.0));

    app.wait_until("the upload is canceled", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.phase == UploadPhase::Canceled)
    });
}

#[test]
fn tagging_a_photo_auto_sends_to_the_preset_that_asks_for_it() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ]);
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            true,
            false,
        )]);
    });

    app.type_text("t");

    assert_eq!(job_names(&mut app), ["a.jpg"]);
    assert!(
        app.state()
            .uploads
            .jobs()
            .iter()
            .all(|job| job.destination_name == "agency")
    );

    app.type_text("t");

    assert_eq!(job_names(&mut app), ["a.jpg"]);
}

#[test]
fn export_copies_the_selection_with_a_rename_and_a_resized_jpeg() {
    let folder = photo_folder(&[("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00")]);
    let mut app = open(&folder);
    let target = tempfile::tempdir().unwrap();

    app.key_with(Key::Command('e'), shift_command());
    app.click("export-browse");
    app.runtime
        .resolve_file_dialog(Some(target.path().to_owned()))
        .unwrap();
    app.settle();
    app.click("export-rename");
    app.type_text("{filenamebase}-copy");
    app.click("export-resize-toggle");
    app.runtime.update(|state, _| {
        if let Overlay::Export(dialog) = &mut state.overlay.top {
            dialog.resize.long_edge.set_value(Some(24.0));
        }
    });
    app.click("export-run");

    app.wait_until("the export finishes", |state| {
        state
            .notices
            .toast()
            .as_ref()
            .is_some_and(|toast| toast.message.starts_with("Exported"))
    });
    let exported = std::fs::read(target.path().join("a-copy.jpg")).unwrap();
    let decoded = photorig_preview::decode_jpeg(&exported, None).unwrap();
    assert_eq!(decoded.width.max(decoded.height), 24);
    assert!(
        photorig_meta::read_jpeg_segments(&mut &exported[..])
            .unwrap()
            .xmp_packet()
            .is_some()
    );
}

#[test]
fn the_upload_dialog_resizes_nothing_until_the_resize_switch_is_turned_on() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });

    app.key_with(Key::Command('u'), alt_command());
    app.runtime.update(|state, _| {
        state.overlay.upload_dialog_mut().unwrap().options.transmit =
            crate::send::Transmit::SavedAsJpeg
    });
    app.settle();
    assert!(!app.shows("send-resize"));
    assert_eq!(
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .resize
            .pixels(),
        None
    );

    app.click("send-resize-toggle");
    assert!(app.shows("send-resize"));
    assert_eq!(
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .resize
            .pixels(),
        Some(2048)
    );

    app.click("send-resize-toggle");
    assert!(!app.shows("send-resize"));
    assert_eq!(
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .resize
            .pixels(),
        None
    );
}

#[test]
fn the_watermark_is_off_until_its_switch_is_turned_on_and_only_offered_for_jpeg() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    app.key_with(Key::Command('u'), alt_command());
    assert!(!app.shows("send-watermark-toggle"));

    app.runtime.update(|state, _| {
        state.overlay.upload_dialog_mut().unwrap().options.transmit =
            crate::send::Transmit::SavedAsJpeg
    });
    app.settle();
    assert!(app.shows("send-watermark-toggle"));
    assert!(!app.shows("send-watermark-cell-0"));
    assert_eq!(
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .to_options()
            .watermark,
        None
    );

    app.click("send-watermark-toggle");
    app.click("send-watermark-kind");
    app.runtime.update(|state, _| {
        let draft = &mut state.overlay.upload_dialog_mut().unwrap().options.watermark;
        draft.kind = crate::state::MarkKind::Text;
        draft.text = rune::TextEdit::new("Alex Photo");
    });
    app.settle();
    app.click("send-watermark-cell-0");

    let watermark = app
        .state()
        .overlay
        .upload_dialog()
        .unwrap()
        .options
        .to_options()
        .watermark
        .expect("a switched-on watermark with text");
    assert_eq!(watermark.position, crate::send::GridPosition::TopLeft);
    assert!(app.shows("send-watermark-size"));
    assert!(app.shows("send-watermark-opacity"));
}

#[test]
fn arrows_move_along_a_segmented_choice_without_picking_it_and_space_picks_it() {
    let mut app = synthetic(5);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    app.key_with(Key::Command('u'), alt_command());
    let transmit = |app: &Harness| {
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .to_options()
            .transmit
    };
    app.click("send-transmit-segment0");

    app.press(Key::Right);
    assert_eq!(transmit(&app), Transmit::Original);
    app.type_text(" ");

    assert_eq!(transmit(&app), Transmit::SavedAsJpeg);
}

#[test]
fn sending_without_the_resize_switch_uploads_the_original_file_as_is() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    app.key_with(Key::Command('u'), alt_command());
    app.click("upload-send");
    app.press(Key::Right);

    app.command_key('u');

    assert_eq!(job_names(&mut app), ["a.jpg", "b.jpg"]);
    let used = app.state().uploads_ui.send_options_for(Some("agency"));
    assert!(used.resize_long_edge.is_none());
    assert_eq!(app.state().uploads.staged_file_count(), 0);
}

#[test]
fn ctrl_u_resizes_only_for_a_destination_that_remembers_a_resize() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![
            ftp_preset("plain", "127.0.0.1", Some(1), false, false),
            ftp_preset("small", "127.0.0.1", Some(1), false, false),
        ]);
        state.uploads_ui.stage_send_options(
            "small-id",
            SendOptions {
                resize_long_edge: Some(1280),
                ..SendOptions::default()
            },
        );
    });
    app.key_with(Key::Command('u'), alt_command());

    app.runtime
        .update(|state, _| state.choose_upload_destination("small"));
    assert_eq!(
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .resize
            .pixels(),
        Some(1280)
    );
    app.runtime
        .update(|state, _| state.choose_upload_destination("plain"));
    assert_eq!(
        app.state()
            .overlay
            .upload_dialog()
            .unwrap()
            .options
            .resize
            .pixels(),
        None
    );
}

#[test]
fn the_export_dialog_resizes_nothing_until_its_resize_switch_is_turned_on() {
    let mut app = synthetic(5);
    app.key_with(Key::Command('e'), shift_command());

    assert!(app.shows("export-resize-toggle"));
    assert!(!app.shows("export-resize"));
    assert_eq!(
        app.state().overlay.export_dialog().unwrap().resize.pixels(),
        None
    );

    app.click("export-resize-toggle");
    assert!(app.shows("export-resize"));
}

#[test]
fn closing_the_export_dialog_while_typing_the_size_drops_what_was_typed() {
    let mut app = synthetic(5);
    app.key_with(Key::Command('e'), shift_command());
    app.click("export-resize-toggle");
    let untouched = app.state().overlay.export_dialog().unwrap().resize.pixels();
    app.click("export-resize");
    app.type_text("12");

    app.click("close-export");
    app.key_with(Key::Command('e'), shift_command());
    app.click("export-resize-toggle");

    assert_eq!(
        app.state().overlay.export_dialog().unwrap().resize.pixels(),
        untouched
    );
}

#[test]
fn a_reopened_export_dialog_starts_from_nothing_chosen() {
    let folder = two_photo_library();
    let mut app = open(&folder);

    app.key_with(Key::Command('e'), shift_command());
    app.click("export-rename");
    app.type_text("left over");
    app.click("close-export");

    app.key_with(Key::Command('e'), shift_command());

    let chosen = |app: &mut Harness| {
        let mut left = None;
        app.runtime.update(|state, _| {
            left = state
                .overlay
                .export_dialog()
                .map(|dialog| (dialog.folder.clone(), dialog.rename.text.clone()));
        });
        left
    };
    assert_eq!(chosen(&mut app), Some((None, String::new())));
    assert_eq!(
        app.state().overlay.export_dialog().unwrap().resize.pixels(),
        None
    );
}

#[test]
fn the_photo_menu_sends_uploads_and_exports_through_the_same_actions() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });

    open_photo_menu(&mut app);
    app.click("menu-send");
    assert_eq!(job_names(&mut app), ["a.jpg"]);
    assert!(!overlay_is_open(&app));

    open_photo_menu(&mut app);
    app.click("menu-upload");
    assert!(matches!(app.state().overlay.top, Overlay::UploadDialog(_)));
    app.press(Key::Escape);

    open_photo_menu(&mut app);
    app.click("menu-export");
    assert!(matches!(app.state().overlay.top, Overlay::Export(_)));
}

fn open_photo_menu(app: &mut Harness) {
    app.runtime.update(|state, transaction| {
        state.open_photo_menu(0, rune::PointerPress { x: 420.0, y: 150.0 }, transaction);
    });
    app.settle();
}

fn default_marked(mut preset: DestinationPreset) -> DestinationPreset {
    preset.default_destination = true;
    preset
}

fn two_photo_library() -> TempDir {
    photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ])
}

fn element_rect(app: &Harness, key: &str) -> [f32; 4] {
    app.runtime
        .elements()
        .into_iter()
        .find(|element| element.key.as_deref() == Some(key))
        .unwrap_or_else(|| panic!("no element {key:?}"))
        .rect
}

fn overlay_is_open(app: &Harness) -> bool {
    !matches!(app.state().overlay.top, Overlay::None)
}

#[test]
fn ctrl_u_sends_the_selection_to_the_default_preset_without_any_overlay() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![
            ftp_preset("agency", "127.0.0.1", Some(1), false, false),
            default_marked(ftp_preset("wire", "127.0.0.1", Some(1), false, false)),
        ]);
    });
    app.command_key('a');

    app.command_key('u');

    assert!(!overlay_is_open(&app));
    assert!(!app.shows("upload-dialog"));
    assert_eq!(job_names(&mut app), ["a.jpg", "b.jpg"]);
    assert!(
        app.state()
            .uploads
            .jobs()
            .iter()
            .all(|job| job.destination_name == "wire")
    );
    assert_eq!(app.state().uploads.unfinished_count(), 2);
}

#[test]
fn culling_keys_keep_working_while_an_upload_runs_with_the_job_list_open() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    app.command_key('a');
    app.command_key('u');
    app.click("nav-uploads");
    assert!(app.shows("uploads-panel"));

    app.press(Key::Right);
    app.type_text("t");
    app.type_text("3");

    assert!(app.shows("uploads-panel"));
    assert!(!overlay_is_open(&app));
    assert_eq!(app.state().uploads.unfinished_count(), 2);
    let record = &app.state().photos.records()[1];
    assert_eq!(
        (record.tagged, record.rating),
        (true, Rating::new(3).unwrap())
    );
    assert_eq!(app.state().browsing.cursor(), 1);
}

#[test]
fn the_job_list_opens_inside_the_sidebar_and_toggles_from_the_uploads_row() {
    let mut app = synthetic(5);
    let grid_width_before = app.runtime.find("sidebar").map(|_| {
        app.state()
            .window
            .panels
            .length_of(crate::panels::PanelEdge::Sidebar)
    });

    app.click("nav-uploads");
    assert!(app.shows("uploads-panel"));
    assert!(!overlay_is_open(&app));
    let sidebar = element_rect(&app, "sidebar");
    let list = element_rect(&app, "uploads-panel");
    assert!(list[0] >= sidebar[0] && list[0] + list[2] <= sidebar[0] + sidebar[2]);
    assert_eq!(
        Some(
            app.state()
                .window
                .panels
                .length_of(crate::panels::PanelEdge::Sidebar)
        ),
        grid_width_before
    );

    app.click("nav-uploads");
    assert!(!app.shows("uploads-panel"));
}

#[test]
fn queued_photos_carry_a_sending_mark_until_the_upload_is_canceled() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    let first_photo = app.state().photos.records()[0].path.clone();

    app.command_key('u');

    assert!(is_still_to_be_sent(
        app.state().uploads.marks.mark_of(&first_photo)
    ));
    let job = app.state().uploads.jobs()[0].job;
    app.runtime.update(|state, _| state.cancel_upload_job(job));
    app.wait_until("the mark is cleared", |state| {
        state.uploads.marks.mark_of(&first_photo).is_none()
    });
}

#[test]
fn an_upload_mark_stays_with_its_photo_when_another_folder_opens() {
    let sent = two_photo_library();
    let other = two_photo_library();
    let mut app = open(&sent);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    let sent_photo = app.state().photos.records()[0].path.clone();
    app.command_key('u');

    app.runtime
        .update(|state, transaction| state.open_folder(other.path(), transaction));
    app.settle();

    let other_photo = app.state().photos.records()[0].path.clone();
    assert_ne!(other_photo, sent_photo);
    assert_eq!(app.state().uploads.marks.mark_of(&other_photo), None);
    assert!(is_still_to_be_sent(
        app.state().uploads.marks.mark_of(&sent_photo)
    ));
}

#[test]
fn the_upload_dialog_header_and_send_button_stay_inside_a_short_window() {
    let app = upload_dialog_in_a_short_window();

    let title = app
        .runtime
        .elements()
        .into_iter()
        .find(|element| element.text.as_deref() == Some("Upload"))
        .expect("the upload dialog title");
    for (name, rect) in [
        ("upload-dialog", rect_of(&app, "upload-dialog")),
        ("title", title.rect),
        ("upload-send", rect_of(&app, "upload-send")),
    ] {
        assert_inside_window(name, rect);
    }
}

#[test]
fn the_upload_dialog_options_scroll_in_a_short_window() {
    let mut app = upload_dialog_in_a_short_window();
    app.runtime.update(|state, _| {
        state.overlay.upload_dialog_mut().unwrap().options.transmit = Transmit::SavedAsJpeg;
    });
    app.settle();

    let (x, y) = app.position("upload-options");
    app.runtime
        .wheel_event(rune::WheelEvent::new(0.0, -1000.0).at(x, y).notch(true));
    super::grid_scrollbar::advance(&mut app, 1.0);

    let elements = app.runtime.elements();
    let find = |key: &str| {
        elements
            .iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
    };
    let options = find("upload-options");
    let send_log = find("send-log");
    let destination = elements
        .iter()
        .find(|element| element.text.as_deref() == Some("Destination"))
        .expect("the first option");
    let options_bottom = options.rect[1] + options.rect[3];
    let send_log_bottom = send_log.rect[1] + send_log.rect[3];

    assert!(options.scroll_axes[1]);
    assert!(
        send_log.rect[1] >= options.rect[1] - 0.5 && send_log_bottom <= options_bottom + 0.5,
        "the last option is not visible after scrolling"
    );
    assert!(
        destination.rect[1] + destination.rect[3] <= options.rect[1] + 0.5,
        "the options did not scroll far enough"
    );
}

fn upload_dialog_in_a_short_window() -> Harness {
    let options = Options {
        synthetic_count: 5,
        ..Options::default()
    };
    let mut app = launch_in_a_window(options, tempfile::tempdir().unwrap(), SHORT_WINDOW);
    app.key_with(Key::Command('u'), alt_command());
    app
}

#[test]
fn ctrl_u_opens_the_upload_dialog_when_there_is_no_preset_yet() {
    let mut app = synthetic(5);

    app.command_key('u');

    assert!(matches!(app.state().overlay.top, Overlay::UploadDialog(_)));
    assert!(app.shows("upload-add-destination"));
    assert!(app.state().uploads.jobs().is_empty());
}

#[test]
fn the_send_shortcut_sends_to_the_default_without_opening_the_job_list() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });

    app.command_key('u');

    assert_eq!(job_names(&mut app), ["a.jpg"]);
    assert!(!app.shows("uploads-panel"));
    assert!(!overlay_is_open(&app));
}

#[test]
fn the_marked_default_wins_over_the_last_used_destination() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![
            default_marked(ftp_preset("wire", "127.0.0.1", Some(1), false, false)),
            ftp_preset("agency", "127.0.0.1", Some(1), false, false),
        ]);
        state.uploads_ui.last_destination = Some("agency".into());
    });

    app.command_key('u');

    assert_eq!(app.state().uploads.jobs()[0].destination_name, "wire");
}

#[test]
fn without_a_marked_default_ctrl_u_uses_the_last_used_destination() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![
            ftp_preset("wire", "127.0.0.1", Some(1), false, false),
            ftp_preset("agency", "127.0.0.1", Some(1), false, false),
        ]);
        state.uploads_ui.last_destination = Some("agency".into());
    });

    app.command_key('u');

    assert_eq!(app.state().uploads.jobs()[0].destination_name, "agency");
}

#[test]
fn ctrl_u_reuses_the_rename_and_resize_options_last_sent_from_the_dialog() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![ftp_preset(
            "agency",
            "127.0.0.1",
            Some(1),
            false,
            false,
        )]);
    });
    app.key_with(Key::Command('u'), alt_command());
    app.click("send-rename");
    app.type_text("{filenamebase}-final");
    app.click("upload-send");
    assert_eq!(job_names(&mut app), ["a-final.jpg"]);

    app.press(Key::Right);
    app.command_key('u');

    assert_eq!(job_names(&mut app), ["a-final.jpg", "b-final.jpg"]);
}

#[test]
fn marking_a_preset_as_default_unmarks_the_previous_default() {
    let mut app = synthetic(5);
    app.keep_destinations(vec![
        default_marked(ftp_preset("wire", "127.0.0.1", Some(1), false, false)),
        ftp_preset("agency", "127.0.0.1", Some(1), false, false),
    ]);

    app.command_key(',');
    app.click("tab-upload");
    app.click("preset-edit1");
    app.runtime.update(|state, _| state.toggle_preset_default());
    app.runtime.update(|state, _| state.save_preset_draft());
    app.settle();

    let defaults: Vec<&str> = app
        .state()
        .uploads_ui
        .presets()
        .presets
        .iter()
        .filter(|preset| preset.default_destination)
        .map(|preset| preset.name.as_str())
        .collect();
    assert_eq!(defaults, ["agency"]);
    let saved = app.saved_state().destinations;
    let saved_defaults = saved
        .iter()
        .filter(|(preset, _)| preset.default_destination);
    assert_eq!(saved_defaults.count(), 1);
}

fn password_destination(address: std::net::SocketAddr) -> ResolvedDestination {
    ResolvedDestination {
        protocol: Protocol::Ftp,
        host: "127.0.0.1".into(),
        port: address.port(),
        username: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        credential: Credential::Password("correct horse".into()),
        pinned_certificate: None,
    }
}

impl Harness {
    fn select_photo(&mut self, index: usize) {
        self.runtime.update(|state, transaction| {
            state.select(index);
            transaction.instant();
        });
        self.settle();
    }
}

#[test]
fn a_send_applies_the_options_saved_for_the_destination() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );
    let logs = tempfile::tempdir().unwrap();
    let options = SendOptions {
        transmit: Transmit::SavedAsJpeg,
        jpeg_quality: 70,
        rename_template: "match-{seq:3}".into(),
        next_sequence: 5,
        save_copy: true,
        upload_log_folder: Some(logs.path().to_owned()),
        ..SendOptions::default()
    };

    app.keep_destinations(vec![ftp_preset(
        "agency",
        "127.0.0.1",
        Some(server.address.port()),
        false,
        false,
    )]);
    app.runtime.update(|state, _| {
        state.select_several(vec![0, 1]);
        state.send_selection(
            password_destination(server.address),
            "agency",
            options,
            false,
        );
    });
    app.wait_until("both photos sent", |state| {
        state.uploads.jobs().len() == 2
            && state
                .uploads
                .jobs()
                .iter()
                .all(|job| job.phase == UploadPhase::Succeeded)
    });

    let incoming = server_root.path().join("incoming");
    app.wait_until("copies saved", |_| {
        ["match-005.jpg", "match-006.jpg"]
            .iter()
            .all(|name| folder.path().join("sent").join(name).is_file())
    });
    for name in ["match-005.jpg", "match-006.jpg"] {
        let uploaded = std::fs::read(incoming.join(name)).unwrap();
        assert!(
            photorig_preview::decode_jpeg(&uploaded, None).is_ok(),
            "{name}"
        );
        assert_eq!(
            std::fs::read(folder.path().join("sent").join(name)).unwrap(),
            uploaded
        );
    }
    let log = std::fs::read_to_string(logs.path().join("upload-log.txt")).unwrap();
    let mut lines: Vec<&str> = log.lines().collect();
    lines.sort_by_key(|line| line.split('\t').nth(2).map(str::to_owned));
    assert_eq!(lines.len(), 2, "{log}");
    assert!(lines[0].ends_with("\tagency\tmatch-005.jpg\tsent"), "{log}");
    assert!(lines[1].ends_with("\tagency\tmatch-006.jpg\tsent"), "{log}");
    assert_eq!(app.saved_state().destinations[0].1.next_sequence, 7);
    assert_eq!(app.state().uploads.staged_file_count(), 0);
    assert_eq!(
        std::fs::read(folder.path().join("a.jpg")).unwrap(),
        jpeg_taken_with("NIKON Z 6", "2026:12:01 10:00:00", 1)
    );
}

#[test]
fn the_dialogs_options_are_saved_for_the_destination_and_ctrl_u_reuses_them() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.keep_destinations(vec![ftp_preset(
        "agency",
        "127.0.0.1",
        Some(1),
        false,
        false,
    )]);
    app.key_with(Key::Command('u'), alt_command());
    app.runtime.update(|state, _| {
        let draft = &mut state.overlay.upload_dialog_mut().unwrap().options;
        draft.if_exists = IfExists::Skip;
        draft.transmit = Transmit::SavedAsJpeg;
        draft.rename = rune::TextEdit::new("web-{seq}");
    });
    app.click("upload-send");
    app.press(Key::Right);

    app.command_key('u');

    let saved = app.saved_state().destinations.remove(0).1;
    assert_eq!(saved.if_exists, IfExists::Skip);
    assert_eq!(saved.transmit, Transmit::SavedAsJpeg);
    app.wait_until("both prepared", |state| state.uploads.jobs().len() == 2);
    assert_eq!(job_names(&mut app), ["web-1.jpg", "web-2.jpg"]);
}

fn send_one_photo_with_a_copy(app: &mut Harness, address: std::net::SocketAddr) {
    let options = SendOptions {
        transmit: Transmit::SavedAsJpeg,
        save_copy: true,
        ..SendOptions::default()
    };
    app.runtime.update(|state, _| {
        state.select_several(vec![0]);
        state.send_selection(password_destination(address), "agency", options, false);
    });
}

#[test]
fn a_failing_upload_leaves_no_copy_and_can_still_be_retried() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior {
            refuse_login: true,
            ..super::ftp_server::ServerBehavior::default()
        },
    );

    send_one_photo_with_a_copy(&mut app, server.address);
    app.wait_until("the upload fails", |state| {
        state
            .uploads
            .jobs()
            .iter()
            .any(|job| job.phase == UploadPhase::Failed)
    });

    assert!(!folder.path().join("sent").exists());
    assert_eq!(app.state().uploads.staged_file_count(), 1);
}

#[test]
fn a_succeeding_upload_leaves_its_copy_in_the_sent_folder() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );

    send_one_photo_with_a_copy(&mut app, server.address);
    app.wait_until("the copy is saved", |_| {
        folder.path().join("sent/a.jpg").is_file()
    });

    let uploaded = std::fs::read(server_root.path().join("incoming/a.jpg")).unwrap();
    assert_eq!(
        std::fs::read(folder.path().join("sent/a.jpg")).unwrap(),
        uploaded
    );
}

fn a_jpeg_to_render(photo: &Path, destination: &ResolvedDestination) -> QueuedUpload {
    let mut upload = QueuedUpload::an_untouched_file(
        photo.to_owned(),
        UploadJob {
            local_path: photo.to_owned(),
            destination: destination.clone(),
            remote_file_name: Some("a.jpg".into()),
            if_exists: Default::default(),
        },
        "a.jpg",
        "agency",
    );
    upload.planned.content = crate::send::Content::Rendered {
        spec: crate::send::RenderSpec {
            quality: 90,
            size_limit_bytes: None,
            crop: None,
            long_edge: None,
            convert_to_srgb: false,
            watermark: None,
            orientation: photorig_core::Orientation::Normal,
        },
        template: None,
    };
    upload
}

fn send_both_photos_as_jpegs_while_preparation_waits(app: &mut Harness) {
    let options = SendOptions {
        transmit: Transmit::SavedAsJpeg,
        ..SendOptions::default()
    };
    send_both_photos_while_preparation_waits(app, options)
}

fn send_both_photos_while_preparation_waits(app: &mut Harness, options: SendOptions) {
    app.runtime.update(|state, _| {
        state.uploads.preparations.hold_back_preparation();
        state.select_several(vec![0, 1]);
        let destination = password_destination("127.0.0.1:21".parse().unwrap());
        state.send_selection(destination, "agency", options, false);
    });
}

fn photo_path(app: &Harness, index: usize) -> PathBuf {
    app.state().photos.records()[index].path.clone()
}

#[test]
fn starting_an_upload_shows_a_preparing_job_per_file_and_marks_the_photos_as_sending() {
    let folder = two_photo_library();
    let mut app = open(&folder);

    send_both_photos_as_jpegs_while_preparation_waits(&mut app);

    let phases: Vec<UploadPhase> = (app.state().uploads.jobs().iter())
        .map(|job| job.phase)
        .collect();
    assert_eq!(phases, [UploadPhase::Preparing, UploadPhase::Preparing]);
    for index in [0, 1] {
        let photo = photo_path(&app, index);
        assert_eq!(
            app.state().uploads.marks.mark_of(&photo),
            Some(UploadMark::Sending)
        );
    }
    assert_eq!(app.state().uploads.unfinished_count(), 2);
    app.click("nav-uploads");
    assert!(app.shows_text("preparing"));
}

fn run_the_held_back_work(app: &mut Harness) {
    app.runtime.update(|state, _| {
        for work in state.uploads.preparations.take_held_back_work() {
            if let Some(notice) = crate::upload::work::run_prepare_work(work) {
                state.uploads.sink().deliver(notice);
            }
        }
    });
    app.settle();
}

#[test]
fn canceling_a_job_before_its_photo_is_planned_removes_it_and_clears_the_mark() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    send_both_photos_as_jpegs_while_preparation_waits(&mut app);
    let first_job = app.state().uploads.jobs()[0].job;
    app.click("nav-uploads");

    app.click(&format!("job{}-cancel", first_job.0));
    run_the_held_back_work(&mut app);
    run_the_held_back_work(&mut app);

    assert_eq!(job_names(&mut app), ["b.jpg"]);
    assert_eq!(
        app.state().uploads.marks.mark_of(&photo_path(&app, 0)),
        None
    );
    assert!(is_still_to_be_sent(
        app.state().uploads.marks.mark_of(&photo_path(&app, 1))
    ));
    assert_eq!(app.state().uploads.staged_file_count(), 1);
}

#[test]
fn canceling_a_file_that_is_being_prepared_stops_it_and_leaves_no_file_behind() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    send_both_photos_as_jpegs_while_preparation_waits(&mut app);
    run_the_held_back_work(&mut app);
    let first_job = app.state().uploads.jobs()[0].job;
    app.click("nav-uploads");

    app.click(&format!("job{}-cancel", first_job.0));

    let jobs = app.state().uploads.jobs();
    assert_eq!(jobs[0].phase, UploadPhase::Canceled);
    assert_eq!(jobs[1].phase, UploadPhase::Preparing);
    assert_eq!(
        app.state().uploads.marks.mark_of(&photo_path(&app, 0)),
        None
    );
    assert!(app.shows(&format!("job{}-retry", first_job.0)));
    let mut works = app
        .runtime
        .state
        .uploads
        .preparations
        .take_held_back_work()
        .into_iter();
    let canceled = works.next().expect("the first file's work");
    let waiting = works.next().expect("the second file's work");
    assert!(works.next().is_none());
    assert!(canceled.cancel().is_cancelled());
    assert!(!waiting.cancel().is_cancelled());
    assert!(crate::upload::work::run_prepare_work(canceled).is_none());
    assert_eq!(app.state().uploads.staged_file_count(), 0);
}

#[test]
fn closing_asks_first_while_uploads_are_preparing_and_stops_asking_when_they_are_canceled() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    send_both_photos_as_jpegs_while_preparation_waits(&mut app);

    let mut response = None;
    app.runtime
        .update(|state, _| response = Some(state.ask_before_closing()));

    assert_eq!(response, Some(rune::CloseResponse::Defer));
    app.settle();
    assert!(matches!(app.state().overlay.top, Overlay::QuitConfirmation));
    assert!(app.shows_text("Upload preparation is running"));

    app.runtime.update(|state, _| {
        for job in state
            .uploads
            .jobs()
            .iter()
            .map(|job| job.job)
            .collect::<Vec<_>>()
        {
            state.cancel_upload_job(job);
        }
    });
    app.settle();

    assert!(matches!(app.state().overlay.top, Overlay::None));
    app.runtime
        .update(|state, _| response = Some(state.ask_before_closing()));
    assert_eq!(response, Some(rune::CloseResponse::Close));
}

#[test]
fn a_rename_uses_the_fields_edited_in_memory_and_reads_the_others_only_when_planning() {
    let folder = two_photo_library();
    let stored = photorig_meta::PhotoMetadata {
        fields: photorig_core::MetadataFields {
            headline: Some("OnDisk".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    photorig_meta::write_photo_metadata(&folder.path().join("b.jpg"), &stored).unwrap();
    let mut app = open(&folder);
    super::metadata::set_headline_and_city(&mut app, 0, "Edited", "Leipzig");
    let options = SendOptions {
        transmit: Transmit::SavedAsJpeg,
        rename_template: "{headline}".into(),
        ..SendOptions::default()
    };

    send_both_photos_while_preparation_waits(&mut app, options);

    assert_eq!(listed_names(&app), ["a.jpg", "b.jpg"]);
    run_the_held_back_work(&mut app);
    assert_eq!(listed_names(&app), ["Edited.jpg", "OnDisk.jpg"]);
}

#[test]
fn a_batch_is_prepared_and_sent_even_when_one_photo_cannot_be_prepared() {
    let photos: Vec<(String, &str, &str)> = (0..6)
        .map(|number| {
            (
                format!("{number}.jpg"),
                "NIKON Z 6",
                ["2026:12:01 10:00:00", "2026:12:01 10:00:01"][number % 2],
            )
        })
        .collect();
    let described: Vec<(&str, &str, &str)> = photos
        .iter()
        .map(|(name, camera, time)| (name.as_str(), *camera, *time))
        .collect();
    let folder = photo_folder(&described);
    let mut app = open(&folder);
    std::fs::remove_file(folder.path().join("3.jpg")).unwrap();
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );

    app.runtime.update(|state, _| {
        state.select_several((0..6).collect());
        let options = SendOptions {
            transmit: Transmit::SavedAsJpeg,
            ..SendOptions::default()
        };
        state.send_selection(
            password_destination(server.address),
            "agency",
            options,
            false,
        );
    });
    app.wait_until("every file to finish", |state| {
        state.uploads.jobs().len() == 6
            && state
                .uploads
                .jobs()
                .iter()
                .all(|job| job.phase.is_finished())
    });

    let failed: Vec<String> = (app.state().uploads.jobs().iter())
        .filter(|job| job.phase == UploadPhase::Failed)
        .map(|job| job.file_name.clone())
        .collect();
    assert_eq!(failed, ["3.jpg"]);
    for number in [0, 1, 2, 4, 5] {
        let uploaded = std::fs::read(server_root.path().join(format!("incoming/{number}.jpg")));
        assert!(photorig_preview::decode_jpeg(&uploaded.unwrap(), None).is_ok());
    }
    let marks: Vec<Option<UploadMark>> = (0..6)
        .map(|index| app.state().uploads.marks.mark_of(&photo_path(&app, index)))
        .collect();
    assert_eq!(
        marks,
        [
            Some(UploadMark::Sent),
            Some(UploadMark::Sent),
            Some(UploadMark::Sent),
            Some(UploadMark::Failed),
            Some(UploadMark::Sent),
            Some(UploadMark::Sent),
        ]
    );
    assert_eq!(app.state().uploads.staged_file_count(), 0);
}

#[test]
fn canceling_a_retry_that_is_still_preparing_stops_the_waiting_upload_too() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
    ]);
    let mut app = open(&folder);
    let logs = tempfile::tempdir().unwrap();
    let options = SendOptions {
        upload_log_folder: Some(logs.path().to_owned()),
        ..SendOptions::default()
    };
    let nobody_listens = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    app.runtime.update(|state, _| {
        state.select_several(vec![0, 1, 2]);
        state.send_selection(
            password_destination(nobody_listens),
            "agency",
            options,
            false,
        );
    });
    // Two send at once, so the third queues behind them.
    let waiting_jobs = |state: &State| {
        (state.uploads.jobs().iter())
            .filter(|job| job.phase == UploadPhase::Waiting)
            .map(|job| job.job)
            .collect::<Vec<_>>()
    };
    app.wait_until("two wait", |state| waiting_jobs(state).len() == 2);
    let canceled = waiting_jobs(app.state())[0];

    app.runtime.update(|state, _| {
        state.uploads.preparations.hold_back_preparation();
        state.retry_upload_job(canceled);
        state.cancel_upload_job(canceled);
    });

    app.wait_until("its place to go to the third", |state| {
        waiting_jobs(state).len() == 2
    });
    let view = app.state().uploads.view_of(canceled).unwrap();
    assert_eq!(view.phase, UploadPhase::Canceled);
    let log = std::fs::read_to_string(logs.path().join("upload-log.txt")).unwrap();
    assert_eq!(log.matches("canceled").count(), 1, "{log}");
}

#[test]
fn a_retry_sends_a_prepared_copy_with_what_the_photo_says_now() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    let address = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let options = SendOptions {
        transmit: Transmit::SavedAsJpeg,
        ..SendOptions::default()
    };
    app.runtime.update(|state, _| {
        state.send_selection(password_destination(address), "agency", options, false);
    });
    let is_waiting =
        |state: &State| (state.uploads.jobs().iter()).any(|job| job.phase == UploadPhase::Waiting);
    app.wait_until("the wait", is_waiting);
    app.press(Key::Text("3".into()));

    let job = app.state().uploads.jobs()[0].job;
    app.runtime.update(|state, _| state.retry_upload_job(job));
    app.wait_until("the wait with the new copy", is_waiting);
    let server_root = tempfile::tempdir().unwrap();
    let _server = super::ftp_server::ScriptedFtpServer::spawn_on(
        address,
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );
    app.wait_until("the send", |state| {
        state.uploads.view_of(job).map(|view| view.phase) == Some(UploadPhase::Succeeded)
    });

    let received = server_root.path().join("incoming/a.jpg");
    let sent = photorig_meta::read_photo_metadata(&received).unwrap();
    assert_eq!(sent.rating, Rating::new(3).unwrap());
}

#[test]
fn a_photo_whose_metadata_cannot_be_read_fails_and_is_sent_by_a_retry_once_it_reads() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );
    let never_opened = app.state().photos.records()[1].path.clone();
    let readable = std::fs::read(&never_opened).unwrap();
    std::fs::write(&never_opened, b"no jpeg at all").unwrap();

    app.runtime.update(|state, _| {
        state.select_several(vec![1]);
        state.send_selection(
            password_destination(server.address),
            "agency",
            SendOptions::default(),
            false,
        );
    });
    app.wait_until("the failure", |state| {
        state.uploads.marks.mark_of(&never_opened) == Some(UploadMark::Failed)
    });

    let diagnostics = app.state().diagnostics_text();
    assert!(
        diagnostics.contains("- Upload failed: b.jpg: "),
        "{diagnostics}"
    );
    app.click("nav-uploads");
    assert!(app.shows_text("failed"));
    let failed = app.state().uploads.jobs()[0].clone();
    assert_eq!(failed.phase, UploadPhase::Failed);
    assert!(failed.failure.unwrap().contains("cannot read the metadata"));

    std::fs::write(&never_opened, &readable).unwrap();
    app.runtime
        .update(|state, _| state.retry_upload_job(failed.job));
    app.wait_until("the retried send", |state| {
        state.uploads.marks.mark_of(&never_opened) == Some(UploadMark::Sent)
    });

    assert!(server_root.path().join("incoming/b.jpg").exists());
    assert_eq!(app.state().uploads.jobs().len(), 1);
}

#[test]
fn a_photo_with_unsaved_metadata_fails_and_a_retry_sends_the_new_value_once_it_is_saved() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior::default(),
    );
    let edited = app.state().photos.records()[0].path.clone();
    let readable = std::fs::read(&edited).unwrap();
    std::fs::write(&edited, b"no jpeg any more").unwrap();
    app.press(Key::Text("3".into()));

    app.runtime.update(|state, _| {
        state.send_selection(
            password_destination(server.address),
            "agency",
            SendOptions::default(),
            false,
        );
    });
    app.wait_until("the failure", |state| {
        state.uploads.marks.mark_of(&edited) == Some(UploadMark::Failed)
    });

    let failed = app.state().uploads.jobs()[0].clone();
    assert!(failed.failure.unwrap().contains("is not saved"));
    assert!(!server_root.path().join("incoming/a.jpg").exists());

    std::fs::write(&edited, &readable).unwrap();
    app.runtime
        .update(|state, _| state.retry_upload_job(failed.job));
    app.wait_until("the retried send", |state| {
        state.uploads.marks.mark_of(&edited) == Some(UploadMark::Sent)
    });

    let received = server_root.path().join("incoming/a.jpg");
    let sent = photorig_meta::read_photo_metadata(&received).unwrap();
    assert_eq!(sent.rating, Rating::new(3).unwrap());
}

#[test]
fn retrying_a_failed_send_does_not_send_a_photo_whose_later_edit_is_not_saved() {
    let folder = two_photo_library();
    let mut app = open(&folder);
    app.wait_for_the_current_fields();
    let server_root = tempfile::tempdir().unwrap();
    let server = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior {
            refuse_login: true,
            ..super::ftp_server::ServerBehavior::default()
        },
    );
    app.runtime.update(|state, _| {
        state.send_selection(
            password_destination(server.address),
            "agency",
            SendOptions::default(),
            false,
        );
    });
    let edited = app.state().photos.records()[0].path.clone();
    app.wait_until("the refused send", |state| {
        state.uploads.marks.mark_of(&edited) == Some(UploadMark::Failed)
    });
    let refused = app.state().uploads.jobs()[0].job;
    std::fs::write(&edited, b"no jpeg any more").unwrap();
    app.press(Key::Text("3".into()));

    app.runtime
        .update(|state, _| state.retry_upload_job(refused));

    app.wait_until("the retry to be refused here", |state| {
        let failure = state.uploads.jobs()[0].failure.as_deref();
        failure.is_some_and(|reason| reason.contains("is not saved"))
    });
}

fn enqueue_untouched(app: &mut Harness, name: &str, address: std::net::SocketAddr) -> JobId {
    let mut enqueued = None;
    app.runtime.update(|state, _| {
        let photo = (state.photos.records().iter())
            .find(|record| record.path.ends_with(name))
            .unwrap()
            .path
            .clone();
        enqueued = Some(state.uploads.enqueue(QueuedUpload::an_untouched_file(
            photo.clone(),
            UploadJob {
                local_path: photo,
                destination: password_destination(address),
                remote_file_name: Some(name.into()),
                if_exists: Default::default(),
            },
            name,
            "agency",
        )));
    });
    app.settle();
    enqueued.unwrap()
}

fn wait_for_phase(app: &mut Harness, job: JobId, phase: UploadPhase) {
    app.wait_until("the job reaches its phase", move |state| {
        state.uploads.view_of(job).map(|view| view.phase) == Some(phase)
    });
}

#[test]
fn retry_all_starts_the_failed_jobs_oldest_first_and_leaves_canceled_and_waiting_ones() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
        ("c.jpg", "NIKON Z 6", "2026:12:01 10:00:02"),
        ("d.jpg", "NIKON Z 6", "2026:12:01 10:00:03"),
        ("e.jpg", "NIKON Z 6", "2026:12:01 10:00:04"),
    ]);
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    let refusing = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior {
            refuse_login: true,
            ..super::ftp_server::ServerBehavior::default()
        },
    );
    let nobody = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    app.click("nav-uploads");
    let first = enqueue_untouched(&mut app, "a.jpg", refusing.address);
    wait_for_phase(&mut app, first, UploadPhase::Failed);
    assert!(!app.shows("panel-retry-all"));

    let second = enqueue_untouched(&mut app, "b.jpg", refusing.address);
    let third = enqueue_untouched(&mut app, "c.jpg", refusing.address);
    let waiting = enqueue_untouched(&mut app, "d.jpg", nobody);
    let canceled = enqueue_untouched(&mut app, "e.jpg", nobody);
    app.runtime
        .update(|state, _| state.cancel_upload_job(canceled));
    wait_for_phase(&mut app, second, UploadPhase::Failed);
    wait_for_phase(&mut app, third, UploadPhase::Failed);
    wait_for_phase(&mut app, waiting, UploadPhase::Waiting);
    wait_for_phase(&mut app, canceled, UploadPhase::Canceled);
    app.runtime
        .update(|state, _| state.uploads.preparations.hold_back_preparation());
    app.settle();

    app.click("panel-retry-all");

    let started: Vec<JobId> = (app
        .state()
        .uploads
        .preparations
        .take_held_back_work()
        .iter())
    .map(|work| match work {
        PrepareWork::PrepareFile(file) => file.request.job,
        PrepareWork::PlanPhoto(plan) => plan.placeholder,
    })
    .collect();
    assert_eq!(started, [first, second, third]);
    let phase_of = |job| app.state().uploads.view_of(job).unwrap().phase;
    assert_eq!(phase_of(waiting), UploadPhase::Waiting);
    assert_eq!(phase_of(canceled), UploadPhase::Canceled);
}

#[test]
fn retry_all_does_not_redirect_a_half_sent_photo_to_the_server_its_destination_now_names() {
    let folder = photo_folder(&[
        ("a.jpg", "NIKON Z 6", "2026:12:01 10:00:00"),
        ("b.jpg", "NIKON Z 6", "2026:12:01 10:00:01"),
    ]);
    let mut app = open(&folder);
    let server_root = tempfile::tempdir().unwrap();
    let refusing = super::ftp_server::ScriptedFtpServer::spawn(
        server_root.path(),
        super::ftp_server::ServerBehavior {
            refuse_login: true,
            ..super::ftp_server::ServerBehavior::default()
        },
    );
    app.click("nav-uploads");
    let half_sent = enqueue_untouched(&mut app, "a.jpg", refusing.address);
    let unsent = enqueue_untouched(&mut app, "b.jpg", refusing.address);
    wait_for_phase(&mut app, half_sent, UploadPhase::Failed);
    wait_for_phase(&mut app, unsent, UploadPhase::Failed);
    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Progress {
            job: half_sent,
            bytes_sent: 1,
            bytes_total: 2,
        },
    );
    deliver_upload_event(
        &mut app,
        photorig_transfer::UploadEvent::Failed {
            job: half_sent,
            file_name: "a.jpg".into(),
            reason: "the connection to 127.0.0.1 was dropped".into(),
            trust_problem: None,
        },
    );
    app.runtime.update(|state, _| {
        state.uploads_ui.stage_presets(vec![DestinationPreset {
            id: "agency-id".into(),
            name: "agency".into(),
            protocol: Protocol::Ftp,
            host: "elsewhere.invalid".into(),
            port: None,
            user: "photographer".into(),
            remote_directory: String::new(),
            passive_mode: true,
            auth: AuthMethod::Password,
            pinned_certificate: None,
            auto_send_tagged: false,
            include_xmp_sidecar: false,
            default_destination: false,
        }]);
        state.uploads.preparations.hold_back_preparation();
    });
    app.settle();

    app.click("panel-retry-all");

    let started: Vec<(JobId, String)> = (app
        .state()
        .uploads
        .preparations
        .take_held_back_work()
        .iter())
    .map(|work| match work {
        PrepareWork::PrepareFile(file) => (
            file.request.job,
            file.request.target.destination.host.clone(),
        ),
        PrepareWork::PlanPhoto(plan) => {
            (plan.placeholder, plan.photo.target.destination.host.clone())
        }
    })
    .collect();
    assert_eq!(started, [(unsent, "elsewhere.invalid".to_owned())]);
    let toast = app.state().notices.toast().expect("a failure notice");
    assert_eq!(toast.message, "Upload failed");
    assert_eq!(
        toast.detail.as_deref(),
        Some("a.jpg: agency now points at another server; send the photo again")
    );
}
