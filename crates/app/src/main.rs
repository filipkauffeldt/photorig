//! The Rune desktop UI. Placeholder until wave 1 package D lands.

use rune::tok::{self, type_};
use rune::{AppSpec, Cx, El, col, text};

#[derive(Default)]
struct State;

fn view(_: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    col()
        .w_full()
        .h_full()
        .center()
        .fill(t.bg)
        .child(text("culling experiment").font(type_::TITLE).color(t.text))
}

fn main() {
    rune::run(AppSpec::new(
        "Culling Experiment",
        (1280.0, 800.0),
        State::default,
        view,
    ));
}
