use rune::{El, Span, Tx, col, el, row, spacer, text};
use rune_kit::{Button, ButtonVariant, Checkbox, SegmentedControl, TextInput};

use crate::metadata::{Excerpt, FindIn};
use crate::state::{FindOverview, FindPreview, State};
use crate::theme::{colors, field_kit, kit, segmented_kit, size, space, type_};

pub(super) const FIND_SHEET: &str = "find-sheet";

pub(super) fn find_replace_sheet(state: &State) -> El {
    let overview = state.find_overview();
    col()
        .key(FIND_SHEET)
        .w(size::FIND_DIALOG)
        .px(space::XXL)
        .py(space::L)
        .gap(space::M)
        .fill(colors().sheet)
        .border(size::HAIRLINE, colors().line_strong)
        .radius(size::SHEET_RADIUS)
        .pin(
            Some(size::INSET + space::M),
            None,
            None,
            Some(size::FOOTER + size::INSET + space::M),
        )
        .child(super::dialog_header("Find and replace", "close-find"))
        .child(labelled("Find", find_input(state)))
        .child(labelled("Replace", replacement_input(state)))
        .child(labelled("In", scope_choice(state)))
        .child(labelled("", options(state)))
        .child(labelled("Scope", scope_line(&overview)))
        .children(overview.preview.as_ref().map(current_match))
        .child(buttons(&overview))
}

fn labelled(label: &'static str, control: El) -> El {
    row()
        .w_full()
        .gap(space::L)
        .center_y()
        .child(
            el().w(size::FIND_LABEL)
                .child(text(label).font(type_::BODY).color(colors().muted)),
        )
        .child(el().grow(1.0).min_w(0.0).child(control))
}

fn find_input(state: &State) -> El {
    TextInput::new(&state.find_replace.find)
        .label("Find")
        .width(None)
        .on_edit(|state: &mut State| &mut state.find_replace.find)
        .on_change(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.find_inputs_changed(transaction);
        })
        .build(field_kit())
        .key("find-text")
}

fn replacement_input(state: &State) -> El {
    TextInput::new(&state.find_replace.replacement)
        .label("Replace")
        .width(None)
        .on_edit(|state: &mut State| &mut state.find_replace.replacement)
        .on_change(|_: &mut State, transaction: &mut Tx| transaction.instant())
        .build(field_kit())
        .key("replace-text")
}

fn scope_choice(state: &State) -> El {
    let labels: Vec<&str> = FindIn::CHOICES
        .iter()
        .map(|choice| choice.label())
        .collect();
    let chosen = FindIn::CHOICES
        .iter()
        .position(|&choice| choice == state.find_replace.scope);
    SegmentedControl::new(&labels, chosen)
        .label("Search in")
        .fit()
        .on_pick(|state: &mut State, picked, transaction: &mut Tx| {
            transaction.instant();
            state.find_replace.scope = FindIn::CHOICES[picked];
            state.find_inputs_changed(transaction);
        })
        .build(segmented_kit())
}

fn options(state: &State) -> El {
    let match_case = Checkbox::new(state.find_replace.match_case)
        .label("Match case")
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.find_replace.match_case = !state.find_replace.match_case;
            state.find_inputs_changed(transaction);
        })
        .build(kit())
        .key("find-match-case");
    let whole_word = Checkbox::new(state.find_replace.whole_word)
        .label("Whole word")
        .on_toggle_tx(|state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            state.find_replace.whole_word = !state.find_replace.whole_word;
            state.find_inputs_changed(transaction);
        })
        .build(kit())
        .key("find-whole-word");
    row()
        .gap(space::XXL)
        .center_y()
        .child(match_case)
        .child(whole_word)
}

fn scope_line(overview: &FindOverview) -> El {
    text(overview.scope_line.clone())
        .key("find-scope")
        .font(type_::MONO)
        .color(colors().muted)
}

fn current_match(preview: &FindPreview) -> El {
    let heading = row()
        .gap(space::S)
        .center_y()
        .child(
            text(preview.file_name.clone())
                .font(type_::MONO)
                .color(colors().text),
        )
        .child(
            text(format!("· match {} of {}", preview.number, preview.total))
                .font(type_::MONO)
                .color(colors().muted),
        );
    col()
        .key("find-current")
        .w_full()
        .gap(space::S)
        .child(el().w_full().h(size::HAIRLINE).fill(colors().line))
        .child(heading)
        .child(excerpt_line(&preview.found, colors().found, colors().text))
        .child(
            row()
                .w_full()
                .gap(space::S)
                .child(text("→").font(type_::SECONDARY).color(colors().dim))
                .child(excerpt_line(
                    &preview.replaced,
                    colors().text,
                    colors().base,
                )),
        )
}

fn excerpt_line(excerpt: &Excerpt, background: rune::Color, ink: rune::Color) -> El {
    let highlight = Span::new(excerpt.highlight.start, excerpt.highlight.end)
        .bg(background, 2.0)
        .color(ink);
    text(excerpt.text.clone())
        .grow(1.0)
        .min_w(0.0)
        .truncate()
        .font(type_::SECONDARY)
        .color(colors().muted)
        .spans(vec![highlight])
}

fn buttons(overview: &FindOverview) -> El {
    let active = overview.has_a_match();
    let find_next = acting_when(
        Button::new("Find next").variant(ButtonVariant::Neutral),
        active,
        |state, transaction| state.find_next_match(transaction),
    )
    .key("find-next");
    let replace = acting_when(
        Button::new("Replace").variant(ButtonVariant::Neutral),
        active,
        |state, transaction| state.replace_current_match(transaction),
    )
    .key("find-replace");
    let replace_all = acting_when(
        Button::new("Replace all").variant(ButtonVariant::Contrast),
        active,
        |state, _| state.replace_every_match(),
    )
    .key("find-replace-all");
    row()
        .w_full()
        .h(size::SETTINGS_ROW)
        .gap(space::M)
        .center_y()
        .child(find_next)
        .child(spacer())
        .child(replace)
        .child(replace_all)
}

fn acting_when(button: Button, active: bool, act: fn(&mut State, &mut Tx)) -> El {
    let button = match active {
        true => button.on_press_tx(move |state: &mut State, transaction: &mut Tx| {
            transaction.instant();
            act(state, transaction);
        }),
        false => button,
    };
    button
        .build(kit())
        .opacity(if active { 1.0 } else { size::DISABLED })
}
