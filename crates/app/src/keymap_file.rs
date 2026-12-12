use std::collections::BTreeMap;

use photorig_core::Action;
use toml_edit::{Array, DocumentMut, Item, Table, value};

const ACTIONS_TABLE: &str = "actions";
const LEGACY_BINDINGS_TABLE: &str = "bindings";
const STARTER_KEYMAP_TOML: &str = "\
# PhotoRig keyboard shortcuts.
#
# List only the actions you want to change; every other action keeps its built-in keys, and
# new actions from updates arrive with theirs. Each action takes a list of chords, which
# replaces all of its built-in keys. An empty list leaves the action without a key.
#
#   toggle_tag = [\"t\", \"mod+shift+x\"]
#   show_shortcuts = []
#
# \"mod\" is Cmd on macOS and Ctrl elsewhere. PhotoRig reads this file at start and rereads it
# while Settings is open; its keyboard settings edit only the lines they change. Action names
# and key names: https://photorig.app/docs/customizing-shortcuts

[actions]
";

pub(crate) type ChordsByAction = Vec<(Action, Vec<String>)>;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct KeymapEntries {
    pub(crate) chords_by_action: ChordsByAction,
    pub(crate) problems: Vec<String>,
}

pub(crate) fn starter_keymap_toml() -> &'static str {
    STARTER_KEYMAP_TOML
}

pub(crate) fn read_keymap_entries(keymap_toml: &str) -> KeymapEntries {
    let mut entries = KeymapEntries::default();
    let document = match keymap_toml.parse::<toml::Table>() {
        Ok(document) => document,
        Err(error) => {
            entries
                .problems
                .push(format!("invalid keymap TOML: {error}"));
            return entries;
        }
    };
    for (section, contents) in &document {
        match (section.as_str(), contents.as_table()) {
            (ACTIONS_TABLE, Some(actions)) => read_actions_table(actions, &mut entries),
            (LEGACY_BINDINGS_TABLE, Some(bindings)) => read_legacy_bindings(bindings, &mut entries),
            _ => entries
                .problems
                .push(format!("unknown keymap section {section:?}, ignored")),
        }
    }
    entries
}

pub(crate) fn keymap_toml_with(
    existing_toml: Option<&str>,
    wanted: &BTreeMap<Action, Vec<String>>,
    spell_the_same_keys: impl Fn(&[String], &[String]) -> bool,
) -> String {
    let mut document = existing_toml
        .and_then(|text| text.parse::<DocumentMut>().ok())
        .unwrap_or_else(starter_document);
    document.remove(LEGACY_BINDINGS_TABLE);
    let actions = actions_table(&mut document);
    remove_known_actions_no_longer_wanted(actions, wanted);
    for (&action, chords) in wanted {
        let name = action_name(action);
        let already_spelled = actions.get(&name).and_then(chords_of_item);
        if !already_spelled.is_some_and(|spelled| spell_the_same_keys(&spelled, chords)) {
            actions.insert(
                &name,
                value(Array::from_iter(chords.iter().map(String::as_str))),
            );
        }
    }
    document.to_string()
}

fn read_actions_table(actions: &toml::Table, entries: &mut KeymapEntries) {
    for (name, chords) in actions {
        let Some(action) = action_named(name) else {
            entries
                .problems
                .push(format!("unknown action {name:?}, ignored"));
            continue;
        };
        let Some(chords) = list_of_strings(chords) else {
            entries.problems.push(format!(
                "{name} needs a list of chords, like [\"t\"], ignored"
            ));
            continue;
        };
        entries.chords_by_action.push((action, chords));
    }
}

fn read_legacy_bindings(bindings: &toml::Table, entries: &mut KeymapEntries) {
    let mut grouped: BTreeMap<Action, Vec<String>> = BTreeMap::new();
    for (chord, name) in bindings {
        match name.as_str().and_then(action_named) {
            Some(action) => grouped.entry(action).or_default().push(chord.clone()),
            None => entries
                .problems
                .push(format!("{chord:?} is bound to an unknown action, ignored")),
        }
    }
    entries.chords_by_action.extend(grouped);
}

fn list_of_strings(chords: &toml::Value) -> Option<Vec<String>> {
    chords
        .as_array()?
        .iter()
        .map(|chord| chord.as_str().map(str::to_owned))
        .collect()
}

fn action_named(name: &str) -> Option<Action> {
    toml::Value::String(name.to_owned()).try_into().ok()
}

fn action_name(action: Action) -> String {
    let name = toml::Value::try_from(action).expect("an action serializes as its name");
    name.as_str()
        .expect("an action serializes as a string")
        .to_owned()
}

fn starter_document() -> DocumentMut {
    STARTER_KEYMAP_TOML
        .parse()
        .expect("the starter keymap is valid TOML")
}

fn actions_table(document: &mut DocumentMut) -> &mut Table {
    let item = document.entry(ACTIONS_TABLE).or_insert(toml_edit::table());
    if !item.is_table() {
        *item = toml_edit::table();
    }
    item.as_table_mut()
        .expect("the actions item was just made a table")
}

