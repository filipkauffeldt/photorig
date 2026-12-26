use photorig_transfer::{DestinationPreset, Protocol, TrustProblem, fingerprint_in_groups};
use rune::{Color, El, ScrollSpec, Tx, col, el, row, spacer, text};
use rune_kit::{
    Button, ButtonVariant, IconButton, IconButtonVariant, NumberField, SegmentedControl, Switch,
    TextInput,
};
use rune_theme_opencode::icons;

use super::setting_row;
use crate::state::{
    ConnectionTest, DraftSlot, ProblemSource, SettingsWindow, SignInChoice, State, UploadsUi,
};
use crate::theme::{self, colors, kit, size, space, type_};
use crate::view::chips::chip;
use crate::view::overlay_scroll::overlay_scrolled;
use crate::view::problem::problem_line;
use crate::view::send_options::{group_title, if_exists_row, operations_rows, transmit_rows};
use crate::view::stops::{segment_stops, switch_stop, typing_stop};

const GROUP_LENGTH: usize = 4;
const GROUPS_PER_ROW: usize = 8;
const PROTOCOLS: [Protocol; 3] = [Protocol::Ftp, Protocol::Ftps, Protocol::Sftp];
const SIGN_INS: [SignInChoice; 3] = [
    SignInChoice::Password,
    SignInChoice::KeyFile,
    SignInChoice::SshAgent,
];

pub(super) fn upload_settings(uploads_ui: &UploadsUi, window: &SettingsWindow) -> El {
    overlay_scrolled(
        col()
            .key("upload-settings")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .gap(space::M)
            .pr(space::M)
            .child(setting_row("Destinations", add_preset_button()))
            .children(
                uploads_ui
                    .presets()
                    .presets
                    .iter()
                    .enumerate()
                    .map(|(position, preset)| preset_row(window, position, preset)),
            )
            .children(editor(window)),
    )
}

fn add_preset_button() -> El {
    let add = Button::new("Add")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.start_new_preset();
        })
        .build(kit())
        .key("preset-add");
    row().grow(1.0).center_y().child(spacer()).child(add)
}

fn preset_row(window: &SettingsWindow, position: usize, preset: &DestinationPreset) -> El {
    let editing_this =
        window.upload.editing && window.upload.draft.original_name.as_deref() == Some(&preset.name);
    let remove = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Remove preset")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_preset(position);
        })
        .build(kit())
        .key(format!("preset-remove{position}"));
    let edit = IconButton::new(&icons::PENCIL_LINE)
        .variant(IconButtonVariant::Ghost)
        .label("Edit preset")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.start_editing_preset(position);
        })
        .build(kit())
        .key(format!("preset-edit{position}"));
    let ink = match editing_this {
        true => colors().text,
        false => colors().dim,
    };
    row()
        .key(format!("preset{position}"))
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::L)
        .center_y()
        .child(
            text(preset.name.clone())
                .font(type_::BODY)
                .color(colors().text),
        )
        .child(address_with_badges(preset, ink))
        .child(edit)
        .child(remove)
}

fn address_with_badges(preset: &DestinationPreset, ink: Color) -> El {
    let address = text(preset_address(preset))
        .shrink()
        .min_w(0.0)
        .truncate()
        .font(type_::MONO)
        .color(ink);
    let badges = [
        (preset.default_destination, "Default"),
        (preset.auto_send_tagged, "Auto"),
        (preset.include_xmp_sidecar, "XMP"),
    ];
    let badges = badges
        .into_iter()
        .filter(|(shown, _)| *shown)
        .map(|(_, name)| chip(name, Vec::new()));
    row()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::S)
        .center_y()
        .child(address)
        .children(badges)
}

fn preset_address(preset: &DestinationPreset) -> String {
    let protocol = match preset.protocol {
        Protocol::Ftp => "ftp",
        Protocol::Ftps => "ftps",
        Protocol::Sftp => "sftp",
    };
    format!("{protocol}://{}", preset.host)
}

