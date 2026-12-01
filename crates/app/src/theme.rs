//! The one place colours, sizes and type are decided. Views read from here; PLAN.md
//! ("Design: clean and stylish") is the brief.

use std::sync::LazyLock;

use cull_core::ColorLabel;
use rune::{Color, TextStyle, oklch};
use rune_kit::{Kit, PaletteSeed};

/// The spacing scale.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
}

pub mod size {
    pub const TOP_BAR: f32 = 44.0;
    pub const HAIRLINE: f32 = 1.0;
    /// Cells are at least this wide; they stretch to fill the row.
    pub const CELL_MIN: f32 = 184.0;
    /// Space left and right of the grid, outside the cells' own gutters.
    pub const GRID_PAD: f32 = super::space::S;
    /// The caption row under a cell's picture.
    pub const CAPTION: f32 = 24.0;
    /// The accent ring around the selected cell.
    pub const RING: f32 = 2.0;
    pub const LABEL_DOT: f32 = 8.0;
    pub const TAG: f32 = 16.0;
    /// Shown in a cell until its picture covers it.
    pub const PLACEHOLDER: f32 = 20.0;
}

/// The type scale, all with tabular numerals so counts don't jitter.
pub mod type_ {
    use super::TextStyle;

    const fn style(size: f32, weight: f32) -> TextStyle {
        TextStyle::new(size, weight).features("'tnum' 1")
    }

    pub const CAPTION: TextStyle = style(11.0, 450.0);
    pub const LABEL: TextStyle = style(12.0, 450.0);
    pub const TITLE: TextStyle = style(13.0, 600.0);
    pub const HEADING: TextStyle = style(15.0, 600.0);
}

/// Neutral greys (no chroma) and one accent.
pub fn kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut kit = Kit::from_palette(PaletteSeed {
            bg: oklch(0.228, 0.0, 0.0),
            fg: oklch(0.93, 0.0, 0.0),
            accent: oklch(0.68, 0.14, 255.0),
        });
        kit.c.border_focus = kit.c.bg_accent;
        kit.radius.sm = 4.0;
        kit.radius.md = 6.0;
        kit
    });
    &KIT
}

/// The fill of a colour label's dot: with the tag, the only hues besides the accent.
pub fn label(label: ColorLabel) -> Color {
    let hue = match label {
        ColorLabel::Red => 27.0,
        ColorLabel::Yellow => 90.0,
        ColorLabel::Green => 150.0,
        ColorLabel::Blue => 245.0,
        ColorLabel::Purple => 310.0,
    };
    oklch(0.70, 0.15, hue)
}

pub fn label_name(label: ColorLabel) -> &'static str {
    match label {
        ColorLabel::Red => "Red",
        ColorLabel::Yellow => "Yellow",
        ColorLabel::Green => "Green",
        ColorLabel::Blue => "Blue",
        ColorLabel::Purple => "Purple",
    }
}
