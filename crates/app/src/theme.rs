//! The one place colours, sizes and type are decided; views read from here.
//!
//! PLAN.md "Design: OpenCode Desktop style, monochrome" is the brief, and the values come from
//! its reference mockups: Rune's OpenCode theme with grey surfaces and a white accent.

use std::sync::LazyLock;

use cull_core::ColorLabel;
use rune::color::hex;
use rune::{Color, TextStyle};
use rune_kit::{KeybindMetrics, Kit, SegmentedMetrics};

pub use rune_theme_opencode::{FAMILIES, FONTS};

/// Grey with next to no tint; colour is left to the photos and the label dots.
pub struct Colors {
    /// Under everything: the window and the left sidebar.
    pub base: Color,
    /// The raised sheet holding all content.
    pub sheet: Color,
    /// Fields, placeholders and selected rows.
    pub raised: Color,
    pub hover: Color,
    /// Hairlines.
    pub line: Color,
    pub line_strong: Color,
    /// Text, and the only accent: outlines, filled tags, progress.
    pub text: Color,
    pub muted: Color,
    pub dim: Color,
}

pub fn colors() -> &'static Colors {
    static COLORS: LazyLock<Colors> = LazyLock::new(|| {
        let c = |code: &str| hex(code).expect("a valid colour");
        Colors {
            base: c("#0a0a0b"),
            sheet: c("#161617"),
            raised: c("#202022"),
            hover: c("#262628"),
            line: c("#242426"),
            line_strong: c("#2f2f32"),
            text: c("#ededed"),
            muted: c("#a0a0a3"),
            dim: c("#6a6a6e"),
        }
    });
    &COLORS
}

/// The kit every `rune-kit` component is built with.
pub fn kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut kit = rune_theme_opencode::kit(true).clone();
        let c = colors();
        kit.c.page = c.base;
        kit.c.bg_base = c.sheet;
        kit.c.bg_deep = c.base;
        kit.c.layer_01 = c.raised;
        kit.c.layer_02 = c.hover;
        // Keybind chips: a bordered well.
        kit.c.layer_03 = c.base;
        kit.metrics.keybind = Some(KeybindMetrics {
            height: size::KEYCAP,
            radius: size::KEYCAP_RADIUS,
            border_width: size::HAIRLINE,
            border_color: c.line,
            label: type_::KEYCAP,
            ..KeybindMetrics::kit(&kit)
        });
        kit.metrics.segmented = Some(SegmentedMetrics {
            height: size::SEGMENTED,
            padding_x: size::SEGMENT_PAD,
            radius: size::SEGMENTED_RADIUS,
            inset: size::SEGMENT_INSET,
            gap: size::SEGMENT_INSET,
        });
        kit.c.text_base = c.text;
        kit.c.text_muted = c.muted;
        kit.c.text_faint = c.dim;
        kit.c.icon_base = c.text;
        kit.c.icon_muted = c.muted;
        kit.c.icon_faint = c.dim;
        kit.c.border_muted = c.line;
        kit.c.border_base = c.line_strong;
        // White replaces the theme's accent.
        kit.c.bg_accent = c.text;
        kit.c.text_accent = c.text;
        kit.c.icon_accent = c.text;
        kit.c.border_focus = c.text;
        kit
    });
    &KIT
}

/// The view switcher: a well on the base colour with the chosen segment raised in it.
pub fn segmented_kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut kit = kit().clone();
        let c = colors();
        kit.c.layer_01 = c.base;
        kit.c.bg_base = c.hover;
        kit.c.border_base = c.line;
        kit.c.border_strong = Color::TRANSPARENT;
        kit
    });
    &KIT
}

pub mod size {
    /// The sheet's distance from the window edge.
    pub const INSET: f32 = 8.0;
    pub const SHEET_RADIUS: f32 = 12.0;
    pub const SIDEBAR: f32 = 232.0;
    pub const INSPECTOR: f32 = 330.0;
    pub const HEADER: f32 = 50.0;
    pub const FOOTER: f32 = 34.0;
    /// Left and right padding of the sheet's rows and body.
    pub const SHEET_PAD: f32 = 18.0;
    pub const HAIRLINE: f32 = 1.0;

