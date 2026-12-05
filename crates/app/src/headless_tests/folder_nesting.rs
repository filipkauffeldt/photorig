use std::path::Path;

use rune::PhysicalKeyCode;

use super::*;
use crate::settings::PanelEdge;
use crate::state::canonical;

const PARENT: &str = "20261129 Degerfors";

struct Shoot {
    root: TempDir,
}

impl Shoot {
    fn with_folders(folders: &[&str]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for folder in folders {
            let path = root.path().join(folder);
            std::fs::create_dir_all(&path).unwrap();
            let photo = jpeg_taken_with("NIKON Z 6", "2026:11:29 10:00:00", 1);
            std::fs::write(path.join("a.jpg"), photo).unwrap();
        }
        Self { root }
    }

    fn path(&self, folder: &str) -> PathBuf {
        canonical(&self.root.path().join(folder))
    }

    fn open_in_turn(&self, folders: &[&str]) -> Harness {
        self.open_in_turn_in_a_window(folders, SIZE)
    }

    fn open_in_turn_in_a_window(&self, folders: &[&str], window: (f32, f32)) -> Harness {
        let config = tempfile::tempdir().unwrap();
        let mut app = launch_in_a_window(Options::default(), config, window);
        for folder in folders {
            app.open_path(&self.path(folder));
        }
        app
    }
}

fn degerfors_with_export_open() -> (Shoot, Harness) {
    let shoot = Shoot::with_folders(&[PARENT, "20261129 Degerfors/Export"]);
    let app = shoot.open_in_turn(&[PARENT, "20261129 Degerfors/Export"]);
    (shoot, app)
}

impl Harness {
    fn open_path(&mut self, folder: &Path) {
        self.runtime.update(|state, transaction| {
            state.open_folder(folder, transaction);
        });
        self.settle();
    }

    fn texts_within(&self, key: &str) -> Vec<(String, [f32; 4])> {
        let [left, top, width, height] = rect_of(self, key);
        self.runtime
            .elements()
            .into_iter()
            .filter_map(|element| Some((element.text?, element.rect)))
            .filter(|(_, [x, y, _, _])| {
                (left..left + width).contains(x) && (top..top + height).contains(y)
            })
            .collect()
    }

    fn folder_labels(&self) -> Vec<String> {
        (self.state().recent_folders.iter().enumerate())
            .map(|(position, row)| {
                let mut texts = self.texts_within(&format!("folder{position}"));
                texts.sort_by(|(_, left), (_, right)| left[0].total_cmp(&right[0]));
                let label_parts = 1 + usize::from(!row.dim_label_prefix().is_empty());
                let parts: Vec<String> = (texts.into_iter().take(label_parts))
                    .map(|(text, _)| text)
                    .collect();
                parts.join(" ")
            })
            .collect()
    }

    pub(super) fn fill_of(&self, key: &str) -> rune::Color {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
            .fill
    }

    fn is_cut(&self, key: &str) -> bool {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
            .text_cut
    }

    fn help_of(&self, key: &str) -> Option<String> {
        self.runtime
            .elements()
            .into_iter()
            .find(|element| element.key.as_deref() == Some(key))
            .unwrap_or_else(|| panic!("no element {key:?}"))
            .help
    }

    fn rest_the_pointer_on(&mut self, key: &str) -> Option<String> {
        let (x, y) = self.position(key);
        self.runtime.pointer_move(x, y);
        for _ in 0..180 {
            self.runtime.frame(1.0 / 60.0);
        }
        self.runtime.help_tooltip().map(|(text, _)| text.to_owned())
    }

    fn hold_control_and_tab(&mut self) {
        self.runtime.physical_input(PhysicalInput::Key {
            key: PhysicalKeyCode::ControlLeft,
            mods: Mods::default(),
            pressed: true,
            repeat: false,
            text: None,
            consumed_mods: Mods::default(),
        });
        self.key_with(
            Key::Tab,
            Mods {
                ctrl: true,
                cmd: !cfg!(target_os = "macos"),
                ..Mods::default()
            },
        );
    }

