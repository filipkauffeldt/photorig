use std::path::Path;

use rune::{Color, El, TextEdit, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, SegmentedControl, Switch, TextInput,
};
use rune_theme_opencode::icons;

use super::super::name_cut::cut_name;
use crate::ingest::{IngestFileTypes, IngestLocks, IngestOptions};
use crate::ingest::{IngestState, first_file_landing_line, free_space_note};
use crate::settings::{NameKind, Settings};
use crate::state::{IngestPath, State};
use crate::template_name::template_name;
use crate::theme::{self, colors, kit, size, space, switch_kit, type_};
use crate::view::stops::{segment_stops, switch_stop, typing_stop};

const FILE_TYPES: [IngestFileTypes; 3] = [
    IngestFileTypes::Raw,
    IngestFileTypes::Jpeg,
    IngestFileTypes::All,
];
const LOCKS: [IngestLocks; 3] = [IngestLocks::Locked, IngestLocks::Unlocked, IngestLocks::All];

#[derive(Clone, Copy)]
pub(crate) enum TypesAndLock {
    SharedRow,
    OwnRows,
}

pub(crate) fn ingest_fields(state: &State, types_and_lock: TypesAndLock) -> El {
    let locked = state.ingest.settings_are_locked();
    col()
        .w_full()
        .gap(space::S)
        .child(group("Where", where_rows(state, locked)))
        .child(group(
            "Which files",
            which_files_rows(&state.ingest.options, types_and_lock, locked),
        ))
        .child(group("After copying", after_copying_rows(state, locked)))
}

fn group(heading: &'static str, rows: impl IntoIterator<Item = El>) -> El {
    let line = el().w_full().h(size::HAIRLINE).fill(colors().line);
    let heading = text(heading).font(type_::SECONDARY).color(colors().dim);
    col()
        .w_full()
        .gap(space::XXS)
        .child(line)
        .child(el().pt(space::XS).child(heading))
        .children(rows)
}

fn where_rows(state: &State, locked: bool) -> Vec<El> {
    let options = &state.ingest.options;
    let destination = path_choice(
        state,
        options.destination.as_deref(),
        IngestPath::Destination,
        None,
        free_space_label(
            state,
            IngestPath::Destination,
            options.destination.as_deref(),
        ),
        locked,
    );
    let backup = path_choice(
        state,
        options.backup.as_deref(),
        IngestPath::Backup,
        options.backup.as_ref().map(|_| "Remove backup"),
        free_space_label(state, IngestPath::Backup, options.backup.as_deref()),
        locked,
    );
    vec![
        field_row("Destination", destination),
        field_row("Backup", backup),
        field_row("Subfolder", folder_template(&state.ingest, locked)),
        rename_rows(state, locked),
    ]
}

fn which_files_rows(
    options: &IngestOptions,
    types_and_lock: TypesAndLock,
    locked: bool,
) -> Vec<El> {
    let types = file_types_choice(options);
    let locks = locks_choice(options);
    let types_and_lock_rows = match types_and_lock {
        TypesAndLock::SharedRow => vec![field_row(
            "Types",
            with_second_control(types, "Lock", colors().muted, locks),
        )],
        TypesAndLock::OwnRows => vec![field_row("Types", types), field_row("Lock", locks)],
    };
    let rest = [
        field_row("Rated only", rated_only_switch(options, locked)),
        field_row("Skip ingested", skip_row(options, locked)),
    ];
    types_and_lock_rows.into_iter().chain(rest).collect()
}

fn after_copying_rows(state: &State, locked: bool) -> Vec<El> {
    let options = &state.ingest.options;
    let verify_and_eject = with_second_control(
        verify_switch(options, locked),
        "Eject when done",
        colors().muted,
        eject_when_done_switch(options),
    );
    vec![
        field_row("Template", template_choice(state, locked)),
        field_row("Verify", verify_and_eject),
    ]
}

