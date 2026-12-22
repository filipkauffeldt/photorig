use rune::{Color, Cursor, Drag, El, Phase, Tx, el};

use super::marks::cover;
use crate::settings::PanelEdge;
use crate::state::State;
use crate::theme::{colors, size};

pub(super) fn resize_handle(edge: PanelEdge) -> El {
    let (key, label, cursor) = match edge {
        PanelEdge::Sidebar => ("resize-sidebar", "Resize sidebar", Cursor::ResizeColumn),
        PanelEdge::Metadata => ("resize-metadata", "Resize metadata", Cursor::ResizeColumn),
        PanelEdge::Filmstrip => ("resize-filmstrip", "Resize filmstrip", Cursor::ResizeRow),
    };
    let handle = match edge {
        PanelEdge::Filmstrip => el().w_full().h(size::HANDLE),
        PanelEdge::Sidebar | PanelEdge::Metadata => el().w(size::HANDLE).h_full(),
    };
    handle
        .key(key)
        .role("separator")
        .label(label)
        .cursor(cursor)
        .hover_group()
        .child(hairline(edge, resting_color(edge)).group_opacity(1.0, 0.0))
        .child(hairline(edge, colors().muted).group_opacity(0.0, 1.0))
        .on_drag(
            move |state: &mut State, drag: &mut Drag, transaction: &mut Tx| {
                transaction.instant();
                state.drag_panel_edge(edge, drag);
            },
        )
}

fn resting_color(edge: PanelEdge) -> Color {
    match edge {
        PanelEdge::Sidebar => Color::TRANSPARENT,
        PanelEdge::Metadata | PanelEdge::Filmstrip => colors().line,
    }
}

fn hairline(edge: PanelEdge, color: Color) -> El {
    let line = match edge {
        PanelEdge::Filmstrip => el().w_full().h(size::HAIRLINE),
        PanelEdge::Sidebar | PanelEdge::Metadata => el().w(size::HAIRLINE).h_full(),
    };
    let area = match edge {
        PanelEdge::Sidebar => cover().py(size::SHEET_RADIUS),
        PanelEdge::Metadata | PanelEdge::Filmstrip => cover(),
    };
    area.center().child(line.fill(color))
}

impl State {
    fn drag_panel_edge(&mut self, edge: PanelEdge, drag: &mut Drag) {
        let is_double_click = drag.clicks >= 2;
        match drag.phase {
            Phase::Down if is_double_click => self.reset_panel(edge),
            Phase::Down => drag.data = self.settings.panels.length_of(edge),
            Phase::Move if !is_double_click => {
                let dragged = edge.length_after_dragging(drag.data, (drag.dx, drag.dy));
                self.resize_panel(edge, dragged);
            }
            Phase::Move => {}
            Phase::Up => self.keep_panel_sizes(),
        }
    }
}