    fn label_indent(&self, position: usize) -> f32 {
        let key = format!("folder{position}");
        self.texts_within(&key)[0].1[0] - rect_of(self, &key)[0]
    }

    fn indent_steps(&self) -> Vec<f32> {
        let top_level = (0..self.state().recent_folders.len())
            .map(|position| self.label_indent(position))
            .fold(f32::MAX, f32::min);
        (0..self.state().recent_folders.len())
            .map(|position| {
                ((self.label_indent(position) - top_level) / 24.0 * 10.0).round() / 10.0
            })
            .collect()
    }

    fn listed_paths(&self) -> Vec<PathBuf> {
        self.state()
            .recent_folders
            .iter()
            .map(|row| row.path.clone())
            .collect()
    }

    fn crumbs(&self) -> Vec<String> {
        let mut texts = self.texts_within("breadcrumb");
        texts.sort_by(|(_, left), (_, right)| left[0].total_cmp(&right[0]));
        texts.into_iter().map(|(text, _)| text).collect()
    }

    fn window_title(&self) -> String {
        let window = self.runtime.accessibility_json();
        window["name"].as_str().unwrap_or_default().to_owned()
    }
}

#[test]
fn a_subfolder_of_an_open_folder_is_listed_indented_under_it_as_its_relative_path() {
    let shoot = Shoot::with_folders(&[PARENT, "20261129 Degerfors/Export", "Other"]);

    let app = shoot.open_in_turn(&[PARENT, "Other", "20261129 Degerfors/Export"]);

    assert_eq!(
        app.listed_paths(),
        [
            shoot.path("Other"),
            shoot.path(PARENT),
            shoot.path("20261129 Degerfors/Export"),
        ]
    );
    assert_eq!(app.folder_labels(), ["Other", PARENT, "Export"]);
    assert_eq!(app.indent_steps(), [0.0, 0.0, 1.0]);
    assert!(app.shows("folder-guide2"));
    assert!(!app.shows("folder-guide0") && !app.shows("folder-guide1"));
}

#[test]
fn a_nested_row_keeps_its_photo_count_and_close_button() {
    let (shoot, mut app) = degerfors_with_export_open();

    assert!(
        app.texts_within("folder1")
            .iter()
            .any(|(text, _)| text == "1")
    );
    app.click("close-folder1");

    assert_eq!(app.listed_paths(), [shoot.path(PARENT)]);
}

#[test]
fn the_guide_runs_from_under_the_parent_icon_to_an_elbow_at_the_child_row() {
    let (_shoot, app) = degerfors_with_export_open();

    let [parent_left, parent_top, _, parent_height] = rect_of(&app, "folder0");
    let [_, child_top, _, child_height] = rect_of(&app, "folder1");
    let [left, top, width, height] = rect_of(&app, "folder-guide1");

    assert_eq!(left - parent_left, 18.0);
    assert!(top > parent_top + parent_height / 2.0 + 8.0 && top < child_top);
    assert_eq!(top + height, child_top + child_height / 2.0);
    assert_eq!(width, 10.0);
}

#[test]
fn closing_the_parent_makes_the_child_a_top_level_row_under_its_own_name() {
    let (shoot, mut app) = degerfors_with_export_open();

    app.click("close-folder0");

    assert_eq!(
        app.listed_paths(),
        [shoot.path("20261129 Degerfors/Export")]
    );
    assert_eq!(app.folder_labels(), ["Export"]);
    assert_eq!(app.indent_steps(), [0.0]);
    assert!(!app.shows("folder-guide0"));
    assert_eq!(app.crumbs(), ["Library", "/", "Export"]);
    assert_eq!(app.window_title(), "Culling Experiment");
}

