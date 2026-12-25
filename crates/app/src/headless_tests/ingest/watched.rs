use photorig_ingest::WatchPace;

use super::*;
use crate::headless_tests::code_viewer::load_code_files;
use crate::headless_tests::unplugged_folders::rename_once_released;

const UNHURRIED_ENOUGH_FOR_A_TEST: WatchPace = WatchPace {
    poll_every: Duration::from_millis(5),
    steady_for: Duration::ZERO,
    incomplete_after: Duration::ZERO,
};

fn app_with_a_watched_folder(folder: PathBuf, destination: PathBuf) -> Harness {
    watch_folder_in(synthetic(5), folder, destination)
}

fn watch_folder_in(mut app: Harness, folder: PathBuf, destination: PathBuf) -> Harness {
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destination);
        state.ingest.watch_pace_for_tests = Some(UNHURRIED_ENOUGH_FOR_A_TEST);
        state.voice_memos.speaker = Speaker::Silent;
    });
    app.command_key('g');
    add_folder_as_card(&mut app, folder);
    app.click("watch0");
    app
}

fn arrive(card: &Path, name: &str, second: u32) {
    let taken = format!("2026:12:01 14:00:{second:02}");
    let contents = exif_tiff("NIKON D5", &taken, 1);
    std::fs::write(card.join("DCIM/100NCZ_6").join(name), contents).unwrap();
}

fn wait_for_the_row(app: &mut Harness, ingested: &str, problems: Option<&str>) {
    app.wait_until(ingested, |state| {
        let watched = &state.ingest.watched[0].progress;
        state.ingest.is_idle()
            && watched.ingested_text() == ingested
            && watched.problem_text().as_deref() == problems
    });
}

#[test]
fn a_watched_folder_ingests_what_arrives_until_it_is_stopped() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    let mut app = app_with_a_watched_folder(card.clone(), shoot.destination());

    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);
    arrive(&card, "a2.NEF", 2);
    wait_for_the_row(&mut app, "2 ingested", None);

    assert_eq!(app.visible_names(), ["a1.NEF", "a2.NEF"]);
    assert!(app.shows_text("2 ingested") && !app.state().ingest.settings_are_locked());
    std::fs::write(card.join("DCIM/100NCZ_6/a3.NEF"), [0; 64]).unwrap();
    wait_for_the_row(&mut app, "2 ingested", Some("1 incomplete"));
    let watched = app.state().ingest.watched[0].card.id();
    app.click(&format!("card{}-details", watched.0));
    assert!(shown_details(&app).is_some_and(|details| details.ends_with("a3.NEF")));
    app.press(Key::Escape);
    app.command_key('g');
    assert!(app.shows_text("watching") && app.is_disabled("start-ingest"));
    app.press(Key::Escape);
    app.click("stop-watching0");
    assert!(app.state().ingest.watched.is_empty() && !app.shows_text("1 incomplete"));
}

#[test]
fn a_watched_folder_names_by_hot_codes_and_a_video_takes_their_default() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[]);
    let folder = card.join("DCIM/100NCZ_6");
    std::fs::write(folder.join("a1.NEF"), nef_from_camera("6012345")).unwrap();
    let codes = "//==\t{serial}\n//##\tdesk\n//??\tloose\n6012345\tsport";
    let mut app = app_with_a_watched_folder(card, shoot.destination());
    let _codes = load_code_files(&mut app, &[("codes.txt", codes)]);
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "[desk]".into();
        state.ingest.options.rename = true;
        state.ingest.options.file_name_template = "[desk]_{filename:0,2}".into();
    });

    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);
    let clip = [&movie_of(75)[..], &16u32.to_be_bytes(), b"mdat", &[1; 8]].concat();
    std::fs::write(folder.join("a2.MOV"), clip).unwrap();
    wait_for_the_row(&mut app, "2 ingested", None);

    assert!(shoot.destination().join("sport/sport_a1.NEF").is_file());
    assert!(shoot.destination().join("loose/loose_a2.MOV").is_file());
}