fn editor(window: &SettingsWindow) -> Option<El> {
    if !window.upload.editing {
        return None;
    }
    let options = &window.upload.draft.options;
    Some(
        col()
            .key("preset-editor")
            .w_full()
            .pt(space::XL)
            .gap(space::M)
            .child(group_title("Destination"))
            .child(setting_row("Name", name_field(window)))
            .child(setting_row("Default destination", default_switch(window)))
            .child(setting_row("Protocol", protocol_choice(window)))
            .child(setting_row("Host", host_field(window)))
            .child(setting_row("Port", port_field(window)))
            .child(setting_row("User", user_field(window)))
            .children(sign_in_rows(window))
            .child(setting_row("Directory", directory_field(window)))
            .child(setting_row("Passive", passive_switch(window)))
            .child(setting_row("Auto-send tagged", auto_send_switch(window)))
            .child(setting_row("XMP sidecar", sidecar_switch(window)))
            .children(pinned_row(window))
            .child(test_row(window))
            .children(trust_block(window))
            .child(if_exists_row(options, DraftSlot::PresetEditor))
            .child(group_title("Transmit"))
            .children(transmit_rows(options, DraftSlot::PresetEditor))
            .child(group_title("Operations"))
            .children(operations_rows(options, DraftSlot::PresetEditor))
            .child(editor_buttons()),
    )
}

fn name_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.upload.draft.name)
        .label("Name")
        .placeholder("Name")
        .width(None)
        .on_edit_opt(|state: &mut State| state.preset_draft_mut().map(|draft| &mut draft.name))
        .build(kit());
    typing_stop("preset-name", input).grow(1.0).min_w(0.0)
}

fn host_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.upload.draft.host)
        .label("Host")
        .placeholder("ftp.example")
        .width(None)
        .on_edit_opt(|state: &mut State| state.preset_draft_mut().map(|draft| &mut draft.host))
        .build(kit());
    typing_stop("preset-host", input).grow(1.0).min_w(0.0)
}

fn user_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.upload.draft.user)
        .label("User")
        .placeholder("User")
        .width(None)
        .on_edit_opt(|state: &mut State| state.preset_draft_mut().map(|draft| &mut draft.user))
        .build(kit());
    typing_stop("preset-user", input).grow(1.0).min_w(0.0)
}

fn password_field(window: &SettingsWindow) -> El {
    let editing_existing = window.upload.draft.original_name.is_some();
    let input = TextInput::new(&window.upload.draft.password)
        .label("Password")
        .placeholder(if editing_existing {
            "unchanged"
        } else {
            "required"
        })
        .secure()
        .width(None)
        .on_edit_opt(|state: &mut State| state.preset_draft_mut().map(|draft| &mut draft.password))
        .build(kit());
    typing_stop("preset-password", input).grow(1.0).min_w(0.0)
}

fn sign_in_rows(window: &SettingsWindow) -> Vec<El> {
    let draft = &window.upload.draft;
    let choice = (draft.protocol == Protocol::Sftp)
        .then(|| setting_row("Sign-in", sign_in_choice(window)).key("preset-sign-in-row"));
    let fields = match draft.sign_in() {
        SignInChoice::Password => {
            vec![setting_row("Password", password_field(window)).key("preset-password-row")]
        }
        SignInChoice::KeyFile => vec![
            setting_row("Key file", key_file_field(window)).key("preset-key-file-row"),
            setting_row("Passphrase", passphrase_field(window)).key("preset-passphrase-row"),
        ],
        SignInChoice::SshAgent => Vec::new(),
    };
    choice.into_iter().chain(fields).collect()
}

fn sign_in_choice(window: &SettingsWindow) -> El {
    let sign_in = window.upload.draft.sign_in();
    let selected = SIGN_INS.iter().position(|&offered| offered == sign_in);
    let labels = ["Password", "Key file", "SSH agent"];
    let control = SegmentedControl::new(&labels, selected)
        .label("Sign-in")
        .fit();
    segment_stops(control, "preset-sign-in", labels.len(), pick_sign_in)
        .build(theme::segmented_kit())
}

fn pick_sign_in(state: &mut State, picked: usize, transaction: &mut Tx) {
    transaction.instant();
    if let Some(&sign_in) = SIGN_INS.get(picked) {
        state.set_preset_sign_in(sign_in);
    }
}

fn passphrase_field(window: &SettingsWindow) -> El {
    let editing_existing = window.upload.draft.original_name.is_some();
    let input = TextInput::new(&window.upload.draft.passphrase)
        .label("Passphrase")
        .placeholder(if editing_existing {
            "unchanged"
        } else {
            "optional"
        })
        .secure()
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state.preset_draft_mut().map(|draft| &mut draft.passphrase)
        })
        .build(kit());
    typing_stop("preset-passphrase", input).grow(1.0).min_w(0.0)
}