#[test]
fn each_deeper_level_nests_one_step_further_under_its_own_parent() {
    let shoot = Shoot::with_folders(&["match", "match/Export", "match/Export/web"]);

    let app = shoot.open_in_turn(&["match/Export/web", "match", "match/Export"]);

    assert_eq!(app.folder_labels(), ["match", "Export", "web"]);
    assert_eq!(app.indent_steps(), [0.0, 1.0, 2.0]);
    let [first_guide_left, ..] = rect_of(&app, "folder-guide1");
    let [second_guide_left, ..] = rect_of(&app, "folder-guide2");
    assert_eq!(second_guide_left - first_guide_left, 24.0);
}

#[test]
fn unopened_folders_in_between_are_part_of_the_label_under_the_nearest_open_ancestor() {
    let shoot = Shoot::with_folders(&["match", "match/edits/web"]);

    let app = shoot.open_in_turn(&["match", "match/edits/web"]);

    assert_eq!(app.folder_labels(), ["match", "edits / web"]);
    assert_eq!(app.indent_steps(), [0.0, 1.0]);
    assert_eq!(app.state().recent_folders[1].dim_label_prefix(), "edits /");
    assert_eq!(app.state().recent_folders[0].dim_label_prefix(), "");
}

#[test]
fn opening_the_unopened_folder_in_between_nests_the_deep_one_under_it() {
    let shoot = Shoot::with_folders(&["match", "match/edits", "match/edits/web"]);
    let mut app = shoot.open_in_turn(&["match", "match/edits/web"]);

    app.open_path(&shoot.path("match/edits"));

    assert_eq!(app.folder_labels(), ["match", "edits", "web"]);
    assert_eq!(app.indent_steps(), [0.0, 1.0, 2.0]);
}

#[test]
fn a_folder_whose_name_only_starts_like_another_is_not_nested_in_it() {
    let shoot = Shoot::with_folders(&["match", "match 2"]);

    let app = shoot.open_in_turn(&["match", "match 2"]);

    assert_eq!(app.folder_labels(), ["match 2", "match"]);
    assert_eq!(app.indent_steps(), [0.0, 0.0]);
}

#[test]
fn siblings_keep_the_recency_order_of_the_list_and_reopening_one_moves_nothing() {
    let shoot = Shoot::with_folders(&["old", "match", "match/first", "match/second", "new"]);
    let mut app = shoot.open_in_turn(&["old", "match/first", "match", "match/second", "new"]);
    let displayed = ["new", "match", "second", "first", "old"];
    assert_eq!(app.folder_labels(), displayed);

    app.click("folder3");

    assert_eq!(app.folder_labels(), displayed);
    assert_eq!(app.state().folder.path, Some(shoot.path("match/first")));
}

#[test]
fn the_guide_of_a_sibling_below_a_deeper_row_reaches_back_to_the_sibling_above() {
    let shoot = Shoot::with_folders(&["match", "match/a", "match/b", "match/b/deep"]);

    let app = shoot.open_in_turn(&["match", "match/a", "match/b", "match/b/deep"]);

    assert_eq!(app.folder_labels(), ["match", "b", "deep", "a"]);
    let [_, deep_top, _, deep_height] = rect_of(&app, "folder2");
    let [_, guide_top, ..] = rect_of(&app, "folder-guide3");
    assert!(guide_top < deep_top + deep_height / 2.0);
    let [_, b_top, _, b_height] = rect_of(&app, "folder1");
    assert!(guide_top > b_top + b_height / 2.0);
}

#[test]
fn only_the_open_nested_folder_is_highlighted_and_its_close_button_shown() {
    let (_shoot, mut app) = degerfors_with_export_open();
    app.runtime.pointer_move(0.0, 0.0);
    app.settle();

    assert_eq!(app.opacity_of("close-folder1"), 1.0);
    assert_eq!(app.opacity_of("close-folder0"), 0.0);
    assert_ne!(app.fill_of("folder1"), app.fill_of("folder0"));
}