fn rename_rows(state: &State, locked: bool) -> El {
    let landing = first_file_landing_line(state).map(|line| {
        text(line)
            .key("landing-line")
            .grow(1.0)
            .min_w(0.0)
            .truncate()
            .font(type_::MONO)
            .color(colors().dim)
    });
    let (beside_switch, below_row) = match state.ingest.options.rename {
        true => (file_name_template(&state.ingest, locked), landing),
        false => (landing.unwrap_or_else(|| el().grow(1.0).min_w(0.0)), None),
    };
    let rename = field_row(
        "Rename",
        row()
            .grow(1.0)
            .min_w(0.0)
            .gap(space::M)
            .center_y()
            .child(rename_switch(&state.ingest.options, locked))
            .child(beside_switch),
    );
    let below_row = below_row.map(|line| {
        row()
            .w_full()
            .pl(size::SETTINGS_LABEL + space::L)
            .child(line)
    });
    col().w_full().child(rename).children(below_row)
}

fn field_row(name: &'static str, control: El) -> El {
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::SETTINGS_LABEL)
                .child(text(name).font(type_::BODY).color(colors().muted)),
        )
        .child(control)
}

fn path_choice(
    state: &State,
    path: Option<&Path>,
    which: IngestPath,
    remove_label: Option<&'static str>,
    free_space: Option<El>,
    locked: bool,
) -> El {
    let key = key_of(which);
    let (shown, ink) = match path {
        Some(path) => (shown_path(path, which), colors().text),
        None => ("—".to_owned(), colors().dim),
    };
    let font = match which {
        IngestPath::Template => type_::BODY,
        IngestPath::Destination | IngestPath::Backup => type_::MONO,
    };
    let remove = remove_label.map(|label| {
        let remove = IconButton::new(&icons::CLOSE_SMALL)
            .variant(IconButtonVariant::Ghost)
            .label(label)
            .disabled(locked)
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.set_ingest_path(which, None);
            })
            .build(kit());
        remove.key(format!("{key}-clear"))
    });
    let browse = Button::new("Browse")
        .variant(ButtonVariant::Neutral)
        .disabled(locked)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.choose_ingest_path(which, transaction);
        })
        .build(kit())
        .key(format!("{key}-browse"));
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(
            cut_shown_path(
                text(shown).key(format!("{key}-path")).grow(1.0).min_w(0.0),
                which,
                &state.settings,
            )
            .font(font)
            .color(ink),
        )
        .children(remove)
        .children(free_space)
        .child(browse)
}

fn free_space_label(state: &State, which: IngestPath, folder: Option<&Path>) -> Option<El> {
    let available = *state.ingest.free_space.get(folder?)?;
    let needed = state.ingest.amount_to_copy().map(|amount| match which {
        IngestPath::Backup => amount.backup_bytes,
        IngestPath::Destination | IngestPath::Template => amount.destination_bytes,
    });
    let note = free_space_note(available, needed);
    let ink = match note.warns {
        true => colors().text,
        false => colors().dim,
    };
    let label = text(note.text)
        .key(format!("{}-space", key_of(which)))
        .font(type_::MONO)
        .color(ink);
    Some(label)
}

fn cut_shown_path(shown: El, which: IngestPath, settings: &Settings) -> El {
    match which {
        IngestPath::Template => shown.truncate(),
        IngestPath::Destination | IngestPath::Backup => cut_name(shown, NameKind::Folder, settings),
    }
}

fn shown_path(path: &Path, which: IngestPath) -> String {
    match which {
        IngestPath::Template => template_name(path),
        IngestPath::Destination | IngestPath::Backup => photorig_core::path::display_path(path),
    }
}

fn key_of(which: IngestPath) -> &'static str {
    match which {
        IngestPath::Destination => "destination",
        IngestPath::Backup => "backup",
        IngestPath::Template => "ingest-template",
    }
}

fn folder_template(ingest: &IngestState, locked: bool) -> El {
    template_input(
        "folder-template",
        &ingest.form.folder_template,
        "Subfolder",
        "None",
        locked,
        |state| &mut state.ingest.form.folder_template,
    )
}

fn file_name_template(ingest: &IngestState, locked: bool) -> El {
    template_input(
        "rename-template",
        &ingest.form.file_name_template,
        "Rename",
        "{filename}",
        locked,
        |state| &mut state.ingest.form.file_name_template,
    )
}

fn template_input(
    key: &str,
    edit: &TextEdit,
    label: &'static str,
    placeholder: &'static str,
    locked: bool,
    edited: fn(&mut State) -> &mut TextEdit,
) -> El {
    let input = TextInput::new(edit)
        .label(label)
        .placeholder(placeholder)
        .disabled(locked)
        .width(None)
        .on_edit(edited)
        .on_change(|state: &mut State, _: &mut Tx| state.save_typed_ingest_templates())
        .build(kit());
    typing_stop(key, input).grow(1.0).min_w(0.0)
}

