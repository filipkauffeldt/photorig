use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rune::{FileDialogKind, FileDialogOptions};

use super::*;
use crate::folder_dialog::{FolderChoice, FolderDialogBackend, FolderDialogError};
use crate::state::{canonical, folders_with_photos_below};

const PARENT: &str = "20261129 Degerfors";
const SHOOT: [&str; 4] = [
    "20261129 Degerfors/a.jpg",
    "20261129 Degerfors/Export/b.jpg",
    "20261129 Degerfors/Export/web/c.jpg",
    "20261129 Degerfors/edits/selects/d.jpg",
];
const SHOOT_WITHOUT_PHOTOS: [&str; 3] = [
    "20261129 Degerfors/notes/readme.txt",
    "20261129 Degerfors/.hidden/e.jpg",
    "20261129 Degerfors/edits/list.txt",
];

struct Tree {
    root: TempDir,
}

impl Tree {
    fn holding<Name: AsRef<str>>(files: &[Name]) -> Self {
        let root = tempfile::tempdir().unwrap();
        let photo = jpeg_taken_with("NIKON Z 6", "2026:11:29 10:00:00", 1);
        for file in files {
            let path = root.path().join(file.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, &photo).unwrap();
        }
        Self { root }
    }

    fn shoot() -> Self {
        let files: Vec<&str> = SHOOT.into_iter().chain(SHOOT_WITHOUT_PHOTOS).collect();
        Self::holding(&files)
    }

    fn with_subfolders(subfolder_count: usize) -> Self {
        let files: Vec<String> = (0..subfolder_count)
            .map(|number| format!("{PARENT}/Heat {number:02}/a.jpg"))
            .collect();
        Self::holding(&files)
    }

