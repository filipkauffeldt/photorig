use photorig_transfer::IfExists;
use rune::{El, TextStyle, Tx, el, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, IconButton, IconButtonVariant, NumberField,
    SegmentedControl, Slider, Switch, TextInput,
};
use rune_theme_opencode::icons;

use super::resize_control::{ResizeControl, ResizeTarget, resize_control};
use super::stops::{segment_stops, switch_stop, typing_stop};
use super::watermark_control::watermark_rows;
use crate::send::{LOWEST_JPEG_QUALITY, PairedFiles, SIZE_LIMIT_MEGABYTES, Transmit};
use crate::state::{DraftSlot, SendOptionsDraft, State};
use crate::template_name::template_name;
use crate::theme::{self, colors, kit, size, space, type_};

const IF_EXISTS: [IfExists; 3] = [IfExists::Replace, IfExists::Skip, IfExists::RenameUniquely];
const TRANSMITS: [Transmit; 2] = [Transmit::Original, Transmit::SavedAsJpeg];
const PAIRED_FILES: [PairedFiles; 3] = [
    PairedFiles::Both,
    PairedFiles::RawOnly,
    PairedFiles::JpegOnly,
];

pub(super) fn labelled_row(name: &'static str, control: El) -> El {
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

pub(super) fn videos_row(unchanged: &'static str, key: &'static str) -> El {
    let line = text(unchanged)
        .key(key)
        .font(type_::BODY)
        .color(colors().muted);
    labelled_row("Videos", line)
}

pub(super) fn size_row(line: String, key: &'static str) -> El {
    let line = text(line)
        .key(key)
        .grow(1.0)
        .min_w(0.0)
        .wrap()
        .font(type_::BODY)
        .color(colors().muted);
    labelled_row("Size", line)
}

pub(super) fn group_title(name: &'static str) -> El {
    row()
        .w_full()
        .pt(space::M)
        .child(text(name).font(type_::SECONDARY).color(colors().dim))
}

pub(super) fn if_exists_row(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let selected = IF_EXISTS
        .iter()
        .position(|&choice| choice == draft.if_exists);
    let labels = ["Replace", "Skip", "Rename"];
    let control = SegmentedControl::new(&labels, selected)
        .label("If the file exists")
        .fit();
    let pick = move |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&choice) = IF_EXISTS.get(picked)
            && let Some(draft) = state.send_draft_mut(slot)
        {
            draft.if_exists = choice;
        }
    };
    let control = segment_stops(control, "send-if-exists", labels.len(), pick)
        .build(theme::segmented_kit())
        .key("send-if-exists");
    labelled_row("If it exists", control)
}

pub(super) fn transmit_rows(draft: &SendOptionsDraft, slot: DraftSlot) -> Vec<El> {
    let mut rows = vec![labelled_row("Send as", transmit_choice(draft, slot))];
    if draft.transmit == Transmit::SavedAsJpeg {
        rows.push(labelled_row("Quality", quality_slider(draft, slot)));
        rows.push(labelled_row("Size limit", size_limit_control(draft, slot)));
    }
    rows.push(labelled_row("RAW + JPEG", paired_choice(draft, slot)));
    rows.push(labelled_row(
        "Voice memos",
        switch(
            "Send voice memos",
            "send-memos",
            draft.voice_memos,
            slot,
            |draft| draft.voice_memos = !draft.voice_memos,
        ),
    ));
    rows
}

pub(super) fn operations_rows(draft: &SendOptionsDraft, slot: DraftSlot) -> Vec<El> {
    let mut rows = Vec::new();
    if draft.transmit == Transmit::SavedAsJpeg {
        rows.push(labelled_row(
            "Crop",
            switch(
                "Apply the crop",
                "send-crop",
                draft.apply_crop,
                slot,
                |draft| draft.apply_crop = !draft.apply_crop,
            ),
        ));
        rows.push(labelled_row("Resize", resize_field(draft, slot)));
        rows.push(labelled_row(
            "Convert to sRGB",
            switch(
                "Convert to sRGB",
                "send-srgb",
                draft.convert_to_srgb,
                slot,
                |draft| draft.convert_to_srgb = !draft.convert_to_srgb,
            ),
        ));
        rows.extend(watermark_rows(draft, slot));
    }
    rows.push(labelled_row("Template", template_control(draft, slot)));
    rows.push(labelled_row("Rename", rename_control(draft, slot)));
    rows.push(labelled_row("Save copy", copy_control(draft, slot)));
    rows.push(labelled_row("Upload log", log_control(draft, slot)));
    rows
}

