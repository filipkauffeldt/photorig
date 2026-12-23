use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

use crate::strip_geometry::StripMetrics;
use crate::theme::size;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelEdge {
    Sidebar,
    Metadata,
    Filmstrip,
}

impl PanelEdge {
    pub(crate) fn default_length(self) -> f32 {
        match self {
            PanelEdge::Sidebar => size::SIDEBAR,
            PanelEdge::Metadata => size::INSPECTOR,
            PanelEdge::Filmstrip => size::STRIP,
        }
    }

    pub(crate) fn lengths(self) -> RangeInclusive<f32> {
        match self {
            PanelEdge::Sidebar => size::SIDEBAR_LENGTHS,
            PanelEdge::Metadata => size::INSPECTOR_LENGTHS,
            PanelEdge::Filmstrip => size::STRIP_LENGTHS,
        }
    }

    pub(crate) fn clamped(self, length: f32) -> f32 {
        let lengths = self.lengths();
        match length.is_finite() {
            true => length.clamp(*lengths.start(), *lengths.end()),
            false => self.default_length(),
        }
    }

    pub(crate) fn length_after_dragging(self, start: f32, (dx, dy): (f32, f32)) -> f32 {
        match self {
            PanelEdge::Sidebar => start + dx,
            PanelEdge::Metadata => start - dx,
            PanelEdge::Filmstrip => start - dy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Panels {
    pub(crate) sidebar: bool,
    pub(crate) metadata: bool,
    sidebar_width: f32,
    metadata_width: f32,
    filmstrip_height: f32,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            sidebar: true,
            metadata: true,
            sidebar_width: PanelEdge::Sidebar.default_length(),
            metadata_width: PanelEdge::Metadata.default_length(),
            filmstrip_height: PanelEdge::Filmstrip.default_length(),
        }
    }
}

impl Panels {
    pub(crate) fn with_the_filmstrip_off_its_old_default(mut self) -> Self {
        if self.filmstrip_height == size::STRIP_BEFORE_DENSER {
            self.set_length(PanelEdge::Filmstrip, PanelEdge::Filmstrip.default_length());
        }
        self
    }

    pub(crate) fn toggle_both(&mut self) {
        let show = !self.sidebar && !self.metadata;
        self.sidebar = show;
        self.metadata = show;
    }

    pub(crate) fn filmstrip_metrics(&self) -> StripMetrics {
        StripMetrics::for_length(self.length_of(PanelEdge::Filmstrip))
    }

    pub(crate) fn length_of(&self, edge: PanelEdge) -> f32 {
        let stored = match edge {
            PanelEdge::Sidebar => self.sidebar_width,
            PanelEdge::Metadata => self.metadata_width,
            PanelEdge::Filmstrip => self.filmstrip_height,
        };
        edge.clamped(stored)
    }

    pub(crate) fn set_length(&mut self, edge: PanelEdge, length: f32) {
        let length = edge.clamped(length);
        match edge {
            PanelEdge::Sidebar => self.sidebar_width = length,
            PanelEdge::Metadata => self.metadata_width = length,
            PanelEdge::Filmstrip => self.filmstrip_height = length,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_sizes_round_trip_and_wild_values_are_pulled_into_range() {
        let mut panels = Panels::default();
        panels.set_length(PanelEdge::Sidebar, 300.0);
        panels.set_length(PanelEdge::Metadata, 5000.0);
        panels.set_length(PanelEdge::Filmstrip, -3.0);

        let read_back: Panels = toml::from_str(&toml::to_string(&panels).unwrap()).unwrap();

        assert_eq!(read_back.length_of(PanelEdge::Sidebar), 300.0);
        assert_eq!(
            read_back.length_of(PanelEdge::Metadata),
            *PanelEdge::Metadata.lengths().end()
        );
        assert_eq!(
            read_back.length_of(PanelEdge::Filmstrip),
            *PanelEdge::Filmstrip.lengths().start()
        );
        let hand_edited: Panels =
            toml::from_str("sidebar_width = 1.0\nmetadata_width = nan\n").unwrap();
        assert_eq!(
            hand_edited.length_of(PanelEdge::Sidebar),
            *PanelEdge::Sidebar.lengths().start()
        );
        assert_eq!(
            hand_edited.length_of(PanelEdge::Metadata),
            PanelEdge::Metadata.default_length()
        );
    }

    #[test]
    fn only_a_filmstrip_left_at_the_old_default_moves_to_the_new_one() {
        let loaded = |height: f32| {
            let panels: Panels = toml::from_str(&format!("filmstrip_height = {height}\n")).unwrap();
            (panels.with_the_filmstrip_off_its_old_default()).length_of(PanelEdge::Filmstrip)
        };

        assert_eq!(loaded(122.0), PanelEdge::Filmstrip.default_length());
        assert_eq!(loaded(150.0), 150.0);
    }

    #[test]
    fn dragging_grows_a_sidebar_to_the_right_and_the_others_toward_the_pointer() {
        assert_eq!(
            PanelEdge::Sidebar.length_after_dragging(200.0, (30.0, 5.0)),
            230.0
        );
        assert_eq!(
            PanelEdge::Metadata.length_after_dragging(300.0, (30.0, 5.0)),
            270.0
        );
        assert_eq!(
            PanelEdge::Filmstrip.length_after_dragging(120.0, (30.0, -40.0)),
            160.0
        );
    }
}
