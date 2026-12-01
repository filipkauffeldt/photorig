//! The window: sidebar on the base, and one raised sheet with a header, the body (grid or
//! single view, with the inspector) and a footer.

mod grid;
mod inspector;
mod sidebar;
mod single;

use cull_core::{Action, ColorLabel};
use rune::{Cx, El, Tx, col, el, icon, row, spacer, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Keybind, SegmentedControl};
use rune_theme_opencode::icons;

use crate::state::State;
use crate::theme::{self, colors, kit, size, space, type_};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let mut window = row()
        .w_full()
        .h_full()
        .fill(colors().base)
        .py(size::INSET)
        .pr(size::INSET);
    window = if s.panels {
        window.child(sidebar::sidebar(s))
    } else {
        window.pl(size::INSET)
    };
    window.child(sheet(s, cx.env().scale))
}

fn sheet(s: &State, scale: f32) -> El {
    let c = colors();
    let main = if s.loupe_open {
        single::single(s, scale)
    } else {
        grid::grid(s)
    };
    let mut body = row().w_full().grow(1.0).min_h(0.0).child(main);
    if s.panels {
        body = body
            .child(el().w(size::HAIRLINE).h_full().fill(c.line))
            .child(inspector::inspector(s));
    }
    col()
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .fill(c.sheet)
        .border(size::HAIRLINE, c.line)
        .radius(size::SHEET_RADIUS)
        .child(header(s))
        .child(body)
        .child(footer(s))
}

fn header(s: &State) -> El {
    let c = colors();
    let k = kit();
    // Filtering and sorting are placeholders until their package.
    let pill = |label: &'static str, on: bool| {
        let ink = if on { c.text } else { c.muted };
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Regular)
            .pressed(on)
            .label_with(move |style, _| text(label).font(style).color(ink))
            .build(k)
    };
    let dots = Button::new("Labels")
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label_with(|_, _| {
            row()
                .gap(space::S)
                .center_y()
                .children([ColorLabel::Red, ColorLabel::Yellow, ColorLabel::Green].map(label_dot))
        })
        .build(k);
    let views = SegmentedControl::new(
        &["Grid", "Single", "Compare"],
        Some(usize::from(s.loupe_open)),
    )
    .label("View")
    .fit()
    .on_pick(|s: &mut State, picked, tx: &mut Tx| {
        tx.instant();
        // Compare is not built yet.
        match picked {
            0 => s.apply(Action::GridView, tx),
            1 => s.apply(Action::SingleView, tx),
            _ => false,
        };
    })
    .build(theme::segmented_kit());

    row()
        .key("header")
        .w_full()
        .h(size::HEADER)
        .px(size::SHEET_PAD)
        .gap(space::L)
        .center_y()
        .child(text("Library").font(type_::CRUMB).color(c.muted))
        .child(text("/").font(type_::CRUMB).color(c.dim))
        .child(
            text(s.title.clone())
                .font(type_::CRUMB)
                .color(c.text)
                .truncate(),
        )
        .child(spacer())
        .child(pill("All", true))
        .child(pill("Tagged", false))
        .child(pill("★ 3+", false))
        .child(dots)
        .child(pill("Capture time", false))
        .child(views)
}

fn footer(s: &State) -> El {
    let c = colors();
    let tagged = s.records.iter().filter(|r| r.tagged).count();
    let counts = format!(
        "{} photos · {} tagged · {} selected",
        thousands(s.len()),
        thousands(tagged),
        usize::from(!s.records.is_empty())
    );
    let mut footer = row()
        .key("footer")
        .w_full()
        .h(size::FOOTER)
        .px(size::SHEET_PAD)
        .gap(space::XL)
        .center_y()
        .child(icon(&icons::FOLDER, size::ICON).color(c.dim))
        .child(
            text(s.path.clone())
                .font(type_::SECONDARY)
                .color(c.dim)
                .truncate(),
        )
        .child(spacer());
    for warning in &s.keys.warnings {
        footer = footer.child(
            text(format!("Keymap: {warning}"))
                .font(type_::SECONDARY)
                .color(c.text)
                .truncate(),
        );
    }
    footer = footer.child(text(counts).font(type_::MONO).color(c.dim));
    if let Some(chord) = s.keys.label(Action::TogglePanels) {
        let verb = if s.panels { "hides" } else { "shows" };
        footer = footer.child(
            text(format!("{chord} {verb} panels"))
                .font(type_::SECONDARY)
                .color(c.dim),
        );
    }
    footer
}

/// A chip showing the chord bound to `action`, if one is.
fn chord_chip(s: &State, action: Action) -> Option<El> {
    let chord = s.keys.label(action)?;
    Some(Keybind::new(&[chord]).keep_case().build(kit()))
}

/// An element covering its parent.
fn cover() -> El {
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
}

fn label_dot(label: ColorLabel) -> El {
    el().size(size::DOT, size::DOT)
        .radius(size::DOT / 2.0)
        .fill(theme::label(label))
}

/// The square at the end of a caption: filled when tagged.
fn tag_square(tagged: bool) -> El {
    let c = colors();
    let square = el().size(size::TAG, size::TAG).radius(size::TAG_RADIUS);
    if tagged {
        square.fill(c.text)
    } else {
        square.border(size::TAG_BORDER, c.dim)
    }
}

/// Five stars, the rated ones brighter.
fn stars(rating: u8) -> El {
    let c = colors();
    let star = |count: u8, color| {
        text("★".repeat(usize::from(count)))
            .font(type_::STARS)
            .color(color)
    };
    row()
        .child(star(rating, c.muted))
        .child(star(5 - rating.min(5), c.line_strong))
}

/// `12345` as `12,345`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_group_by_thousands() {
        assert_eq!(
            [0, 999, 1000, 10_000, 1_234_567].map(thousands),
            ["0", "999", "1,000", "10,000", "1,234,567"]
        );
    }
}