#[test]
fn closing_an_open_folder_opens_the_one_displayed_below_it() {
    let shoot = Shoot::with_folders(&["match", "match/Export", "other"]);
    let mut app = shoot.open_in_turn(&["match/Export", "other", "match"]);
    assert_eq!(app.folder_labels(), ["match", "Export", "other"]);

    app.command_key('w');

    assert_eq!(app.state().folder.path, Some(shoot.path("match/Export")));
}

#[test]
fn closing_the_bottom_folder_opens_the_one_displayed_above_it() {
    let shoot = Shoot::with_folders(&["match", "match/Export", "other"]);
    let mut app = shoot.open_in_turn(&["match", "other", "match/Export"]);
    assert_eq!(app.folder_labels(), ["other", "match", "Export"]);

    app.command_key('w');

    assert_eq!(app.state().folder.path, Some(shoot.path("match")));
}

#[test]
fn the_breadcrumb_of_a_nested_folder_names_the_folders_above_it() {
    let shoot = Shoot::with_folders(&["match", "match/edits/web"]);

    let app = shoot.open_in_turn(&["match", "match/edits/web"]);

    assert_eq!(
        app.crumbs(),
        ["Library", "/", "match", "/", "edits", "/", "web"]
    );
}

#[test]
fn a_click_on_an_ancestor_in_the_breadcrumb_opens_that_folder() {
    let (shoot, mut app) = degerfors_with_export_open();

    app.click("crumb0");

    assert_eq!(app.state().folder.path, Some(shoot.path(PARENT)));
    assert_eq!(app.crumbs(), ["Library", "/", PARENT]);
}

#[test]
fn a_long_chain_cuts_the_ancestors_and_keeps_the_folder_name_and_header_controls_in_view() {
    let deep = "match/edits for the newspaper/the final client selection/second round/web";
    let shoot = Shoot::with_folders(&["match", deep]);

    let app = shoot.open_in_turn(&["match", deep]);

    let [left, _, width, _] = rect_of(&app, "toggle-metadata");
    assert!(left + width <= SIZE.0);
    assert!(!app.is_cut("folder-name"));
    assert!(app.is_cut("crumb2"));
}

#[test]
fn the_window_title_names_a_nested_folder_with_its_parent() {
    let (shoot, mut app) = degerfors_with_export_open();

    assert_eq!(
        app.window_title(),
        "20261129 Degerfors / Export — Culling Experiment"
    );

    app.open_path(&shoot.path(PARENT));

    assert_eq!(app.window_title(), "Culling Experiment");
}

#[test]
fn the_folder_switcher_names_nested_folders_with_their_parent() {
    let (_shoot, mut app) = degerfors_with_export_open();

    app.hold_control_and_tab();

    assert_eq!(
        app.texts_within("switch-folder0")[0].0,
        "20261129 Degerfors / Export"
    );
    assert_eq!(app.texts_within("switch-folder1")[0].0, PARENT);
}

#[test]
fn resting_the_pointer_on_a_nested_folder_row_shows_its_full_path() {
    let (shoot, mut app) = degerfors_with_export_open();

    let shown = app.rest_the_pointer_on("folder1");

    assert_eq!(shown, Some(full_path(&shoot, "20261129 Degerfors/Export")));
}

#[test]
fn every_place_that_names_a_folder_offers_its_full_path_on_hover() {
    let (shoot, mut app) = degerfors_with_export_open();
    let parent = Some(full_path(&shoot, PARENT));
    let export = Some(full_path(&shoot, "20261129 Degerfors/Export"));

    assert_eq!(app.help_of("folder0"), parent);
    assert_eq!(app.help_of("crumb0"), parent);
    assert_eq!(app.help_of("folder-name"), export);

    app.hold_control_and_tab();

    assert_eq!(app.help_of("switch-folder0"), export);
    assert_eq!(app.help_of("switch-folder1"), parent);
}

