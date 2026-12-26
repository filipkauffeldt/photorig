use super::*;
use crate::shooting_info::tests::raw_with_recorded_size_and_previews;

#[test]
fn failed_files_are_not_counted_as_copied() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ingest_refusing(&shoot, &[&card], &["a1.NEF", "a3.NEF"], &gate);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.shows_text("1 copied, 2 failed"));
    assert!(app.shows_text("1 card"));
}

// The test card is on the system drive, so this would ask Windows to eject C:.
#[cfg(not(windows))]
#[test]
fn a_card_whose_template_could_not_be_applied_is_not_ejected() {
    let shoot = Shoot::new();
    let template = shoot.template(LEIPZIG_TEMPLATE);
    let card = shoot.card("NIKON D5", &[]);
    std::fs::write(card.join("DCIM/100NCZ_6/broken.jpg"), b"not a jpeg").unwrap();
    let mut app = synthetic(5);
    let destination = shoot.destination();
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destination);
        state.ingest.options.eject_when_done = true;
        state.metadata_tools.active_template_file = Some(template);
    });
    app.state()
        .ingest
        .inbox
        .post()
        .send(IngestMessage::VolumeAppeared {
            card: Card::open(&card).unwrap(),
            media: Media::Xqd,
        });
    app.wait_until("the card", |state| state.ingest.available.all().len() == 1);

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.state().ingest.ejecting.is_empty());
    assert!(!notice_of(&app).contains("eject"), "{}", notice_of(&app));
    app.click("ingest-summary-details");
    let reason = shown_details(&app).expect("the details are open");
    assert!(
        reason.starts_with("broken.jpg\nmetadata not applied: "),
        "{reason}"
    );
    assert!(app.shows_text("1 copied, 1 without metadata"));
    assert!(app.shows_text("1 card"));
}

#[test]
fn a_cut_off_dng_lands_as_it_was_on_the_card_and_is_said_to_have_no_metadata() {
    let shoot = Shoot::new();
    let template = shoot.template(LEIPZIG_TEMPLATE);
    let card = shoot.card("NIKON D5", &[]);
    let mut cut_off = raw_with_recorded_size_and_previews(1, (600, 400), &[&[0xFF; 64]]);
    cut_off.pop();
    std::fs::write(card.join("DCIM/100NCZ_6/cut.DNG"), &cut_off).unwrap();
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(&shoot, &[&card], &gate);
    app.runtime
        .update(|state, _| state.set_metadata_template(Some(template)));

    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();

    let copy = shoot.destination().join("cut.DNG");
    assert_eq!(std::fs::read(copy).unwrap(), cut_off);
    app.click("ingest-summary-details");
    let reason = shown_details(&app).expect("the details are open");
    assert!(reason.contains("the DNG file is incomplete"), "{reason}");
}

fn ingest_again(app: &mut Harness) {
    wait_until_idle(app);
    app.runtime
        .update(|state, _| state.ingest.dismiss_summary());
    app.settle();
    start_ingest(app);
    wait_until_idle(app);
    app.settle();
}

fn ingested_once(shoot: &Shoot, card: &Path) -> Harness {
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ready_to_ingest(shoot, &[card], &gate);
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.settle();
    app
}

// The test card is on the system drive, so this would ask Windows to eject C:.
#[cfg(not(windows))]
#[test]
fn a_card_with_a_culled_photo_left_uncopied_is_not_ejected() {
    let shoot = Shoot::new();
    let gate = Gate::default();
    gate.release_everything();
    let (mut app, _) = mounted_card_ready_to_ingest(&shoot, &gate);
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    std::fs::remove_file(shoot.destination().join("a1.NEF")).unwrap();
    app.runtime.update(|state, _| {
        state.ingest.options.copy_missing = false;
        state.ingest.options.eject_when_done = true;
    });

    ingest_again(&mut app);

    assert!(app.shows_text("1 missing"));
    assert!(app.shows_text("1 card"));
    assert!(app.state().ingest.ejecting.is_empty());
    assert!(!notice_of(&app).contains("eject"), "{}", notice_of(&app));
}

// The test card is on the system drive, so this would ask Windows to eject C:.
#[cfg(not(windows))]
#[test]
fn a_card_whose_files_are_all_there_already_is_ejected() {
    let shoot = Shoot::new();
    let gate = Gate::default();
    gate.release_everything();
    let (mut app, _) = mounted_card_ready_to_ingest(&shoot, &gate);
    start_ingest(&mut app);
    wait_until_idle(&mut app);
    app.runtime
        .update(|state, _| state.ingest.options.eject_when_done = true);

    ingest_again(&mut app);

    assert!(app.shows_text("1 already there"));
    assert!(app.shows_text("1 card"));
    app.wait_until("the eject attempt", |state| {
        state
            .notices
            .toast()
            .as_ref()
            .is_some_and(|toast| toast.message == "Cannot eject NIKON D5")
    });
}

#[test]
fn copying_missing_files_cannot_be_chosen_while_ingested_files_are_copied_anyway() {
    let mut app = synthetic(5);
    app.command_key('g');
    app.click("copy-missing");
    assert!(!app.state().ingest.options.copy_missing);
    assert!(!app.saved_state().ingest_options.copy_missing);
    app.click("copy-missing");

    app.click("skip-ingested");
    app.click("copy-missing");

    assert!(app.state().ingest.options.copy_missing);
}

#[test]
fn a_restored_raw_and_the_jpeg_left_behind_show_as_one_photo() {
    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1), ("a1.jpg", 1)]);
    let mut app = ingested_once(&shoot, &card);
    let landed = shoot.destination();
    app.runtime
        .update(|state, transaction| state.open_folder(&card, transaction));
    app.settle();
    std::fs::remove_file(landed.join("a1.NEF")).unwrap();
    app.runtime
        .update(|state, transaction| state.open_folder(&landed, transaction));
    app.wait_until("the jpeg alone", |state| names_listed(state) == ["a1.jpg"]);

    ingest_again(&mut app);

    app.wait_until("the pair", |state| names_listed(state) == ["a1.NEF"]);
}

fn names_listed(state: &State) -> Vec<String> {
    state
        .browsing
        .order()
        .grid()
        .iter()
        .map(|&index| state.photos.image_name(index))
        .collect()
}

#[cfg(unix)]
#[test]
fn the_sheet_says_when_the_destination_cannot_be_checked() {
    use std::os::unix::fs::PermissionsExt;

    let shoot = Shoot::new();
    let card = shoot.card("A", &[("a1.NEF", 1)]);
    let mut app = ingested_once(&shoot, &card);
    let locked = shoot.destination();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read_dir(&locked).is_ok() {
        return;
    }

    app.command_key('g');
    app.click("refresh-cards");
    app.wait_until("the card to be checked again", |state| {
        state.ingest.sheet_problem(None, &[]).is_some()
    });
    app.settle();

    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(app.shows_text("Cannot check ingested files"));
}