fn rename_switch(options: &IngestOptions, locked: bool) -> El {
    let switch = Switch::new(options.rename).label("Rename").hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_rename();
    };
    lockable_switch("rename-toggle", switch, toggle, locked)
}

fn file_types_choice(options: &IngestOptions) -> El {
    let selected = FILE_TYPES
        .iter()
        .position(|&file_types| file_types == options.file_types);
    let labels = ["RAW", "JPEG", "All"];
    let control = SegmentedControl::new(&labels, selected)
        .label("File types")
        .fit();
    let pick = |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&file_types) = FILE_TYPES.get(picked) {
            state.set_ingest_file_types(file_types);
        }
    };
    segment_stops(control, "ingest-file-types", labels.len(), pick)
        .build(theme::segmented_kit())
        .key("ingest-file-types")
}

fn locks_choice(options: &IngestOptions) -> El {
    let selected = LOCKS.iter().position(|&locks| locks == options.locks);
    let labels = ["Locked", "Unlocked", "All"];
    let control = SegmentedControl::new(&labels, selected)
        .label("Lock state")
        .fit();
    let pick = |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&locks) = LOCKS.get(picked) {
            state.set_ingest_locks(locks);
        }
    };
    segment_stops(control, "ingest-locks", labels.len(), pick)
        .build(theme::segmented_kit())
        .key("ingest-locks")
}

fn rated_only_switch(options: &IngestOptions, locked: bool) -> El {
    let switch = Switch::new(options.rated_only)
        .label("Rated only")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_rated_only();
    };
    lockable_switch("rated-only", switch, toggle, locked)
}

fn with_second_control(first: El, second_name: &'static str, ink: Color, second: El) -> El {
    let name = text(second_name).font(type_::BODY).color(ink);
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::L)
        .center_y()
        .child(first)
        .child(el().pl(space::XXL).child(name))
        .child(second)
}

fn skip_row(options: &IngestOptions, locked: bool) -> El {
    let disabled = locked || !options.skip_ingested;
    let ink = if disabled {
        colors().line_dim
    } else {
        colors().muted
    };
    with_second_control(
        skip_ingested_switch(options, locked),
        "Copy missing files",
        ink,
        copy_missing_switch(options, disabled),
    )
}

fn skip_ingested_switch(options: &IngestOptions, locked: bool) -> El {
    let switch = Switch::new(options.skip_ingested)
        .label("Skip ingested")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_skip();
    };
    lockable_switch("skip-ingested", switch, toggle, locked)
}

fn copy_missing_switch(options: &IngestOptions, disabled: bool) -> El {
    let switch = Switch::new(options.copy_missing)
        .label("Copy missing files")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_copy_missing();
    };
    lockable_switch("copy-missing", switch, toggle, disabled)
}

fn template_choice(state: &State, locked: bool) -> El {
    let applies = state.ingest.options.apply_template;
    let switch = Switch::new(applies).label("Apply template").hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_template();
    };
    let switch = lockable_switch("apply-template", switch, toggle, locked);
    let chosen = state.metadata_tools.active_template_file.as_ref();
    let remove_label = chosen.map(|_| "Clear template");
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::L)
        .center_y()
        .child(switch)
        .child(
            path_choice(
                state,
                chosen.map(|path| path.as_path()),
                IngestPath::Template,
                remove_label,
                None,
                locked,
            )
            .opacity(if applies { 1.0 } else { size::DISABLED }),
        )
}

fn verify_switch(options: &IngestOptions, locked: bool) -> El {
    let switch = Switch::new(options.verify).label("Verify").hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_verify();
    };
    lockable_switch("verify", switch, toggle, locked)
}

fn eject_when_done_switch(options: &IngestOptions) -> El {
    let switch = Switch::new(options.eject_when_done)
        .label("Eject when done")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_eject_when_done();
    };
    switch_stop("eject-when-done", switch, toggle)
}

fn lockable_switch<Toggle>(key: &str, switch: Switch, toggle: Toggle, locked: bool) -> El
where
    Toggle: Fn(&mut State, &mut Tx) + Clone + 'static,
{
    match locked {
        true => switch.disabled(true).build(switch_kit()).key(key),
        false => switch_stop(key, switch, toggle),
    }
}
