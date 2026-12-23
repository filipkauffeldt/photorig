use std::path::{Path, PathBuf};

use photorig_core::MetadataFields;
use photorig_meta::{read_photo_metadata, write_photo_metadata};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use tempfile::TempDir;

use crate::app;
use crate::metadata::Field;
use crate::options::Options;
use crate::state::State;

const SIZE: (f32, f32) = (1440.0, 900.0);
const PHOTOS: [&str; 3] = ["a.NEF", "b.NEF", "c.NEF"];

struct Session {
    folder: TempDir,
    runtime: Runtime<State>,
}

impl Session {
    fn open() -> Self {
        Self::open_with(|_| {})
    }

    fn open_with(prepare: impl FnOnce(&Path)) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for name in PHOTOS {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }
        prepare(folder.path());
        let runtime = start(folder.path());
        Self { folder, runtime }
    }

    fn with_codes(codes: &str) -> Self {
        Self::open_with(|folder| {
            let code_file = folder.join("codes.txt");
            std::fs::write(&code_file, codes).unwrap();
            let settings = format!("code_replacement_files = [{code_file:?}]\n");
            std::fs::write(folder.join("settings.toml"), settings).unwrap();
        })
    }

    fn reopen(mut self) -> Self {
        self.runtime.state.save_before_closing();
        self.runtime = start(self.folder.path());
        self
    }

    fn settle(&mut self) {
        wait_until(
            &mut self.runtime,
            "the current photo to open",
            current_photo_metadata_settled,
        );
    }

    fn press_with(&mut self, key: Key, mods: Mods) {
        self.runtime.key(KeyEvent { key, mods });
        self.settle();
    }

    fn press(&mut self, key: Key) {
        self.press_with(key, Mods::default());
    }

    fn chord(&mut self, character: char) {
        self.press_with(Key::Command(character), primary());
    }

    fn shift_chord(&mut self, character: char) {
        self.press_with(
            Key::Command(character),
            Mods {
                shift: true,
                ..primary()
            },
        );
    }

    fn alt(&mut self, key: Key) {
        self.press_with(
            key,
            Mods {
                alt: true,
                ..Mods::default()
            },
        );
    }

    fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.press(Key::Text(character.to_string()));
        }
    }

    fn paste(&mut self, text: &str) {
        self.runtime.paste(text);
        self.settle();
    }

    fn click(&mut self, key: &str) {
        let (x, y) = self.runtime.find(key).unwrap();
        self.runtime.pointer_down(x, y);
        self.runtime.pointer_up(x, y);
        self.settle();
    }

    fn fields(&self) -> &MetadataFields {
        self.runtime.state.current_fields().unwrap()
    }

    fn caption(&self) -> &str {
        self.fields().description.as_deref().unwrap_or_default()
    }

    fn input(&self, field: Field) -> &str {
        &self.runtime.state.inspector.editor(field).text.text
    }

    fn caret(&self, field: Field) -> usize {
        self.runtime.state.inspector.editor(field).text.focus
    }

    fn has_focus(&self, field: Field) -> bool {
        self.runtime.state.focused_field() == Some(field)
    }

    fn sidecar(&mut self, photo: &str) -> photorig_meta::PhotoMetadata {
        self.runtime.state.metadata.wait_for_saves();
        read_photo_metadata(&self.folder.path().join(photo)).unwrap()
    }
}

fn start(folder: &Path) -> Runtime<State> {
    let options = Options {
        folder: Some(folder.to_owned()),
        keymap: Some(PathBuf::from("no-such-keymap.toml")),
        settings: Some(folder.join("settings.toml")),
        config_directory: Some(folder.join("config")),
        ..Options::default()
    };
    let mut runtime = app::build(&options)
        .unwrap()
        .headless_runtime(SIZE, Env::new(true, 1.0));
    wait_until(&mut runtime, "the folder to finish reading", |state| {
        state.photos.has_read_every_photo()
            && current_photo_metadata_settled(state)
            && state
                .current_photo()
                .is_none_or(|photo| state.photos.has_read_shooting_info_of(photo))
    });
    runtime
}