fn transmit_choice(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let selected = TRANSMITS
        .iter()
        .position(|&choice| choice == draft.transmit);
    let labels = ["Original", "JPEG"];
    let control = SegmentedControl::new(&labels, selected)
        .label("Send as")
        .fit();
    let pick = move |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&choice) = TRANSMITS.get(picked)
            && let Some(draft) = state.send_draft_mut(slot)
        {
            draft.transmit = choice;
        }
    };
    segment_stops(control, "send-transmit", labels.len(), pick)
        .build(theme::segmented_kit())
        .key("send-transmit")
}

fn paired_choice(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let selected = PAIRED_FILES
        .iter()
        .position(|&choice| choice == draft.paired_files);
    let labels = ["Both", "RAW", "JPEG"];
    let control = SegmentedControl::new(&labels, selected)
        .label("RAW + JPEG")
        .fit();
    let pick = move |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&choice) = PAIRED_FILES.get(picked)
            && let Some(draft) = state.send_draft_mut(slot)
        {
            draft.paired_files = choice;
        }
    };
    segment_stops(control, "send-paired", labels.len(), pick)
        .build(theme::segmented_kit())
        .key("send-paired")
}

fn quality_slider(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let slider = Slider::new("send-quality", f32::from(draft.jpeg_quality))
        .range(f32::from(LOWEST_JPEG_QUALITY)..=100.0)
        .step(1.0)
        .width(size::QUALITY_SLIDER)
        .control_size(ControlSize::Mini)
        .label("JPEG quality")
        .hide_label()
        .value_text(draft.jpeg_quality.to_string())
        .on_change_tx(move |state: &mut State, quality, _, transaction: &mut Tx| {
            transaction.instant();
            if let Some(draft) = state.send_draft_mut(slot) {
                draft.set_quality(quality);
            }
        })
        .build(kit());
    row()
        .grow(1.0)
        .gap(space::L)
        .center_y()
        .child(slider)
        .child(
            text(draft.jpeg_quality.to_string())
                .font(type_::MONO)
                .color(colors().muted),
        )
}

fn size_limit_control(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let toggle = switch(
        "Limit file size",
        "send-limit-toggle",
        draft.limit_size,
        slot,
        SendOptionsDraft::toggle_size_limit,
    );
    let field = draft.limit_size.then(|| {
        let input = NumberField::new(&draft.size_limit)
            .label("Size limit")
            .min(*SIZE_LIMIT_MEGABYTES.start())
            .max(*SIZE_LIMIT_MEGABYTES.end())
            .decimals(1)
            .suffix("MB")
            .width(Some(size::LIMIT_FIELD))
            .on_edit_opt(move |state: &mut State| {
                state
                    .send_draft_mut(slot)
                    .map(|draft| &mut draft.size_limit)
            })
            .build(kit());
        typing_stop("send-limit", input)
    });
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::L)
        .center_y()
        .child(toggle)
        .children(field)
}

fn resize_field(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    resize_control(ResizeControl {
        choice: &draft.resize,
        edit: ResizeTarget::Send(slot),
        toggle_key: "send-resize-toggle",
        field_key: "send-resize",
    })
}

fn template_control(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let chosen = draft
        .metadata_template
        .as_ref()
        .map(|path| template_name(path));
    path_control(
        PathControl {
            chosen,
            font: type_::SECONDARY,
            choose_key: "send-template",
            clear_key: "send-template-clear",
            label: "Template",
        },
        move |state: &mut State, transaction: &mut Tx| {
            state.choose_send_template(slot, transaction)
        },
        move |state: &mut State| {
            if let Some(draft) = state.send_draft_mut(slot) {
                draft.clear_template();
            }
        },
    )
}