fn key_file_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.upload.draft.key_file)
        .label("Key file")
        .placeholder("~/.ssh/id_ed25519")
        .width(None)
        .on_edit_opt(|state: &mut State| state.preset_draft_mut().map(|draft| &mut draft.key_file))
        .build(kit());
    typing_stop("preset-key-file", input).grow(1.0).min_w(0.0)
}

fn directory_field(window: &SettingsWindow) -> El {
    let input = TextInput::new(&window.upload.draft.remote_directory)
        .label("Remote directory")
        .placeholder("/incoming")
        .width(None)
        .on_edit_opt(|state: &mut State| {
            state
                .preset_draft_mut()
                .map(|draft| &mut draft.remote_directory)
        })
        .build(kit());
    typing_stop("preset-directory", input).grow(1.0).min_w(0.0)
}

fn port_field(window: &SettingsWindow) -> El {
    let input = NumberField::new(&window.upload.draft.port)
        .label("Port")
        .placeholder("default")
        .integer()
        .min(1.0)
        .max(65_535.0)
        .width(None)
        .on_edit_opt(|state: &mut State| state.preset_draft_mut().map(|draft| &mut draft.port))
        .build(kit());
    typing_stop("preset-port", input).grow(1.0).min_w(0.0)
}

fn protocol_choice(window: &SettingsWindow) -> El {
    let selected = PROTOCOLS
        .iter()
        .position(|&protocol| protocol == window.upload.draft.protocol);
    let labels = ["FTP", "FTPS", "SFTP"];
    let control = SegmentedControl::new(&labels, selected)
        .label("Protocol")
        .fit();
    segment_stops(control, "preset-protocol", labels.len(), pick_protocol)
        .build(theme::segmented_kit())
}

fn pick_protocol(state: &mut State, picked: usize, transaction: &mut Tx) {
    transaction.instant();
    if let Some(&protocol) = PROTOCOLS.get(picked) {
        state.set_preset_protocol(protocol);
    }
}

fn passive_switch(window: &SettingsWindow) -> El {
    let switch = Switch::new(window.upload.draft.passive_mode)
        .label("Passive mode")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_preset_passive_mode();
    };
    switch_stop("preset-passive", switch, toggle)
}

fn auto_send_switch(window: &SettingsWindow) -> El {
    let switch = Switch::new(window.upload.draft.auto_send_tagged)
        .label("Auto-send tagged")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_preset_auto_send();
    };
    switch_stop("preset-auto-send", switch, toggle)
}

fn sidecar_switch(window: &SettingsWindow) -> El {
    let switch = Switch::new(window.upload.draft.include_xmp_sidecar)
        .label("XMP sidecar")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_preset_sidecar();
    };
    switch_stop("preset-sidecar", switch, toggle)
}

fn default_switch(window: &SettingsWindow) -> El {
    let switch = Switch::new(window.upload.draft.default_destination)
        .label("Default destination")
        .hide_label();
    let toggle = |state: &mut State, transaction: &mut Tx| {
        transaction.instant();
        state.toggle_preset_default();
    };
    switch_stop("preset-default", switch, toggle)
}

fn test_row(window: &SettingsWindow) -> El {
    let test = match window.upload.draft.test {
        ConnectionTest::Running => Button::new("Test")
            .variant(ButtonVariant::Neutral)
            .disabled(true),
        _ => Button::new("Test")
            .variant(ButtonVariant::Neutral)
            .on_press(|state: &mut State, transaction: &mut Tx| {
                transaction.instant();
                state.test_preset_connection();
            }),
    }
    .build(kit())
    .key("preset-test");
    row()
        .w_full()
        .min_h(size::SETTINGS_ROW)
        .gap(space::M)
        .center_y()
        .child(test)
        .child(test_result(window))
}

fn test_result(window: &SettingsWindow) -> El {
    match &window.upload.draft.test {
        ConnectionTest::Idle => el(),
        ConnectionTest::Running => test_result_text("testing…", colors().dim),
        ConnectionTest::Connected(_) => test_result_text("connected", colors().text),
        ConnectionTest::Untrusted(prompt) => {
            test_result_text(trust_headline(prompt.problem), colors().text)
        }
        ConnectionTest::Failed(problem) => problem_line(
            test_result_text(&problem.summary, colors().text),
            problem,
            ProblemSource::ConnectionTest,
        ),
    }
}

fn test_result_text(shown: &str, ink: Color) -> El {
    text(shown.to_owned())
        .key("preset-test-result")
        .min_w(0.0)
        .truncate()
        .font(type_::BODY)
        .color(ink)
}