fn remove_known_actions_no_longer_wanted(
    actions: &mut Table,
    wanted: &BTreeMap<Action, Vec<String>>,
) {
    let unwanted: Vec<String> = actions
        .iter()
        .map(|(name, _)| name.to_owned())
        .filter(|name| action_named(name).is_some_and(|action| !wanted.contains_key(&action)))
        .collect();
    for name in unwanted {
        actions.remove(&name);
    }
}

fn chords_of_item(item: &Item) -> Option<Vec<String>> {
    item.as_array()?
        .iter()
        .map(|chord| chord.as_str().map(str::to_owned))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spelled_alike(left: &[String], right: &[String]) -> bool {
        left == right
    }

    fn wanting(pairs: &[(Action, &[&str])]) -> BTreeMap<Action, Vec<String>> {
        pairs
            .iter()
            .map(|(action, chords)| {
                (
                    *action,
                    chords.iter().map(|&chord| chord.to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn reads_each_action_with_its_chords_and_an_empty_list_as_unbound() {
        let entries = read_keymap_entries(
            "[actions]\ntoggle_tag = [\"p\", \"mod+t\"]\nshow_shortcuts = []\n",
        );

        assert_eq!(entries.problems, Vec::<String>::new());
        assert_eq!(
            entries.chords_by_action,
            [
                (Action::ShowShortcuts, vec![]),
                (Action::ToggleTag, vec!["p".to_owned(), "mod+t".to_owned()]),
            ]
        );
    }

    #[test]
    fn skips_an_unknown_action_and_keeps_the_rest() {
        let entries = read_keymap_entries("[actions]\nteleport = [\"x\"]\nrate5 = [\"z\"]\n");

        assert_eq!(entries.problems.len(), 1);
        assert!(entries.problems[0].contains("teleport"));
        assert_eq!(
            entries.chords_by_action,
            [(Action::Rate5, vec!["z".to_owned()])]
        );
    }

    #[test]
    fn skips_an_entry_that_is_not_a_list_of_chords() {
        let entries = read_keymap_entries("[actions]\nrate5 = \"z\"\nrate4 = [\"y\"]\n");

        assert_eq!(entries.problems.len(), 1);
        assert_eq!(
            entries.chords_by_action,
            [(Action::Rate4, vec!["y".to_owned()])]
        );
    }

    #[test]
    fn reads_the_old_chord_keyed_bindings_grouped_by_action() {
        let entries = read_keymap_entries(
            "[bindings]\n\"p\" = \"toggle_tag\"\n\"q\" = \"toggle_tag\"\n\"x\" = \"gone\"\n",
        );

        assert_eq!(entries.problems.len(), 1);
        assert_eq!(
            entries.chords_by_action,
            [(Action::ToggleTag, vec!["p".to_owned(), "q".to_owned()])]
        );
    }

    #[test]
    fn reports_a_file_that_is_not_toml() {
        let entries = read_keymap_entries("not toml");

        assert_eq!(entries.problems.len(), 1);
        assert!(entries.chords_by_action.is_empty());
    }

    #[test]
    fn a_new_file_starts_from_the_explained_starter() {
        let saved = keymap_toml_with(None, &wanting(&[(Action::Rate5, &["z"])]), spelled_alike);

        assert!(saved.starts_with("# PhotoRig keyboard shortcuts."));
        assert!(saved.ends_with("[actions]\nrate5 = [\"z\"]\n"));
        assert_eq!(
            read_keymap_entries(&saved).chords_by_action,
            [(Action::Rate5, vec!["z".to_owned()])]
        );
    }

    #[test]
    fn changes_only_the_lines_that_differ_and_keeps_comments_and_unknown_actions() {
        let existing = "\
# mine
[actions]
# tagging
toggle_tag = [ \"p\" ]   # left hand
teleport = [\"x\"]
rate5 = [\"z\"]
";
        let saved = keymap_toml_with(
            Some(existing),
            &wanting(&[(Action::ToggleTag, &["p"]), (Action::Rate4, &["y"])]),
            spelled_alike,
        );

        assert_eq!(
            saved,
            "\
# mine
[actions]
# tagging
toggle_tag = [ \"p\" ]   # left hand
teleport = [\"x\"]
rate4 = [\"y\"]
"
        );
    }

    #[test]
    fn writes_an_unbound_action_as_an_empty_list() {
        let saved = keymap_toml_with(
            Some("[actions]\n"),
            &wanting(&[(Action::ShowShortcuts, &[])]),
            spelled_alike,
        );

        assert_eq!(saved, "[actions]\nshow_shortcuts = []\n");
    }

    #[test]
    fn moves_old_bindings_into_the_actions_table() {
        let saved = keymap_toml_with(
            Some("[bindings]\n\"p\" = \"toggle_tag\"\n"),
            &wanting(&[(Action::ToggleTag, &["p"])]),
            spelled_alike,
        );

        assert_eq!(saved, "[actions]\ntoggle_tag = [\"p\"]\n");
    }

    #[test]
    fn replaces_a_file_that_is_not_toml_with_the_starter() {
        let saved = keymap_toml_with(Some("not toml"), &BTreeMap::new(), spelled_alike);

        assert_eq!(saved, starter_keymap_toml());
    }
}