fn log_control(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let chosen = draft
        .upload_log_folder
        .as_ref()
        .map(|folder| photorig_core::path::display_path(folder));
    path_control(
        PathControl {
            chosen,
            font: type_::MONO,
            choose_key: "send-log",
            clear_key: "send-log-clear",
            label: "Upload log folder",
        },
        move |state: &mut State, transaction: &mut Tx| {
            state.choose_send_log_folder(slot, transaction)
        },
        move |state: &mut State| {
            if let Some(draft) = state.send_draft_mut(slot) {
                draft.clear_log_folder();
            }
        },
    )
}

pub(super) struct PathControl {
    pub(super) chosen: Option<String>,
    pub(super) font: TextStyle,
    pub(super) choose_key: &'static str,
    pub(super) clear_key: &'static str,
    pub(super) label: &'static str,
}

pub(super) fn path_control(
    control: PathControl,
    choose: impl Fn(&mut State, &mut Tx) + 'static,
    clear: impl Fn(&mut State) + 'static,
) -> El {
    let shown = control.chosen.is_some();
    let button = Button::new(if shown { "Change" } else { "Choose" })
        .variant(ButtonVariant::Neutral)
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            choose(state, transaction);
        })
        .build(kit())
        .key(control.choose_key);
    let name = control.chosen.map(|name| {
        text(name)
            .grow(1.0)
            .min_w(0.0)
            .truncate()
            .font(control.font)
            .color(colors().muted)
    });
    let remove = shown.then(|| {
        let remove = IconButton::new(&icons::CLOSE_SMALL)
            .variant(IconButtonVariant::Ghost)
            .label(format!("Remove {}", control.label.to_lowercase()))
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                clear(state);
            })
            .build(kit());
        remove.key(control.clear_key)
    });
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .children(name)
        .child(button)
        .children(remove)
}

fn rename_control(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let input = TextInput::new(&draft.rename)
        .label("Rename template")
        .placeholder("{filenamebase}")
        .width(None)
        .on_edit_opt(move |state: &mut State| {
            state.send_draft_mut(slot).map(|draft| &mut draft.rename)
        })
        .build(kit());
    let name = typing_stop("send-rename", input).grow(1.0).min_w(0.0);
    let next = draft.names_with_a_sequence().then(|| {
        let field = NumberField::new(&draft.next_sequence)
            .label("Next number")
            .integer()
            .min(0.0)
            .max(999_999.0)
            .width(Some(size::SEQUENCE_FIELD))
            .on_edit_opt(move |state: &mut State| {
                state
                    .send_draft_mut(slot)
                    .map(|draft| &mut draft.next_sequence)
            })
            .build(kit());
        typing_stop("send-sequence", field)
    });
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(name)
        .children(next)
}

fn copy_control(draft: &SendOptionsDraft, slot: DraftSlot) -> El {
    let toggle = switch(
        "Save a copy",
        "send-copy-toggle",
        draft.save_copy,
        slot,
        |draft| draft.save_copy = !draft.save_copy,
    );
    let folder = draft.save_copy.then(|| {
        let input = TextInput::new(&draft.save_copy_folder)
            .label("Copy folder")
            .placeholder("sent")
            .width(None)
            .on_edit_opt(move |state: &mut State| {
                state
                    .send_draft_mut(slot)
                    .map(|draft| &mut draft.save_copy_folder)
            })
            .build(kit());
        typing_stop("send-copy-folder", input).grow(1.0).min_w(0.0)
    });
    let choose = draft.save_copy.then(|| {
        let choose = Button::new("Choose")
            .variant(ButtonVariant::Neutral)
            .on_press(move |state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.choose_send_copy_folder(slot, transaction);
            })
            .build(kit());
        choose.key("send-copy-choose")
    });
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::M)
        .center_y()
        .child(toggle)
        .children(folder)
        .children(choose)
}

pub(super) fn switch(
    label: &'static str,
    key: &'static str,
    on: bool,
    slot: DraftSlot,
    toggle: fn(&mut SendOptionsDraft),
) -> El {
    let switch = Switch::new(on).label(label).hide_label();
    let toggle = move |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        if let Some(draft) = state.send_draft_mut(slot) {
            toggle(draft);
        }
    };
    switch_stop(key, switch, toggle)
}
