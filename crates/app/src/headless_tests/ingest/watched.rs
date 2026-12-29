use super::*;
use crate::headless_tests::code_viewer::load_code_files;
use crate::headless_tests::unplugged_folders::rename_once_released;
use crate::state::IngestPath;

const MATCH_TEMPLATE: &str = "[fields]\nsource = \"Match\"\n";

pub(super) fn app_with_a_watched_folder(folder: PathBuf, destination: PathBuf) -> Harness {
    watch_folder_in(synthetic(5), folder, destination)
}

fn watch_folder_in(mut app: Harness, folder: PathBuf, destination: PathBuf) -> Harness {
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destination);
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

pub(super) fn wait_for_the_row(app: &mut Harness, ingested: &str, problems: Option<&str>) {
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
    wait_for_the_row(&mut app, "Waiting, 1 ingested", None);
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

pub(super) fn close(mut app: Harness) -> TempDir {
    app.runtime.state.save_before_closing();
    app.config
}

pub(super) fn reopen(config: TempDir) -> Harness {
    let mut app = launch_with_config(Options::default(), config);
    app.runtime
        .update(|state, _| state.voice_memos.speaker = Speaker::Silent);
    app
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<String> = entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn a_watched_folder_resumes_with_its_own_order_after_a_restart() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1), ("a2.NEF", 2)]);
    let mut app = app_with_a_watched_folder(card.clone(), shoot.destination());
    app.runtime.update(|state, _| {
        state.ingest.options.rename = true;
        state.ingest.options.file_name_template = "match_{filename}".into();
    });
    app.click("start-ingest");
    wait_for_the_row(&mut app, "2 ingested", None);
    let elsewhere = shoot.root.path().join("elsewhere");
    app.runtime.update(|state, _| {
        state.set_ingest_path(IngestPath::Destination, Some(elsewhere.clone()));
        state.toggle_ingest_rename();
    });

    let config = close(app);
    std::fs::remove_file(shoot.destination().join("match_a1.NEF")).unwrap();
    arrive(&card, "a3.NEF", 3);
    let mut app = reopen(config);
    wait_for_the_row(&mut app, "1 ingested", None);

    let culled_stays_away = ["match_a2.NEF", "match_a3.NEF"];
    assert_eq!(names_in(&shoot.destination()), culled_stays_away);
    assert!(!elsewhere.exists());
    app.command_key('g');
    assert!(app.shows_text("watching"));
}

#[test]
fn a_stopped_watched_folder_does_not_resume() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    let mut app = app_with_a_watched_folder(card, shoot.destination());
    app.click("start-ingest");
    wait_for_the_row(&mut app, "1 ingested", None);
    app.click("stop-watching0");

    let app = reopen(close(app));

    assert!(app.state().ingest.watched.is_empty());
}

fn photos_in(folder: &Path) -> Vec<String> {
    let mut photos = names_in(folder);
    photos.retain(|name| name.ends_with(".NEF"));
    photos
}

fn wait_until_it_waits(app: &mut Harness) {
    app.wait_until("the folder to wait", |state| {
        state.ingest.watched[0].progress.is_waiting
    });
}

#[test]
fn what_is_missing_at_the_start_is_waited_for_and_nothing_is_copied_until_it_returns() {
    for missing in [
        "Incoming",
        "destination",
        "backup",
        "match.toml",
        "codes.txt",
    ] {
        let shoot = Shoot::new();
        let root = shoot.root.path();
        let [destination, backup, template, codes] =
            ["destination", "backup", "match.toml", "codes.txt"].map(|name| root.join(name));
        std::fs::write(&codes, "a\tb").unwrap();
        std::fs::write(&template, MATCH_TEMPLATE).unwrap();
        let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
        let mut app = app_with_a_watched_folder(card.clone(), destination.clone());
        app.runtime.update(|state, _| {
            state.settings.code_replacement_files = vec![codes];
            state.metadata_tools.active_template_file = Some(template);
            state.ingest.options.backup = Some(backup);
        });
        app.click("start-ingest");
        wait_for_the_row(&mut app, "1 ingested", None);
        let config = close(app);
        arrive(&card, "a2.NEF", 2);
        let [present, away] = [missing, "away"].map(|name| root.join(name));
        rename_once_released(&present, &away);

        let mut app = reopen(config);
        wait_until_it_waits(&mut app);
        assert!(app.shows_text(&format!("{missing} unavailable")));
        assert!(!present.exists());
        let destination_now = match missing {
            "destination" => &away,
            _ => &destination,
        };
        assert_eq!(photos_in(destination_now), ["a1.NEF"], "{missing}");
        if missing != "Incoming" {
            assert!(app.shows_text(&format!("{missing} missing")));
        }
        std::fs::rename(&away, &present).unwrap();
        wait_for_the_row(&mut app, "1 ingested", None);

        assert_eq!(photos_in(&destination), ["a1.NEF", "a2.NEF"], "{missing}");
    }
}