fn trust_headline(problem: TrustProblem) -> &'static str {
    match problem {
        TrustProblem::CertificateNotTrusted => "Certificate not trusted",
        TrustProblem::CertificateChanged => "Certificate changed",
        TrustProblem::HostKeyNotTrusted => "Host key not trusted",
        TrustProblem::HostKeyChanged => "Host key changed",
    }
}

fn pinned_row(window: &SettingsWindow) -> Option<El> {
    let draft = &window.upload.draft;
    let is_pinned = draft.protocol == Protocol::Ftps && draft.pinned_certificate.is_some();
    if !is_pinned {
        return None;
    }
    let forget = Button::new("Forget")
        .variant(ButtonVariant::Ghost)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.forget_pinned_certificate();
        })
        .build(kit())
        .key("preset-forget-pin");
    let pinned = row()
        .grow(1.0)
        .center_y()
        .child(text("Pinned").font(type_::BODY).color(colors().text))
        .child(spacer())
        .child(forget);
    Some(setting_row("Certificate", pinned))
}

fn trust_block(window: &SettingsWindow) -> Option<El> {
    let (identity, trusting) = match &window.upload.draft.test {
        ConnectionTest::Untrusted(prompt) => (&prompt.identity, true),
        ConnectionTest::Connected(Some(host_key)) => (host_key, false),
        _ => return None,
    };
    let fingerprint = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::XXS)
        .children(
            fingerprint_rows(&identity.fingerprint)
                .into_iter()
                .map(|line| text(line).font(type_::BODY).color(colors().text)),
        )
        .children(identity_detail("Subject", identity.subject.as_deref()))
        .children(identity_detail("Issuer", identity.issuer.as_deref()));
    let label = match trusting {
        true => "Fingerprint",
        false => "Host key",
    };
    let trust = trusting.then(trust_button);
    Some(
        col()
            .key("preset-identity")
            .w_full()
            .gap(space::M)
            .child(
                row()
                    .w_full()
                    .gap(space::L)
                    .child(
                        el().w(size::SETTINGS_LABEL)
                            .child(text(label).font(type_::BODY).color(colors().muted)),
                    )
                    .child(fingerprint),
            )
            .children(trust.map(|button| row().w_full().child(spacer()).child(button))),
    )
}

fn identity_detail(label: &'static str, value: Option<&str>) -> Option<El> {
    value.map(|value| {
        row()
            .gap(space::M)
            .child(text(label).font(type_::BODY).color(colors().muted))
            .child(
                text(value.to_owned())
                    .min_w(0.0)
                    .truncate()
                    .font(type_::BODY)
                    .color(colors().text),
            )
    })
}

fn trust_button() -> El {
    let trust = Button::new("Trust")
        .variant(ButtonVariant::Contrast)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.trust_the_shown_identity();
        })
        .build(kit());
    trust.key("preset-trust")
}

fn fingerprint_rows(fingerprint: &str) -> Vec<String> {
    let digits = fingerprint
        .split_once(':')
        .map_or(fingerprint, |(_, rest)| rest);
    let groups = fingerprint_in_groups(digits, GROUP_LENGTH);
    groups
        .chunks(GROUPS_PER_ROW)
        .map(|row_of_groups| row_of_groups.join(" "))
        .collect()
}

fn editor_buttons() -> El {
    let save = Button::new("Save")
        .variant(ButtonVariant::Contrast)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.save_preset_draft();
        })
        .build(kit())
        .key("preset-save");
    let cancel = Button::new("Cancel")
        .variant(ButtonVariant::Ghost)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.cancel_preset_draft();
        })
        .build(kit())
        .key("preset-cancel");
    row()
        .w_full()
        .gap(space::M)
        .center_y()
        .child(spacer())
        .child(cancel)
        .child(save)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hex_fingerprint_reads_in_two_rows_of_eight_groups_of_four() {
        let fingerprint = "a3f5c9e1b2d4f607".repeat(4);

        let rows = fingerprint_rows(&fingerprint);

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], "a3f5 c9e1 b2d4 f607 a3f5 c9e1 b2d4 f607");
    }

    #[test]
    fn a_host_key_fingerprint_drops_its_algorithm_prefix_and_reads_in_groups() {
        let rows = fingerprint_rows("SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG");

        assert_eq!(rows[0], "abcd efgh ijkl mnop qrst uvwx yz01 2345");
        assert_eq!(rows[1], "6789 ABCD EFG");
    }
}