    fn path(&self, folder: &str) -> PathBuf {
        canonical(&self.root.path().join(folder))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Cancelling {
    StopsTheWalk,
    ComesTooLateForTheWalk,
}

fn next_end(ends: &Receiver<ScanEnd>) -> ScanEnd {
    ends.recv_timeout(Duration::from_secs(5))
        .expect("the scan thread ends")
}

#[derive(Debug, PartialEq)]
enum ScanEnd {
    RanToTheEnd,
    StoppedEarly,
}

fn empty_library() -> Harness {
    launch(Options::default())
}

impl Harness {
    pub(super) fn answer_folder_dialog(
        &mut self,
        chosen: Option<&Path>,
        includes_subfolders: bool,
    ) {
        let choice = chosen.map(|folder| FolderChoice {
            folder: folder.to_owned(),
            includes_subfolders,
        });
        assert!(
            self.state().folder_opening.answer_as_scripted(Ok(choice)),
            "no folder dialog is open"
        );
        self.settle();
    }

    pub(super) fn fail_folder_dialog(&mut self) {
        let failure = Err(FolderDialogError::ScriptedFailure);
        assert!(
            self.state().folder_opening.answer_as_scripted(failure),
            "no folder dialog is open"
        );
        self.settle();
    }

    fn has_folder_dialog(&self) -> bool {
        self.state().folder_opening.is_awaiting_the_dialog()
    }

    fn open_tree(&mut self, folder: &Path, expected_rows: usize) {
        self.command_key('o');
        self.answer_folder_dialog(Some(folder), true);
        self.wait_until("the subfolders", |state| {
            state.recent_folders.len() == expected_rows
        });
    }

    fn listed(&self) -> Vec<(String, usize)> {
        self.state()
            .recent_folders
            .iter()
            .map(|row| {
                let label = format!("{} {}", row.dim_label_prefix(), row.name);
                (label.trim_start().to_owned(), row.depth())
            })
            .collect()
    }

    fn wait_a_moment(&mut self) {
        for _ in 0..50 {
            self.settle();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn rune_dialog(&self) -> Option<FileDialogKind> {
        self.runtime.file_dialog().map(|(kind, _)| kind)
    }

    fn answer_rune_dialog(&mut self, chosen: Option<&Path>) {
        self.runtime
            .resolve_file_dialog(chosen.map(Path::to_owned))
            .unwrap();
        self.settle();
    }

    fn scan_behind(&mut self, gate: &Arc<Mutex<()>>) -> Receiver<ScanEnd> {
        self.scan_behind_a_gate(gate, Cancelling::StopsTheWalk)
    }

    fn scan_behind_a_gate(
        &mut self,
        gate: &Arc<Mutex<()>>,
        cancelling: Cancelling,
    ) -> Receiver<ScanEnd> {
        let gate = gate.clone();
        let (ended, ends) = mpsc::channel();
        self.runtime.update(move |state, _| {
            state
                .folder_opening
                .find_subfolders_with(move |parent, cancellation| {
                    drop(gate.lock());
                    let found = folders_with_photos_below(parent, || {
                        cancelling == Cancelling::StopsTheWalk && cancellation.is_cancelled()
                    });
                    let end = match found {
                        Some(_) => ScanEnd::RanToTheEnd,
                        None => ScanEnd::StoppedEarly,
                    };
                    ended.send(end).ok();
                    found
                });
        });
        ends
    }

    fn open_with_subfolders(&mut self, folder: &Path) {
        self.command_key('o');
        self.answer_folder_dialog(Some(folder), true);
    }

    fn wait_for_the_scan_of(&mut self, parent: &Path) {
        self.wait_until("the scan", |state| !state.is_scanning_subfolders_of(parent));
    }

    fn rects_within_the_row(&self, row: &str, label: &str) -> [[f32; 4]; 4] {
        let whole = rect_of(self, row);
        let label = self
            .runtime
            .elements()
            .into_iter()
            .filter(|element| element.text.as_deref() == Some(label))
            .map(|element| element.rect)
            .find(|[_, top, ..]| (whole[1]..whole[1] + whole[3]).contains(top))
            .unwrap_or_else(|| panic!("no label {label:?} in {row:?}"));
        let within_the_row = |[x, y, width, height]: [f32; 4]| [x, y - whole[1], width, height];
        [
            whole,
            label,
            rect_of(self, "folder0-count"),
            rect_of(self, "close-folder0"),
        ]
        .map(within_the_row)
    }

    fn toast_message(&self) -> Option<String> {
        self.state()
            .toast
            .as_ref()
            .map(|toast| toast.message.clone())
    }
}

fn rows(expected: &[(&str, usize)]) -> Vec<(String, usize)> {
    expected
        .iter()
        .map(|(label, depth)| ((*label).to_owned(), *depth))
        .collect()
}

fn shoot_rows() -> Vec<(String, usize)> {
    rows(&[
        (PARENT, 0),
        ("edits / selects", 1),
        ("Export", 1),
        ("web", 2),
    ])
}

#[test]
fn with_the_box_ticked_every_subfolder_with_photos_is_listed_under_the_chosen_folder() {
    let tree = Tree::shoot();
    let mut app = empty_library();

    app.open_tree(&tree.path(PARENT), 4);

    assert_eq!(app.listed(), shoot_rows());
    assert_eq!(app.state().folder.path, Some(tree.path(PARENT)));
    assert_eq!(app.visible_names(), ["a.jpg"]);
    assert!(app.shows("folder-guide1") && app.shows("folder-guide3"));
    assert!(app.saved_settings().contains("selects"));
    assert_eq!(app.toast_message(), None);
}

#[test]
fn with_the_box_unticked_only_the_chosen_folder_is_listed() {
    let tree = Tree::shoot();
    let mut app = empty_library();

    app.command_key('o');
    app.answer_folder_dialog(Some(&tree.path(PARENT)), false);
    app.wait_a_moment();

    assert_eq!(app.listed(), rows(&[(PARENT, 0)]));
    assert_eq!(app.visible_names(), ["a.jpg"]);
}

#[test]
fn a_chosen_folder_without_photos_opens_empty_with_its_subfolders_under_it() {
    let tree = Tree::holding(&["match/cards/one/a.jpg"]);
    let mut app = empty_library();

    app.open_tree(&tree.path("match"), 2);

    assert_eq!(app.listed(), rows(&[("match", 0), ("cards / one", 1)]));
    assert_eq!(app.state().image_count(), 0);
}

#[test]
fn the_tree_is_listed_above_the_folders_that_were_already_there() {
    let tree = Tree::shoot();
    let older = Tree::holding(&["Older/a.jpg"]);
    let mut app = empty_library();
    app.command_key('o');
    app.answer_folder_dialog(Some(&older.path("Older")), false);

    app.open_tree(&tree.path(PARENT), 5);

    let mut expected = shoot_rows();
    expected.extend(rows(&[("Older", 0)]));
    assert_eq!(app.listed(), expected);
}

#[test]
fn a_subfolder_that_was_already_open_is_listed_once_among_its_siblings() {
    let tree = Tree::shoot();
    let mut app = empty_library();
    app.command_key('o');
    app.answer_folder_dialog(Some(&tree.path("20261129 Degerfors/Export")), false);

    app.open_tree(&tree.path(PARENT), 4);

    assert_eq!(app.listed(), shoot_rows());
}

#[test]
fn opening_the_same_tree_again_changes_nothing() {
    let tree = Tree::shoot();
    let mut app = empty_library();
    app.open_tree(&tree.path(PARENT), 4);

    app.command_key('o');
    app.answer_folder_dialog(Some(&tree.path(PARENT)), true);
    app.wait_a_moment();

    assert_eq!(app.listed(), shoot_rows());
}

#[test]
fn a_tree_with_many_subfolders_lists_them_all_and_keeps_them() {
    let tree = Tree::with_subfolders(30);
    let other = Tree::holding(&["Other/a.jpg"]);
    let mut app = empty_library();

    app.open_tree(&tree.path(PARENT), 31);
    app.command_key('o');
    app.answer_folder_dialog(Some(&other.path("Other")), false);

    let listed = app.listed();
    assert_eq!(listed.len(), 32);
    assert_eq!(listed[0], ("Other".to_owned(), 0));
    assert_eq!(listed[1], (PARENT.to_owned(), 0));
    assert_eq!(listed[2], ("Heat 00".to_owned(), 1));
}

#[test]
fn a_long_list_of_folders_scrolls_and_leaves_settings_on_screen() {
    let tree = Tree::with_subfolders(60);
    let mut app = empty_library();
    let settings_row = rect_of(&app, "nav-settings");

    app.open_tree(&tree.path(PARENT), 61);

    assert_eq!(rect_of(&app, "nav-settings"), settings_row);
    let [_, list_top, _, list_height] = rect_of(&app, "folder-list");
    assert!(list_top + list_height <= settings_row[1]);
    let (x, y) = app.position("folder2");
    let [_, before, ..] = rect_of(&app, "folder2");
    app.runtime.pointer_move(x, y);
    app.runtime.wheel(x, y, -200.0);
    app.settle();
    let [_, after, ..] = rect_of(&app, "folder2");
    assert_ne!(before, after);
}

#[test]
fn the_folder_switcher_offers_only_the_eight_most_recent_of_many_folders() {
    let tree = Tree::with_subfolders(12);
    let mut app = empty_library();
    app.open_tree(&tree.path(PARENT), 13);

    app.runtime.update(|state, transaction| {
        state.open_folder_switcher(crate::state::SwitcherStep::Forward, transaction);
    });
    app.settle();

    assert!(app.shows("switch-folder7") && !app.shows("switch-folder8"));
}

#[test]
fn every_way_of_opening_a_folder_asks_with_the_same_dialog() {
    let tree = Tree::shoot();
    let ways: [fn(&mut Harness); 3] = [
        |app| app.click("open-folder"),
        |app| app.command_key('o'),
        |app| app.click("open-folder-empty"),
    ];
    for open_the_dialog in ways {
        let mut app = empty_library();

        open_the_dialog(&mut app);
        assert!(app.has_folder_dialog());
        assert_eq!(app.rune_dialog(), None);
        app.answer_folder_dialog(Some(&tree.path(PARENT)), true);

        app.wait_until("the subfolders", |state| state.recent_folders.len() == 4);
    }
}

#[test]
fn asking_again_while_the_dialog_is_open_shows_no_second_one() {
    let tree = Tree::shoot();
    let mut app = empty_library();

    app.command_key('o');
    app.command_key('o');
    app.answer_folder_dialog(Some(&tree.path(PARENT)), false);

    assert!(!app.has_folder_dialog());
    assert_eq!(app.toast_message(), None);
}

#[test]
fn cancelling_changes_nothing_and_the_dialog_can_be_opened_again() {
    let mut app = empty_library();

    app.command_key('o');
    app.answer_folder_dialog(None, true);

    assert!(app.state().library_is_empty());
    assert!(!app.has_folder_dialog());
    assert_eq!(app.rune_dialog(), None);
    app.command_key('o');
    assert!(app.has_folder_dialog());
}

#[test]
fn when_the_dialog_fails_runes_folder_dialog_opens_the_folder_without_subfolders() {
    let tree = Tree::shoot();
    let mut app = empty_library();
    app.command_key('o');

    app.fail_folder_dialog();
    assert_eq!(app.rune_dialog(), Some(FileDialogKind::Folder));
    assert_eq!(app.toast_message(), None);
    app.answer_rune_dialog(Some(&tree.path(PARENT)));
    app.wait_a_moment();

    assert_eq!(app.listed(), rows(&[(PARENT, 0)]));
    assert_eq!(app.toast_message(), None);
}

#[test]
fn cancelling_the_fallback_dialog_shows_no_error() {
    let mut app = empty_library();
    app.command_key('o');
    app.fail_folder_dialog();

    app.answer_rune_dialog(None);

    assert!(app.state().library_is_empty());
    assert_eq!(app.toast_message(), None);
}

#[test]
fn the_failure_is_shown_only_when_the_fallback_fails_too() {
    let mut app = empty_library();
    app.command_key('o');
    app.runtime.update(|_, transaction| {
        let options = FileDialogOptions::default();
        transaction.open_folder(options, |_: &mut State, _, _| {});
    });
    app.settle();

    app.fail_folder_dialog();

    assert_eq!(app.toast_message(), Some("Folder dialog failed".to_owned()));
    let detail = app.state().toast.as_ref().unwrap().detail.clone().unwrap();
    assert!(detail.contains("already open"), "{detail}");
    assert!(detail.contains("scripted failure"), "{detail}");
}

#[test]
fn without_a_native_window_runes_folder_dialog_is_asked_straight_away() {
    let tree = Tree::shoot();
    let mut app = launch(Options {
        folder_dialog: FolderDialogBackend::Native,
        ..Options::default()
    });

    app.command_key('o');
    assert_eq!(app.rune_dialog(), Some(FileDialogKind::Folder));
    app.answer_rune_dialog(Some(&tree.path(PARENT)));

    assert_eq!(app.listed(), rows(&[(PARENT, 0)]));
}

#[test]
fn a_folder_being_scanned_shows_dots_where_its_count_goes_and_nothing_moves_when_it_ends() {
    let tree = Tree::shoot();
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    app.scan_behind(&gate);
    let held = gate.lock().unwrap();

    app.open_with_subfolders(&parent);

    assert!(app.shows("folder0-scanning"));
    assert_eq!(app.opacity_of("folder0-count"), 0.0);
    let while_scanning = app.rects_within_the_row("folder0", PARENT);
    drop(held);
    app.wait_for_the_scan_of(&parent);
    assert_eq!(app.listed(), shoot_rows());
    assert!(!app.shows("folder0-scanning"));
    assert_eq!(app.opacity_of("folder0-count"), 1.0);
    assert_eq!(app.rects_within_the_row("folder0", PARENT), while_scanning);
}

#[test]
fn only_the_folder_being_scanned_shows_progress_even_after_another_is_opened() {
    let tree = Tree::shoot();
    let older = Tree::holding(&["Older/a.jpg"]);
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    app.command_key('o');
    app.answer_folder_dialog(Some(&older.path("Older")), false);
    app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);

    app.click("folder1");

    assert!(app.shows("folder0-scanning"));
    assert!(!app.shows("folder1-scanning"));
    drop(held);
    app.wait_for_the_scan_of(&parent);
    assert!(!app.shows("folder0-scanning"));
}

#[test]
fn a_scan_that_finds_nothing_brings_the_count_back() {
    let tree = Tree::holding(&["match/a.jpg"]);
    let parent = tree.path("match");
    let gate = Arc::default();
    let mut app = empty_library();
    app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);
    assert!(app.shows("folder0-scanning"));

    drop(held);
    app.wait_for_the_scan_of(&parent);

    assert!(!app.shows("folder0-scanning"));
    assert_eq!(app.opacity_of("folder0-count"), 1.0);
    assert_eq!(app.listed(), rows(&[("match", 0)]));
}

#[test]
fn removing_the_folder_mid_scan_stops_the_scan_and_adds_nothing() {
    let tree = Tree::shoot();
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    let ends = app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);

    app.click("close-folder0");

    assert!(!app.state().is_scanning_subfolders_of(&parent));
    drop(held);
    assert_eq!(next_end(&ends), ScanEnd::StoppedEarly);
    app.wait_a_moment();
    assert_eq!(app.listed(), rows(&[]));
    assert!(!app.saved_settings().contains("Export"));
}

#[test]
fn removing_the_folder_from_its_menu_mid_scan_stops_the_scan_too() {
    let tree = Tree::shoot();
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    let ends = app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);