// The engine lets go of a reader once it has carried out everything sent before the next one.
fn wait_until_the_engine_has_caught_up(app: &Harness) {
    let state = app.state();
    let (held_by_the_reader, let_go) = std::sync::mpsc::channel::<()>();
    let held_by_the_reader = Mutex::new(held_by_the_reader);
    state.ingest.read_joined_halves_with(|| {
        Arc::new(move |_| {
            let _held = &held_by_the_reader;
            Ok(PhotoMetadata::default())
        })
    });
    (state.ingest).read_joined_halves_with(|| state.metadata.join_reader());
    let outcome = let_go.recv_timeout(LONGEST_HELD);
    assert_eq!(
        outcome,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
    );
}

#[test]
fn a_copy_stops_when_something_it_needs_goes_missing_and_finishes_once_it_returns() {
    let shoot = Shoot::new();
    let names = ["a1.NEF", "a2.NEF", "a3.NEF", "a4.NEF"];
    let card = shoot.card(
        "Incoming",
        &taken_one_second_apart(&names.map(String::from), 1),
    );
    let template = shoot.root.path().join("match.toml");
    std::fs::write(&template, MATCH_TEMPLATE).unwrap();
    let gate = Gate::default();
    let mut app = app_with_a_watched_folder(card, shoot.destination());
    app.runtime.update(|state, _| {
        state.metadata_tools.active_template_file = Some(template.clone());
        state.ingest.writer_wrapper_for_tests = Some(gate.holding_each_photo());
    });
    app.click("start-ingest");
    gate.release(&["a1.NEF"]);
    app.wait_until("the first photo to land", |state| {
        names_still_copying(state) == names[1..]
    });

    let away = template.with_extension("away");
    std::fs::rename(&template, &away).unwrap();
    wait_until_it_waits(&mut app);
    wait_until_the_engine_has_caught_up(&app);
    gate.release_everything();
    app.wait_until("the copy to stop", |state| state.ingest.is_idle());

    assert!(photos_in(&shoot.destination()).len() < names.len());
    std::fs::rename(&away, &template).unwrap();
    wait_for_the_row(&mut app, "4 ingested", None);
    assert_eq!(photos_in(&shoot.destination()), names);
}

#[test]
fn each_watched_folder_resumes_into_its_own_destination() {
    let shoot = Shoot::new();
    let folders = ["first", "second"].map(|name| shoot.card(name, &[]));
    let destinations = ["to first", "to second"].map(|name| shoot.root.path().join(name));
    let mut app = app_with_a_watched_folder(folders[0].clone(), destinations[0].clone());
    app.click("start-ingest");
    app.runtime.update(|state, _| {
        state.ingest.options.destination = Some(destinations[1].clone());
    });
    app.command_key('g');
    add_folder_as_card(&mut app, folders[1].clone());
    app.click("watch1");
    app.click("start-ingest");
    let config = close(app);
    arrive(&folders[0], "a1.NEF", 1);
    arrive(&folders[1], "b1.NEF", 2);

    let mut app = reopen(config);
    app.wait_until("both photos", |state| {
        let ingested = |position: usize| state.ingest.watched[position].progress.ingested_text();
        state.ingest.is_idle() && [0, 1].map(ingested) == ["1 ingested", "1 ingested"]
    });

    assert_eq!(names_in(&destinations[0]), ["a1.NEF"]);
    assert_eq!(names_in(&destinations[1]), ["b1.NEF"]);
}

#[cfg(unix)]
#[test]
fn a_backup_that_links_to_the_destination_is_refused() {
    let shoot = Shoot::new();
    let card = shoot.card("Incoming", &[("a1.NEF", 1)]);
    std::fs::create_dir(shoot.destination()).unwrap();
    let link = shoot.root.path().join("link");
    std::os::unix::fs::symlink(shoot.destination(), &link).unwrap();
    let mut app = app_with_a_watched_folder(card, shoot.destination());
    app.runtime
        .update(|state, _| state.ingest.options.backup = Some(link));

    app.click("start-ingest");

    assert!(app.shows_text("Backup is the destination"));
    assert!(app.state().ingest.watched.is_empty());
}