fn full_path(shoot: &Shoot, folder: &str) -> String {
    cull_core::path::display_path(&shoot.path(folder))
}

#[cfg(unix)]
#[test]
fn a_subfolder_opened_through_a_link_still_nests_under_its_open_parent() {
    let shoot = Shoot::with_folders(&["match", "match/Export"]);
    let link = shoot.root.path().join("shortcut");
    std::os::unix::fs::symlink(shoot.path("match/Export"), &link).unwrap();
    let mut app = shoot.open_in_turn(&["match"]);

    app.open_path(&link);

    assert_eq!(app.folder_labels(), ["match", "Export"]);
    assert_eq!(app.indent_steps(), [0.0, 1.0]);
}

#[test]
fn nesting_is_shown_again_after_a_restart() {
    let (_shoot, app) = degerfors_with_export_open();

    let app = restart(app);

    assert_eq!(app.folder_labels(), [PARENT, "Export"]);
    assert_eq!(app.indent_steps(), [0.0, 1.0]);
    assert_eq!(
        app.window_title(),
        "20261129 Degerfors / Export — Culling Experiment"
    );
}

const LONG_NAME: &str = "the final client selection from the second round of the evening";

fn long_nested_folder_in_a_window(width: f32) -> (Shoot, Harness) {
    let deep = format!("match/edits for the newspaper/{LONG_NAME}");
    let shoot = Shoot::with_folders(&["match", &deep]);
    let app = shoot.open_in_turn_in_a_window(&["match", &deep], (width, SIZE.1));
    (shoot, app)
}

impl Harness {
    fn drag_the_sidebar_to_its_narrowest(&mut self) {
        self.runtime.update(|state, _| {
            state.settings.panels.set_length(PanelEdge::Sidebar, 0.0);
        });
        self.settle();
    }

    fn text_element_within(&self, key: &str, wanted: &str) -> ([f32; 4], bool) {
        let [left, top, width, height] = rect_of(self, key);
        self.runtime
            .elements()
            .into_iter()
            .filter(|element| element.text.as_deref() == Some(wanted))
            .find(|element| {
                let [x, y, ..] = element.rect;
                (left..left + width).contains(&x) && (top..top + height).contains(&y)
            })
            .map(|element| (element.rect, element.text_cut))
            .unwrap_or_else(|| panic!("no text {wanted:?} within {key:?}"))
    }
}

fn right_edge([left, _, width, _]: [f32; 4]) -> f32 {
    left + width
}

#[test]
fn in_a_narrow_window_the_breadcrumb_cuts_the_folder_name_itself_once_the_ancestors_are_gone() {
    let (_shoot, app) = long_nested_folder_in_a_window(1300.0);

    let name = rect_of(&app, "folder-name");

    assert!(rect_of(&app, "crumb0")[2] < 1.0);
    let lead_in = name[0] - right_edge(rect_of(&app, "library"));
    assert!(lead_in < 3.0 * crate::theme::space::M, "{lead_in}");
    assert!(app.is_cut("folder-name"));
    assert!(name[2] > 20.0, "{name:?}");
    assert!(right_edge(name) <= right_edge(rect_of(&app, "breadcrumb")));
}

#[test]
fn with_room_to_spare_the_breadcrumb_shows_each_folder_whole_and_side_by_side() {
    let shoot = Shoot::with_folders(&["match", "match/edits/web"]);

    let app = shoot.open_in_turn(&["match", "match/edits/web"]);

    for key in ["crumb0", "crumb1", "folder-name"] {
        assert!(!app.is_cut(key), "{key}");
    }
    let between = rect_of(&app, "folder-name")[0] - right_edge(rect_of(&app, "crumb1"));
    assert!(between < 30.0, "{between}");
}