fn settle_frames(runtime: &mut Runtime<State>) {
    for _ in 0..3 {
        runtime.frame(1.0 / 60.0);
    }
}

fn current_photo_metadata_settled(state: &State) -> bool {
    state.current_photo().is_none()
        || state.current_fields().is_some()
        || state.notices.toast().is_some()
}

fn wait_until(runtime: &mut Runtime<State>, awaited: &str, done: impl Fn(&State) -> bool) {
    for () in crate::headless_tests::attempts_until_given_up() {
        settle_frames(runtime);
        if done(&runtime.state) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    panic!("timed out waiting for {awaited}");
}

fn primary() -> Mods {
    Mods {
        cmd: true,
        ctrl: !cfg!(target_os = "macos"),
        logo: cfg!(target_os = "macos"),
        ..Mods::default()
    }
}

fn captioned(caption: &str) -> MetadataFields {
    MetadataFields {
        description: Some(caption.into()),
        ..MetadataFields::default()
    }
}

fn write_sidecar(folder: &Path, photo: &str, fields: MetadataFields) {
    let metadata = photorig_meta::PhotoMetadata {
        fields,
        ..photorig_meta::PhotoMetadata::default()
    };
    write_photo_metadata(&folder.join(photo), &metadata).unwrap();
}

#[test]
fn a_real_folder_starts_empty() {
    let session = Session::open();

    assert_eq!(session.fields(), &MetadataFields::default());
    assert_eq!(session.input(Field::Description), "");
}

#[test]
fn typing_into_the_caption_edits_the_photo_and_saves_it_on_leaving() {
    let mut session = Session::open();

    session.chord('i');
    session.type_text("Fans arrive");
    session.press(Key::Enter);
    session.type_text("by bus");
    session.press(Key::Escape);

    assert!(!session.has_focus(Field::Description));
    assert_eq!(session.caption(), "Fans arrive\nby bus");
    assert_eq!(
        session.sidecar("a.NEF").fields.description.as_deref(),
        Some("Fans arrive\nby bus")
    );
}

#[test]
fn mod_i_puts_the_caret_after_a_leading_date_and_shows_hidden_panels() {
    let mut session = Session::open_with(|folder| {
        write_sidecar(folder, "a.NEF", captioned("20261201 Fans arrive"));
    });
    session.press(Key::Tab);
    assert!(session.runtime.find("inspector").is_none());

    session.chord('i');
    session.type_text("Away ");

    assert!(session.runtime.find("inspector").is_some());
    assert_eq!(session.caption(), "20261201 Away Fans arrive");
}

#[test]
fn keywords_are_added_once_and_removed_by_backspace_or_their_cross() {
    let mut session = Session::open();

    session.chord('k');
    for keyword in ["derby", "fans", "derby", "bus"] {
        session.type_text(keyword);
        session.press(Key::Enter);
    }
    assert_eq!(session.fields().keywords, ["derby", "fans", "bus"]);
    session.press(Key::Backspace);
    assert_eq!(session.fields().keywords, ["derby", "fans"]);
    session.click("remove-keyword-0");

    assert_eq!(session.fields().keywords, ["fans"]);
    assert!(session.has_focus(Field::Keywords));
}

#[test]
fn leaving_the_keyword_input_adds_what_was_typed() {
    let mut session = Session::open();

    session.chord('k');
    session.type_text("fans");
    session.press(Key::Escape);

    assert_eq!(session.fields().keywords, ["fans"]);
    assert_eq!(session.input(Field::Keywords), "");
    assert_eq!(session.sidecar("a.NEF").fields.keywords, ["fans"]);
}

#[test]
fn plain_keys_type_into_a_field_while_mod_chords_still_act() {
    let mut session = Session::open();

    session.chord('i');
    session.type_text("t3ge ");
    session.press(Key::Tab);
    session.chord('i');
    session.chord('2');

    let record = &session.runtime.state.photos.records()[0];
    assert_eq!(session.caption(), "t3ge ");
    assert!(!record.tagged && record.rating.stars() == 0);
    assert!(record.label.is_some());
    assert!(!session.runtime.state.browsing.is_single_view());
    assert!(session.runtime.find("inspector").is_some());
}

#[test]
fn an_input_method_composition_commits_its_text() {
    let mut session = Session::open();

    session.chord('i');
    session
        .runtime
        .ime(rune::Ime::Preedit("にほ".into(), None, Vec::new()));
    session.settle();
    session.runtime.ime(rune::Ime::Commit("日本".into()));
    session.settle();

    assert_eq!(session.caption(), "日本");
}

#[test]
fn a_typed_code_is_replaced_and_undo_removes_it_as_if_never_typed() {
    let mut session = Session::with_codes("jd\tJane Doe (23)\n");

    session.chord('i');
    session.type_text("with =jd=");
    assert_eq!(session.caption(), "with Jane Doe (23)");
    assert!(session.runtime.find("replaced-description").is_some());

    session.chord('z');
    assert_eq!(session.caption(), "with ");
    assert!(session.runtime.find("replaced-description").is_none());
    session.shift_chord('z');
    assert_eq!(session.caption(), "with Jane Doe (23)");
    session.chord('z');
    session.chord('z');
    assert_eq!(session.caption(), "");
}

fn captioning_with_the_code_jd() -> Session {
    let mut session = Session::with_codes("jd\tJane Doe\n");
    session.chord('i');
    session
}

#[test]
fn a_pasted_code_is_not_replaced_even_after_a_key_that_changed_nothing() {
    let mut session = captioning_with_the_code_jd();

    session.press(Key::Delete);
    session.paste("=jd=");

    assert_eq!(session.caption(), "=jd=");
    assert!(session.runtime.find("replaced-description").is_none());
}

#[test]
fn a_code_committed_by_an_input_method_is_not_replaced() {
    let mut session = captioning_with_the_code_jd();

    session.runtime.ime(rune::Ime::Commit("=jd=".into()));
    session.settle();

    assert_eq!(session.caption(), "=jd=");
}

#[test]
fn undo_and_redo_never_replace_a_code_they_bring_back() {
    let mut session = captioning_with_the_code_jd();
    session.paste("=jd=");
    session.type_text("x");

    session.chord('z');
    assert_eq!(session.caption(), "=jd=");
    session.chord('z');
    assert_eq!(session.caption(), "");
    session.shift_chord('z');

    assert_eq!(session.caption(), "=jd=");
    assert_eq!(session.caret(Field::Description), "=jd=".len());
}

#[test]
fn backspace_leaving_the_caret_after_a_code_replaces_it() {
    let mut session = captioning_with_the_code_jd();
    session.paste("=jd=!");

    session.press(Key::Backspace);

    assert_eq!(session.caption(), "Jane Doe");
}

#[test]
fn delete_leaving_the_caret_inside_a_code_replaces_it() {
    let mut session = captioning_with_the_code_jd();
    session.paste("=j!d=");
    for _ in 0..3 {
        session.press(Key::Left);
    }

    session.press(Key::Delete);

    assert_eq!(session.caption(), "Jane Doe");
}

#[test]
fn text_arriving_as_one_typed_key_replaces_like_typing() {
    let mut session = captioning_with_the_code_jd();

    session.press(Key::Text("=jd=".into()));

    assert_eq!(session.caption(), "Jane Doe");
}

#[test]
fn tab_moves_on_from_the_caption_without_typing_into_it() {
    let mut session = captioning_with_the_code_jd();
    session.type_text("=jd");

    session.press(Key::Tab);

    assert_eq!(session.caption(), "=jd");
    assert!(!session.has_focus(Field::Description));
}

#[test]
fn ctrl_space_expands_variables_and_lists_what_it_cannot_resolve() {
    let mut session = Session::with_codes("jd\tJane Doe\n");

    session.chord('i');
    session.type_text("{filenamebase} =xx=");
    session.press_with(
        Key::Text(" ".into()),
        Mods {
            ctrl: true,
            ..Mods::default()
        },
    );

    assert_eq!(session.caption(), "a =xx=");
    assert!(session.runtime.find("unresolved-description").is_some());
}

#[test]
fn leaving_the_caption_expands_what_instant_replacement_left() {
    let mut session = Session::with_codes("jd\tJane Doe\n");

    session.chord('i');
    session.type_text("{filenamebase}");
    session.press(Key::Escape);

    assert_eq!(session.caption(), "a");
}

#[test]
fn undo_outside_a_field_restores_the_photo_field_by_field() {
    let mut session = Session::open();
    session.chord('i');
    session.type_text("first");
    session.press(Key::Escape);
    session.chord('k');
    session.type_text("fans");
    session.press(Key::Escape);

    session.chord('z');
    assert!(session.fields().keywords.is_empty());
    assert_eq!(session.caption(), "first");
    session.chord('z');
    assert_eq!(session.caption(), "");
    session.shift_chord('z');

    assert_eq!(session.caption(), "first");
    assert_eq!(session.input(Field::Description), "first");
}

#[test]
fn pasting_then_undoing_restores_the_photo_exactly() {
    let original = MetadataFields {
        description: Some("keep me".into()),
        keywords: vec!["old".into()],
        city: Some("Bonn".into()),
        urgency: Some(2),
        ..MetadataFields::default()
    };
    let mut session = Session::open_with(|folder| {
        write_sidecar(folder, "a.NEF", captioned("source"));
        write_sidecar(folder, "b.NEF", original.clone());
    });

    session.shift_chord('c');
    session.press(Key::Right);
    session.shift_chord('v');
    assert_eq!(session.fields(), &captioned("source"));
    assert!(session.runtime.find("toast").is_some());
    session.chord('z');

    assert_eq!(session.fields(), &original);
    assert_eq!(session.sidecar("b.NEF").fields, original);
}

#[test]
fn copying_from_the_field_being_typed_in_leaves_blur_expansion_in_place() {
    let mut session = Session::open();

    session.chord('i');
    session.type_text("{filenamebase}");
    session.shift_chord('c');
    session.press(Key::Escape);

    assert_eq!(session.caption(), "a");
}

#[test]
fn same_as_previous_fills_from_the_photo_before_and_the_toast_undoes_it() {
    let mut session = Session::open_with(|folder| {
        write_sidecar(folder, "a.NEF", captioned("sequence"));
    });
    session.press(Key::Right);

    session.press_with(
        Key::Command('v'),
        Mods {
            alt: true,
            ..primary()
        },
    );
    assert_eq!(session.caption(), "sequence");
    let (x, y) = session.runtime.find("toast/actions/#0").unwrap();
    session.runtime.pointer_down(x, y);
    session.runtime.pointer_up(x, y);
    session.settle();

    assert_eq!(session.caption(), "");
}

#[test]
fn alt_right_saves_the_caption_and_focuses_it_on_the_next_photo() {
    let mut session = Session::open_with(|folder| {
        write_sidecar(folder, "b.NEF", captioned("20261201 second"));
    });

    session.chord('i');
    session.type_text("first photo");
    session.alt(Key::Right);

    assert_eq!(session.runtime.state.browsing.cursor(), 1);
    assert!(session.has_focus(Field::Description));
    assert_eq!(session.caret(Field::Description), 9);
    assert_eq!(
        session.sidecar("a.NEF").fields.description.as_deref(),
        Some("first photo")
    );
    session.alt(Key::Left);
    assert_eq!(session.caption(), "first photo");
    assert!(session.has_focus(Field::Description));
}

#[test]
fn alt_right_adds_the_typed_keyword_and_stays_in_the_keyword_input() {
    let mut session = Session::open();

    session.chord('k');
    session.type_text("fans");
    session.alt(Key::Right);
    session.type_text("bus");
    session.alt(Key::Right);

    assert!(session.has_focus(Field::Keywords));
    assert_eq!(session.sidecar("a.NEF").fields.keywords, ["fans"]);
    assert_eq!(session.sidecar("b.NEF").fields.keywords, ["bus"]);
}

#[test]
fn clicking_another_photo_saves_the_caption_to_the_photo_it_was_typed_on() {
    let mut session = Session::open();

    session.chord('i');
    session.type_text("typed on a");
    session.click("c1");

    assert_eq!(session.runtime.state.browsing.cursor(), 1);
    assert_eq!(session.caption(), "");
    assert_eq!(
        session.sidecar("a.NEF").fields.description.as_deref(),
        Some("typed on a")
    );
}

#[test]
fn tags_ratings_and_labels_are_saved_and_come_back() {
    let mut session = Session::open();
    session.type_text("t4");
    session.chord('1');
    assert!(session.sidecar("a.NEF").tagged);

    let session = session.reopen();

    let record = &session.runtime.state.photos.records()[0];
    assert!(record.tagged && record.rating.stars() == 4 && record.label.is_some());
}

#[test]
fn closing_the_app_saves_the_field_still_being_typed_in() {
    let mut session = Session::open();
    session.chord('i');
    session.type_text("unsaved");

    let session = session.reopen();

    assert_eq!(session.caption(), "unsaved");
}

#[test]
fn an_unreadable_sidecar_is_never_overwritten() {
    let mut session = Session::open_with(|folder| {
        std::fs::write(folder.join("a.xmp"), b"<x:xmpmeta").unwrap();
    });

    session.chord('i');
    session.type_text("t");
    session.runtime.state.metadata.wait_for_saves();

    assert_eq!(
        std::fs::read(session.folder.path().join("a.xmp")).unwrap(),
        b"<x:xmpmeta"
    );
}

#[test]
fn an_opened_group_is_remembered() {
    let mut session = Session::open();
    assert!(session.runtime.find("field-city").is_none());

    session.click("group-Location");
    let session = session.reopen();

    assert!(session.runtime.find("field-city").is_some());
}

#[test]
fn several_selected_photos_show_what_they_share() {
    let mut session = Session::open_with(|folder| {
        write_sidecar(folder, "a.NEF", captioned("one"));
        write_sidecar(folder, "b.NEF", captioned("two"));
    });

    session.runtime.state.select_several(vec![0, 1]);
    session.runtime.invalidate();
    session.settle();
    session.chord('i');

    assert_eq!(session.runtime.state.focused_field(), None);
    assert!(session.runtime.find("field-description").is_some());
}

#[test]
fn saves_the_caption_into_the_sidecar_of_a_sample_nef() {
    let Some(sample) = first_sample_nef() else {
        eprintln!("no sample NEFs; skipping");
        return;
    };
    let mut session = Session::open_with(|folder| {
        std::fs::copy(sample, folder.join("a.NEF")).unwrap();
    });

    session.chord('i');
    session.type_text("Kickoff");
    session.press(Key::Escape);
    session.runtime.state.metadata.wait_for_saves();

    let sidecar = std::fs::read_to_string(session.folder.path().join("a.xmp")).unwrap();
    assert!(sidecar.contains("Kickoff"));
    let first_photo = session.runtime.state.photos.records()[0].id;
    let info = (session.runtime.state.photos.shooting_info_of(first_photo)).unwrap();
    assert!(info.size.is_some() && info.camera.is_some() && info.camera_time.is_some());
    assert!(info.shooting.lens.is_some());
}

fn first_sample_nef() -> Option<PathBuf> {
    let samples = PathBuf::from(std::env::var_os("PHOTORIG_SAMPLES")?);
    std::fs::read_dir(samples)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .find(|path| path.extension().is_some_and(|extension| extension == "NEF"))
}