    app.runtime.update(|state, transaction| {
        state.open_folder_menu(0, rune::PointerPress { x: 10.0, y: 10.0 });
        state.remove_folder_menu_target_from_list(transaction);
        state.close_folder_menu();
    });
    app.settle();

    drop(held);
    assert_eq!(next_end(&ends), ScanEnd::StoppedEarly);
    app.wait_a_moment();
    assert_eq!(app.listed(), rows(&[]));
}

#[test]
fn removing_another_folder_leaves_the_scan_running() {
    let tree = Tree::shoot();
    let older = Tree::holding(&["Older/a.jpg"]);
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    app.command_key('o');
    app.answer_folder_dialog(Some(&older.path("Older")), false);
    let ends = app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);

    app.runtime.update(|state, transaction| {
        state.close_folder(&older.path("Older"), transaction);
    });
    app.settle();

    drop(held);
    assert_eq!(next_end(&ends), ScanEnd::RanToTheEnd);
    app.wait_for_the_scan_of(&parent);
    assert_eq!(app.listed(), shoot_rows());
}

#[test]
fn results_of_a_removed_folders_scan_are_not_applied_after_the_folder_is_reopened() {
    let tree = Tree::shoot();
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    let ends = app.scan_behind_a_gate(&gate, Cancelling::ComesTooLateForTheWalk);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);
    app.click("close-folder0");
    app.command_key('o');
    app.answer_folder_dialog(Some(&parent), false);

    drop(held);

    assert_eq!(next_end(&ends), ScanEnd::RanToTheEnd);
    app.wait_a_moment();
    assert_eq!(app.listed(), rows(&[(PARENT, 0)]));
}