#[test]
fn a_narrow_sidebar_drops_the_unopened_folders_before_cutting_the_nested_name_at_its_end() {
    let (_shoot, mut app) = long_nested_folder_in_a_window(SIZE.0);

    app.drag_the_sidebar_to_its_narrowest();

    let (prefix, _) = app.text_element_within("folder1", "edits for the newspaper /");
    let (name, name_is_cut) = app.text_element_within("folder1", LONG_NAME);
    assert!(prefix[2] < 1.0, "{prefix:?}");
    assert!(name_is_cut && name[2] > 20.0, "{name:?}");
    assert!(right_edge(name) <= right_edge(rect_of(&app, "folder1")));
    assert_eq!(
        name[0] - rect_of(&app, "folder1")[0],
        app.label_indent(0) + crate::theme::size::FOLDER_INDENT
    );
}

#[test]
fn a_sidebar_with_room_shows_the_unopened_folders_right_before_the_name() {
    let shoot = Shoot::with_folders(&["match", "match/edits/web"]);

    let app = shoot.open_in_turn(&["match", "match/edits/web"]);

    let (prefix, prefix_is_cut) = app.text_element_within("folder1", "edits /");
    let (name, name_is_cut) = app.text_element_within("folder1", "web");
    assert!(!prefix_is_cut && !name_is_cut);
    let between = name[0] - right_edge(prefix);
    assert!((1.0..10.0).contains(&between), "{between}");
}

const EXPORT: &str = "20261129 Degerfors/Export";
const WEB: &str = "20261129 Degerfors/Export/web";
const SELECTS: &str = "20261129 Degerfors/edits/selects";
const AWAY: &str = "20261122 Away";
const REMOVE_TREE: &str = "folder-menu-remove-tree";

fn degerfors_tree_above_away() -> (Shoot, Harness) {
    let shoot = Shoot::with_folders(&[PARENT, EXPORT, WEB, SELECTS, AWAY]);
    let app = shoot.open_in_turn(&[AWAY, SELECTS, WEB, EXPORT, PARENT]);
    (shoot, app)
}

impl Harness {
    fn open_menu_of(&mut self, key: &str) {
        let (x, y) = self.position(key);
        self.runtime.secondary_down(x, y);
        self.runtime.secondary_up(x, y);
        self.settle();
    }

    fn remove_with_subfolders(&mut self, key: &str) {
        self.open_menu_of(key);
        self.click(REMOVE_TREE);
    }

    fn count_offered_for_removal(&self) -> Vec<String> {
        let mut texts = self.texts_within(REMOVE_TREE);
        texts.sort_by(|(_, left), (_, right)| left[0].total_cmp(&right[0]));
        texts.into_iter().map(|(text, _)| text).collect()
    }
}

#[test]
fn a_row_with_folders_nested_under_it_offers_to_remove_them_together_and_counts_them() {
    let (_shoot, mut app) = degerfors_tree_above_away();
    assert_eq!(
        app.folder_labels(),
        [PARENT, "Export", "web", "edits / selects", AWAY]
    );

    app.open_menu_of("folder0");

    assert!(app.shows("folder-menu-reveal") && app.shows("folder-menu-remove"));
    assert_eq!(
        app.count_offered_for_removal(),
        ["Remove with subfolders", "4"]
    );
    app.press(rune::Key::Escape);
    app.open_menu_of("folder1");
    assert_eq!(
        app.count_offered_for_removal(),
        ["Remove with subfolders", "2"]
    );
}

#[test]
fn a_row_with_nothing_nested_under_it_offers_only_to_remove_itself() {
    let (_shoot, mut app) = degerfors_tree_above_away();

    for row in ["folder2", "folder3", "folder4"] {
        app.open_menu_of(row);

        assert!(app.shows("folder-menu-remove"), "{row}");
        assert!(!app.shows(REMOVE_TREE), "{row}");
        app.press(rune::Key::Escape);
    }
}