    pub const NAV_ROW: f32 = 32.0;
    pub const NAV_RADIUS: f32 = 7.0;
    pub const ICON: f32 = 16.0;
    pub const PROGRESS: f32 = 2.0;

    /// Grid cells are at least this wide; they stretch to fill the row.
    pub const CELL_MIN: f32 = 150.0;
    pub const GAP_X: f32 = 16.0;
    pub const GAP_Y: f32 = 20.0;
    pub const GRID_TOP: f32 = 8.0;
    pub const CAPTION: f32 = 15.0;
    pub const CAPTION_GAP: f32 = 7.0;
    pub const OUTLINE: f32 = 2.0;
    pub const OUTLINE_OFFSET: f32 = 3.0;
    pub const DOT: f32 = 7.0;
    pub const TAG: f32 = 12.0;
    pub const TAG_RADIUS: f32 = 3.0;
    pub const TAG_BORDER: f32 = 1.5;
    pub const IMAGE_RADIUS: f32 = 2.0;
    pub const PLACEHOLDER_RADIUS: f32 = 4.0;
    /// Shown in a grid cell until its picture covers it.
    pub const PLACEHOLDER: f32 = 20.0;

    pub const STRIP: f32 = 86.0;
    pub const STRIP_GAP: f32 = 6.0;
    pub const STRIP_THUMB: (f32, f32) = (90.0, 60.0);
    pub const STRIP_DIMMED: f32 = 0.42;

    pub const FIELD: f32 = 30.0;
    pub const FIELD_RADIUS: f32 = 7.0;
    pub const BOX_RADIUS: f32 = 9.0;
    pub const CHIP: f32 = 24.0;
    pub const CHIP_RADIUS: f32 = 6.0;
    pub const KV_KEY: f32 = 70.0;

    pub const KEYCAP: f32 = 17.0;
    pub const KEYCAP_RADIUS: f32 = 4.0;
    pub const SEGMENTED: f32 = 30.0;
    pub const SEGMENTED_RADIUS: f32 = 8.0;
    pub const SEGMENT_PAD: f32 = 11.0;
    pub const SEGMENT_INSET: f32 = 2.0;
}

pub mod space {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const S: f32 = 6.0;
    pub const M: f32 = 8.0;
    pub const L: f32 = 10.0;
    pub const XL: f32 = 16.0;
    pub const XXL: f32 = 18.0;
}

/// Inter for text; IBM Plex Mono for filenames, counts and times. Tabular figures throughout.
pub mod type_ {
    use super::TextStyle;

    const fn sans(size: f32) -> TextStyle {
        TextStyle::new(size, 400.0).features("'tnum' 1")
    }

    pub const CRUMB: TextStyle = sans(14.0);
    pub const BODY: TextStyle = sans(13.0);
    pub const SECONDARY: TextStyle = sans(12.0);
    pub const SMALL: TextStyle = sans(11.5);
    pub const CAPTION_BOX: TextStyle = sans(13.0).lh(20.0);
    pub const STARS: TextStyle = sans(10.0).tracking(1.0);
    pub const MONO: TextStyle = sans(11.0).mono();
    pub const MONO_BODY: TextStyle = sans(12.0).mono();
    pub const KEYCAP: TextStyle = sans(10.0).mono().lh(11.0);
}

/// The one place besides the photos where hue appears.
pub fn label(label: ColorLabel) -> Color {
    let code = match label {
        ColorLabel::Red => "#c45a55",
        ColorLabel::Yellow => "#c2a04c",
        ColorLabel::Green => "#6fa572",
        ColorLabel::Blue => "#5d86b8",
        ColorLabel::Purple => "#8f73b5",
    };
    hex(code).expect("a valid colour")
}
