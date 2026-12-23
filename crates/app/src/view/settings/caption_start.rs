use rune::{El, TextEdit, Tx, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant, SegmentedControl, TextInput};
use rune_theme_opencode::icons;

use super::{setting_row, unlabelled_row};
use crate::metadata::{CaptionPreview, CaptionStartRule, RuleKind};
use crate::state::{ProblemSource, SettingsWindow, State};
use crate::theme::{self, colors, kit, size, type_};
use crate::view::problem::problem_line;
use crate::view::stops::{segment_stops, typing_stop};

const KINDS: [RuleKind; 2] = [RuleKind::Text, RuleKind::Pattern];

pub(super) fn caption_start_settings(state: &State, window: &SettingsWindow) -> Vec<El> {
    let mut rows = vec![setting_row("Caption start", add_rule_button())];
    let rules = state.settings.caption_start.in_order();
    let inputs = &window.caption_start_inputs;
    for (position, (rule, input)) in rules.iter().zip(inputs).enumerate() {
        rows.push(rule_row(position, rule.kind(), input));
        rows.extend(problem_row(position, rule));
    }
    rows.extend(state.caption_start_preview().map(preview_row));
    rows
}

fn add_rule_button() -> El {
    let add = Button::new("Add")
        .variant(ButtonVariant::Neutral)
        .on_press(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.add_caption_start_rule();
        })
        .build(kit())
        .key("caption-start-add");
    row().grow(1.0).center_y().child(spacer()).child(add)
}

fn rule_row(position: usize, kind: RuleKind, input: &TextEdit) -> El {
    let remove = IconButton::new(&icons::CLOSE_SMALL)
        .variant(IconButtonVariant::Ghost)
        .label("Remove rule")
        .on_press(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.remove_caption_start_rule(position);
        })
        .build(kit())
        .key(format!("caption-rule-remove{position}"));
    unlabelled_row()
        .child(kind_choice(position, kind))
        .child(value_field(position, input))
        .child(remove)
}

fn kind_choice(position: usize, kind: RuleKind) -> El {
    let selected = KINDS.iter().position(|&candidate| candidate == kind);
    let labels = ["Text", "Pattern"];
    let control = SegmentedControl::new(&labels, selected)
        .label("Rule kind")
        .fit();
    let key = format!("caption-rule-kind{position}");
    let pick = move |state: &mut State, picked: usize, transaction: &mut Tx| {
        transaction.instant();
        if let Some(&kind) = KINDS.get(picked) {
            state.choose_caption_start_kind(position, kind);
        }
    };
    let control = segment_stops(control, &key, labels.len(), pick).build(theme::segmented_kit());
    el().key(key).child(control)
}

fn value_field(position: usize, input: &TextEdit) -> El {
    let field = TextInput::new(input)
        .label("Caption start")
        .text_style(type_::MONO)
        .width(None)
        .on_edit_opt(move |state: &mut State| {
            state
                .overlay
                .settings_window_mut()
                .and_then(|window| window.caption_start_inputs.get_mut(position))
        })
        .on_change(move |state: &mut State, _: &mut Tx| {
            state.adopt_typed_caption_start_value(position);
        })
        .build(kit());
    typing_stop(&format!("caption-rule-value{position}"), field)
        .grow(1.0)
        .min_w(0.0)
}

fn problem_row(position: usize, rule: &CaptionStartRule) -> Option<El> {
    let problem = rule.problem()?;
    let summary = text(problem.summary.clone())
        .font(type_::SECONDARY)
        .color(colors().text);
    let line = problem_line(summary, &problem, ProblemSource::CaptionStartRule(position));
    Some(unlabelled_row().child(line))
}

fn preview_row(preview: CaptionPreview) -> El {
    let skipped = (!preview.skipped.is_empty()).then(|| {
        preview_text(preview.skipped, "caption-start-skipped")
            .shrink()
            .color(colors().dim)
    });
    let caret = el()
        .w(size::PREVIEW_CARET.0)
        .h(size::PREVIEW_CARET.1)
        .fill(colors().text);
    let rest = preview_text(preview.rest, "caption-start-rest")
        .grow(1.0)
        .color(colors().text);
    let line = row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .children(skipped)
        .child(caret)
        .child(rest);
    unlabelled_row().key("caption-start-preview").child(line)
}

fn preview_text(shown: String, key: &'static str) -> El {
    text(shown).key(key).min_w(0.0).truncate().font(type_::MONO)
}
