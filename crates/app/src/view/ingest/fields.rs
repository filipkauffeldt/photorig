use std::path::Path;

use rune::{El, TextEdit, Tx, col, el, row, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, SegmentedControl, Switch, TextInput,
};
use rune_theme_opencode::icons;

use super::super::name_cut::cut_name;
use crate::ingest::{IngestState, first_file_landing_line, free_space_note};
use crate::settings::{IngestFileTypes, IngestLocks, NameKind, Settings};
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

pub(crate) fn ingest_fields(state: &State) -> El {
    let defaults = &state.settings.ingest;
    let locked = state.ingest.ingest_settings_are_locked();
    col()
        .w_full()
        .gap(space::XXS)
        .child(field_row(
            "Destination",
            path_choice(
                state,
                defaults.destination.as_deref(),
                IngestPath::Destination,
                None,
                free_space_label(
                    &state.settings,
                    &state.ingest,
                    IngestPath::Destination,
                    defaults.destination.as_deref(),
                ),
                locked,
            ),
        ))
        .child(field_row(
            "Backup",
            path_choice(
                state,
                defaults.backup.as_deref(),
                IngestPath::Backup,
                defaults.backup.as_ref().map(|_| "Remove backup"),
                free_space_label(
                    &state.settings,
                    &state.ingest,
                    IngestPath::Backup,
                    defaults.backup.as_deref(),
                ),
                locked,
            ),
        ))
        .child(subfolder_rows(state, locked))
        .child(field_row(
            "Rename",
            rename_row(&state.settings, &state.ingest, locked),
        ))
        .child(field_row("Types", file_types_choice(&state.settings)))
        .child(field_row("Lock", locks_choice(&state.settings)))
        .child(field_row(
            "Rated only",
            rated_only_switch(&state.settings, locked),
        ))
        .child(field_row(
            "Skip ingested",
            skip_row(&state.settings, locked),
        ))
        .child(field_row("Template", template_choice(state, locked)))
        .child(field_row("Verify", verify_switch(&state.settings, locked)))
        .child(field_row(
            "Eject when done",
            eject_when_done_switch(&state.settings),
        ))
}

fn subfolder_rows(state: &State, locked: bool) -> El {
    let landing = first_file_landing_line(state).map(|line| {
        row()
            .key("landing-line")
            .w_full()
            .pl(size::SETTINGS_LABEL + space::L)
            .child(
                text(line)
                    .min_w(0.0)
                    .truncate()
                    .font(type_::MONO)
                    .color(colors().dim),
            )
    });
    col()
        .w_full()
        .child(field_row(
            "Subfolder",
            folder_template(&state.ingest, locked),
        ))
        .children(landing)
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

fn free_space_label(
    settings: &Settings,
    ingest: &IngestState,
    which: IngestPath,
    folder: Option<&Path>,
) -> Option<El> {
    let available = *ingest.free_space.get(folder?)?;
    let needed = ingest.amount_to_copy(settings).map(|amount| match which {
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

fn rename_row(settings: &Settings, ingest: &IngestState, locked: bool) -> El {
    let switch = Switch::new(settings.ingest.rename)
        .label("Rename")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_rename();
    };
    let switch = lockable_switch("rename-toggle", switch, toggle, locked);
    let template = match settings.ingest.rename {
        true => file_name_template(ingest, locked),
        false => el().grow(1.0).min_w(0.0),
    };
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(switch)
        .child(template)
}

fn file_types_choice(settings: &Settings) -> El {
    let selected = FILE_TYPES
        .iter()
        .position(|&file_types| file_types == settings.ingest.file_types);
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

fn locks_choice(settings: &Settings) -> El {
    let selected = LOCKS
        .iter()
        .position(|&locks| locks == settings.ingest.locks);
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

fn rated_only_switch(settings: &Settings, locked: bool) -> El {
    let switch = Switch::new(settings.ingest.rated_only)
        .label("Rated only")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_rated_only();
    };
    lockable_switch("rated-only", switch, toggle, locked)
}

fn skip_row(settings: &Settings, locked: bool) -> El {
    let disabled = locked || !settings.ingest.skip_ingested;
    let label = text("Copy missing files")
        .font(type_::BODY)
        .color(if disabled {
            colors().line_dim
        } else {
            colors().muted
        });
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::L)
        .center_y()
        .child(skip_ingested_switch(settings, locked))
        .child(el().pl(space::XXL).child(label))
        .child(copy_missing_switch(settings, disabled))
}

fn skip_ingested_switch(settings: &Settings, locked: bool) -> El {
    let switch = Switch::new(settings.ingest.skip_ingested)
        .label("Skip ingested")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_skip();
    };
    lockable_switch("skip-ingested", switch, toggle, locked)
}

fn copy_missing_switch(settings: &Settings, disabled: bool) -> El {
    let switch = Switch::new(settings.ingest.copy_missing)
        .label("Copy missing files")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_copy_missing();
    };
    lockable_switch("copy-missing", switch, toggle, disabled)
}

fn template_choice(state: &State, locked: bool) -> El {
    let applies = state.settings.ingest.apply_template;
    let switch = Switch::new(applies).label("Apply template").hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_template();
    };
    let switch = lockable_switch("apply-template", switch, toggle, locked);
    let chosen = state.settings.metadata_template.as_ref();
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

fn verify_switch(settings: &Settings, locked: bool) -> El {
    let switch = Switch::new(settings.ingest.verify)
        .label("Verify")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_ingest_verify();
    };
    lockable_switch("verify", switch, toggle, locked)
}

fn eject_when_done_switch(settings: &Settings) -> El {
    let switch = Switch::new(settings.ingest.eject_when_done)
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