#[test]
fn removing_with_subfolders_takes_the_whole_tree_out_of_the_list_and_the_settings() {
    let (shoot, mut app) = degerfors_tree_above_away();
    app.click("folder4");

    app.remove_with_subfolders("folder0");

    assert_eq!(app.listed_paths(), [shoot.path(AWAY)]);
    assert_eq!(app.state().settings.recent_folders, [shoot.path(AWAY)]);
    assert_eq!(app.state().settings.folders_by_recency, [shoot.path(AWAY)]);
    assert_eq!(app.state().folder.path, Some(shoot.path(AWAY)));
    assert!(!app.shows(REMOVE_TREE));
    assert!(!app.saved_settings().contains("Degerfors"));
}

#[test]
fn removing_a_nested_row_with_subfolders_keeps_its_parent_and_siblings() {
    let (shoot, mut app) = degerfors_tree_above_away();

    app.remove_with_subfolders("folder1");

    assert_eq!(
        app.listed_paths(),
        [shoot.path(PARENT), shoot.path(SELECTS), shoot.path(AWAY)]
    );
    assert_eq!(app.state().folder.path, Some(shoot.path(PARENT)));
}

#[test]
fn removing_the_tree_that_holds_the_open_folder_opens_the_next_folder_below_it() {
    let (shoot, mut app) = degerfors_tree_above_away();
    app.click("folder2");

    app.remove_with_subfolders("folder0");

    assert_eq!(app.listed_paths(), [shoot.path(AWAY)]);
    assert_eq!(app.state().folder.path, Some(shoot.path(AWAY)));
    assert_eq!(app.state().image_count(), 1);
}

#[test]
fn removing_the_bottom_tree_with_the_open_folder_opens_the_one_above_it() {
    let shoot = Shoot::with_folders(&["top", "middle", "match", "match/Export"]);
    let mut app = shoot.open_in_turn(&["match/Export", "match", "middle", "top"]);
    assert_eq!(app.folder_labels(), ["top", "middle", "match", "Export"]);
    app.click("folder3");

    app.remove_with_subfolders("folder2");

    assert_eq!(
        app.listed_paths(),
        [shoot.path("top"), shoot.path("middle")]
    );
    assert_eq!(app.state().folder.path, Some(shoot.path("middle")));
}

#[test]
fn removing_the_only_tree_leaves_the_library_empty() {
    let (_shoot, mut app) = degerfors_with_export_open();

    app.remove_with_subfolders("folder0");

    assert!(app.listed_paths().is_empty());
    assert!(app.state().library_is_empty());
    assert!(app.state().settings.recent_folders.is_empty());
}

#[test]
fn remove_from_list_on_a_parent_still_removes_only_that_folder() {
    let (shoot, mut app) = degerfors_tree_above_away();

    app.open_menu_of("folder0");
    app.click("folder-menu-remove");

    assert_eq!(
        app.listed_paths(),
        [
            shoot.path(EXPORT),
            shoot.path(WEB),
            shoot.path(SELECTS),
            shoot.path(AWAY),
        ]
    );
}

#[test]
fn reveal_in_the_folder_menu_shows_the_folder_of_that_row() {
    let (shoot, mut app) = degerfors_with_export_open();

    app.open_menu_of("folder0");
    app.click("folder-menu-reveal");

    let revealed: Vec<PathBuf> = app
        .runtime
        .take_path_requests()
        .into_iter()
        .map(|request| request.path)
        .collect();
    assert_eq!(revealed, [shoot.path(PARENT)]);
    assert!(!app.shows("folder-menu-reveal"));
}

#[test]
fn remove_from_list_on_the_open_folder_opens_the_next_one_like_its_close_button() {
    let (shoot, mut app) = degerfors_with_export_open();

    app.open_menu_of("folder1");
    app.click("folder-menu-remove");

    assert_eq!(app.listed_paths(), [shoot.path(PARENT)]);
    assert_eq!(app.state().folder.path, Some(shoot.path(PARENT)));
}
