use super::*;

#[test]
fn failed_files_are_not_counted_as_copied() {
    let shoot = Shoot::new();
    let card = shoot.card("NIKON D5", &[("a1.NEF", 1), ("a2.NEF", 2), ("a3.NEF", 3)]);
    let gate = Gate::default();
    gate.release_everything();
    let mut app = ingest_refusing(&shoot, &[&card], &["a1.NEF", "a3.NEF"], &gate);
    wait_until_idle(&mut app);
    app.settle();

    assert!(app.shows_text("1 card · 1 copied · 2 failed"));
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
        state.settings.ingest.destination = Some(destination);
        state.settings.ingest.eject_when_done = true;
        state.settings.metadata_template = Some(template);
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
    assert!(app.shows_text("1 card · 1 copied · 1 without metadata"));
}