#[test]
fn reopening_a_removed_folder_with_subfolders_lists_them_from_the_new_scan_only() {
    let tree = Tree::shoot();
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    let ends = app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);
    app.click("close-folder0");

    app.open_with_subfolders(&parent);

    assert!(app.shows("folder0-scanning"));
    drop(held);
    app.wait_for_the_scan_of(&parent);
    let mut both = [next_end(&ends), next_end(&ends)];
    both.sort_by_key(|end| *end == ScanEnd::StoppedEarly);
    assert_eq!(both, [ScanEnd::RanToTheEnd, ScanEnd::StoppedEarly]);
    assert_eq!(app.listed(), shoot_rows());
}

#[test]
fn asking_for_the_subfolders_again_mid_scan_replaces_the_earlier_scan() {
    let tree = Tree::shoot();
    let parent = tree.path(PARENT);
    let gate = Arc::default();
    let mut app = empty_library();
    let ends = app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&parent);

    app.open_with_subfolders(&parent);

    drop(held);
    app.wait_for_the_scan_of(&parent);
    let mut both = [next_end(&ends), next_end(&ends)];
    both.sort_by_key(|end| *end == ScanEnd::StoppedEarly);
    assert_eq!(both, [ScanEnd::RanToTheEnd, ScanEnd::StoppedEarly]);
    assert_eq!(app.listed(), shoot_rows());
}

#[test]
fn closing_the_app_mid_scan_stops_the_scan() {
    let tree = Tree::shoot();
    let gate = Arc::default();
    let mut app = empty_library();
    let ends = app.scan_behind(&gate);
    let held = gate.lock().unwrap();
    app.open_with_subfolders(&tree.path(PARENT));

    drop(app);

    drop(held);
    assert_eq!(next_end(&ends), ScanEnd::StoppedEarly);
}