#[test]
fn photos_stay_in_the_grid_when_a_watched_folder_comes_back() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    let mut app = app_with_a_watched_folder(card.clone(), shoot.destination());
    app.runtime.update(|state, _| {
        state.ingest.options.folder_template = "{date}".into();
    });
    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);

    let unplugged = card.with_file_name("unplugged");
    rename_once_released(&card, &unplugged);
    wait_for_the_row(&mut app, "waiting · 1 ingested", None);
    arrive(&unplugged, "a2.NEF", 2);
    std::fs::rename(&unplugged, &card).unwrap();
    wait_for_the_row(&mut app, "2 ingested", None);

    assert_eq!(app.visible_names(), ["a1.NEF", "a2.NEF"]);
}

#[test]
fn a_batch_rejected_while_the_ledger_is_away_is_ingested_after_the_next_one() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    let config = tempfile::tempdir().unwrap();
    let ledger = config.path().join("ingest-ledger.sqlite");
    let mut app = watch_folder_in(
        synthetic_with_config(5, config),
        card.clone(),
        shoot.destination(),
    );
    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);

    let kept = ledger.with_extension("kept");
    app.wait_until("the ledger to be closed", |_| {
        std::fs::rename(&ledger, &kept).is_ok()
    });
    std::fs::create_dir(&ledger).unwrap();
    arrive(&card, "a2.NEF", 2);
    wait_for_the_row(&mut app, "1 ingested", Some("1 failed"));
    std::fs::remove_dir(&ledger).unwrap();
    std::fs::rename(&kept, &ledger).unwrap();
    arrive(&card, "a3.NEF", 3);

    wait_for_the_row(&mut app, "3 ingested", None);
}

#[test]
fn a_batch_whose_copy_panics_is_ingested_after_the_next_one() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    let mut app = app_with_a_watched_folder(card.clone(), shoot.destination());
    app.runtime.update(|state, _| {
        state.ingest.writer_wrapper_for_tests = Some(panicking_once_on("a2.NEF"))
    });
    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);

    arrive(&card, "a2.NEF", 2);
    wait_for_the_row(&mut app, "1 ingested", Some("1 failed"));
    arrive(&card, "a3.NEF", 3);

    wait_for_the_row(&mut app, "3 ingested", None);
}

#[test]
fn every_photo_arrives_once_when_the_watched_folder_goes_in_the_middle_of_a_copy() {
    let shoot = Shoot::new();
    // The reader is one photo ahead of the writer, so only the fourth is still to be read.
    let names = ["a1.NEF", "a2.NEF", "a3.NEF", "a4.NEF"];
    let card = shoot.card(
        "Incoming",
        &taken_one_second_apart(&names.map(String::from), 1),
    );
    let gate = Gate::default();
    let mut app = app_with_a_watched_folder(card.clone(), shoot.destination());
    let wrapper = gate.holding_each_photo();
    app.runtime
        .update(|state, _| state.ingest.writer_wrapper_for_tests = Some(wrapper));
    app.click("start-ingest");
    gate.release(&["a1.NEF"]);
    app.wait_until("the first photo to land", |state| {
        names_still_copying(state) == names[1..]
    });

    let unplugged = card.with_file_name("unplugged");
    rename_once_released(&card, &unplugged);
    gate.release_everything();
    app.wait_until("the folder to be missed", |state| {
        let watched = &state.ingest.watched[0].progress;
        state.ingest.is_idle() && watched.is_waiting
    });
    std::fs::rename(&unplugged, &card).unwrap();
    wait_for_the_row(&mut app, "4 ingested", None);

    let mut copies: Vec<_> = std::fs::read_dir(shoot.destination())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    copies.sort();
    assert_eq!(copies, names);
    assert_eq!(app.visible_names(), names);
}

#[test]
fn a_destination_inside_the_watched_folder_is_refused_before_it_is_made() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    let inside = card.join("sorted");
    let mut app = app_with_a_watched_folder(card, inside.clone());

    app.click("start-ingest");

    assert!(app.shows_text("Destination and watched folder overlap"));
    assert!(app.state().ingest.watched.is_empty() && !inside.exists());
}
