use std::sync::LazyLock;

use photorig_core::ColorLabel;
use rune::color::hex;
use rune::{Color, HelpLook, TextStyle};
use rune_kit::{
    BySize, CheckboxColors, FieldMetrics, FocusRingMetrics, KeybindMetrics, Kit, ProgressMetrics,
    ScrollBarStyle, SegmentedMetrics, SwitchLook, SwitchMetrics, TextAreaMetrics,
};

pub(crate) use rune_theme_opencode::{FAMILIES, FONTS};

pub(crate) struct Colors {
    pub(crate) base: Color,
    pub(crate) sheet: Color,
    pub(crate) raised: Color,
    pub(crate) hover: Color,
    pub(crate) line: Color,
    pub(crate) line_strong: Color,
    pub(crate) line_dim: Color,
    pub(crate) text: Color,
    pub(crate) muted: Color,
    pub(crate) dim: Color,
    pub(crate) found: Color,
    pub(crate) scrim: Color,
    pub(crate) crop_line: Color,
    pub(crate) focus_line: Color,
    pub(crate) focus_line_faint: Color,
    pub(crate) peaking: Color,
    pub(crate) histogram_fill: Color,
    pub(crate) histogram_edge: Color,
    pub(crate) scrollbar_thumb: Color,
}

pub(crate) fn colors() -> &'static Colors {
    static COLORS: LazyLock<Colors> = LazyLock::new(|| Colors {
        base: palette_color("#0a0a0b"),
        sheet: palette_color("#161617"),
        raised: palette_color("#202022"),
        hover: palette_color("#262628"),
        line: palette_color("#242426"),
        line_strong: palette_color("#2f2f32"),
        line_dim: palette_color("#6a6a6e"),
        text: palette_color("#ededed"),
        muted: palette_color("#a0a0a3"),
        dim: palette_color("#8e8e92"),
        found: palette_color("#3a3a3d"),
        scrim: palette_color("#000000").alpha(0.55),
        crop_line: palette_color("#ededed").alpha(0.7),
        focus_line: palette_color("#ffffff").alpha(0.95),
        focus_line_faint: palette_color("#ffffff").alpha(0.32),
        peaking: palette_color("#ff2bd6"),
        histogram_fill: palette_color("#ededed").alpha(0.16),
        histogram_edge: palette_color("#ededed").alpha(0.55),
        scrollbar_thumb: palette_color("#525258"),
    });
    &COLORS
}

pub(crate) fn kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(monochrome_opencode_kit);
    &KIT
}

fn monochrome_opencode_kit() -> Kit {
    let mut kit = rune_theme_opencode::kit(true).clone();
    paint_surfaces_and_ink(&mut kit);
    use_white_as_accent(&mut kit);
    shape_keycaps(&mut kit);
    shape_segmented_control(&mut kit);
    shape_focus_rings(&mut kit);
    flatten_progress_bars(&mut kit);
    kit
}

fn shape_focus_rings(kit: &mut Kit) {
    kit.metrics.focus_ring = Some(FocusRingMetrics {
        width: size::KEYS_RING,
        offset: size::KEYS_RING_OFFSET,
    });
}

fn flatten_progress_bars(kit: &mut Kit) {
    kit.metrics.progress = Some(ProgressMetrics {
        height: size::PROGRESS,
        border_width: 0.0,
        track_radius: 0.0,
        fill_radius: 0.0,
    });
}

fn paint_surfaces_and_ink(kit: &mut Kit) {
    let colors = colors();
    kit.c.page = colors.base;
    kit.c.bg_base = colors.sheet;
    kit.c.bg_deep = colors.base;
    kit.c.layer_01 = colors.raised;
    kit.c.layer_02 = colors.hover;
    kit.c.layer_03 = colors.base;
    kit.c.text_base = colors.text;
    kit.c.text_muted = colors.muted;
    kit.c.text_faint = colors.dim;
    kit.c.icon_base = colors.text;
    kit.c.icon_muted = colors.muted;
    kit.c.icon_faint = colors.line_dim;
    kit.c.border_muted = colors.line;
    kit.c.border_base = colors.line_strong;
}

fn use_white_as_accent(kit: &mut Kit) {
    let white = colors().text;
    kit.c.bg_accent = white;
    kit.c.text_accent = white;
    kit.c.icon_accent = white;
    kit.c.border_focus = white;
    kit.c.bg_contrast = white;
    kit.c.text_contrast = colors().base;
    kit.c.icon_contrast = colors().base;
    kit.metrics.checkbox = Some(CheckboxColors {
        fill: white,
        border: white,
        mark: colors().base,
        ..CheckboxColors::kit(kit)
    });
}

fn shape_keycaps(kit: &mut Kit) {
    kit.metrics.keybind = Some(KeybindMetrics {
        height: size::KEYCAP,
        radius: size::KEYCAP_RADIUS,
        border_width: size::HAIRLINE,
        border_color: colors().line,
        label: type_::KEYCAP,
        ..KeybindMetrics::kit(kit)
    });
}

fn shape_segmented_control(kit: &mut Kit) {
    kit.metrics.segmented = Some(SegmentedMetrics {
        height: size::SEGMENTED,
        padding_x: size::SEGMENT_PAD,
        radius: size::SEGMENTED_RADIUS,
        inset: size::SEGMENT_INSET,
        gap: size::SEGMENT_INSET,
    });
}

pub(crate) fn grid_scroll_bar_style(row_pitch: f32) -> ScrollBarStyle {
    monochrome_overlay_scroll_bar()
        .hover_target()
        .row_pitch(row_pitch)
}

pub(crate) fn panel_scroll_bar_style() -> ScrollBarStyle {
    monochrome_overlay_scroll_bar()
}

pub(crate) fn filmstrip_scroll_bar_style() -> ScrollBarStyle {
    // A thicker strip would cover the marks under the frames and swallow their hover.
    monochrome_overlay_scroll_bar()
        .hover_target()
        .horizontal()
        .webkit_parts(
            size::SCROLLBAR_HOVER_WIDTH,
            0.0,
            size::SCROLLBAR_TRACK_INSET,
        )
        .width(size::SCROLLBAR_WIDTH)
        .hover_width(size::SCROLLBAR_HOVER_WIDTH)
}

fn monochrome_overlay_scroll_bar() -> ScrollBarStyle {
    let colors = colors();
    ScrollBarStyle::scroll_view(kit())
        .width(size::SCROLLBAR_WIDTH)
        .hover_width(size::SCROLLBAR_HOVER_WIDTH)
        .min_thumb(size::SCROLLBAR_MIN_THUMB)
        .track_inset(size::SCROLLBAR_TRACK_INSET)
        .hold(size::SCROLLBAR_HOLD)
        .thumb(colors.scrollbar_thumb)
        .thumb_hover(colors.muted)
        .thumb_press(colors.text)
}

pub(crate) fn help_look() -> HelpLook {
    HelpLook::system(true)
        .keycaps(Color::TRANSPARENT, colors().muted, type_::HELP_TIME, false)
        .keycap_shape(size::HELP_TIME_HEIGHT, 0.0, 0.0, 0.0, space::M)
}

pub(crate) fn segmented_kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut segmented = kit().clone();
        let colors = colors();
        segmented.c.layer_01 = colors.base;
        segmented.c.bg_base = colors.hover;
        segmented.c.border_base = colors.line;
        segmented.c.border_strong = Color::TRANSPARENT;
        segmented
    });
    &KIT
}

const ROUND_KNOB_SWITCHES: BySize<SwitchMetrics> = BySize {
    mini: round_knob_switch(16.0, 1.0),
    small: round_knob_switch(20.0, 2.0),
    regular: round_knob_switch(24.0, 2.0),
    large: round_knob_switch(28.0, 2.0),
    extra_large: round_knob_switch(36.0, 3.0),
};

const fn round_knob_switch(track_height: f32, inset: f32) -> SwitchMetrics {
    let knob = track_height - 2.0 * inset;
    SwitchMetrics {
        track_width: 2.0 * knob + 2.0 * inset,
        track_height,
        knob_width: knob,
        knob_height: knob,
        inset,
    }
}

pub(crate) fn switch_kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let colors = colors();
        let mut switches = kit().clone();
        switches.c.bg_accent = colors.text;
        switches.c.knob_on = colors.base;
        switches.c.layer_04 = colors.base;
        switches.c.knob = colors.line_dim;
        switches.metrics.switch = Some(ROUND_KNOB_SWITCHES);
        switches.metrics.switch_look = Some(SwitchLook {
            track_border: size::HAIRLINE,
            track_border_off: colors.line_strong,
            track_border_on: colors.text,
            ..SwitchLook::flat(&switches)
        });
        switches
    });
    &KIT
}

pub(crate) fn field_kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut fields = kit().clone();
        fields.metrics.text_area = Some(TextAreaMetrics {
            style: type_::CAPTION_BOX,
            padding: space::M,
        });
        fields.metrics.field = Some(FieldMetrics {
            padding_x: space::M,
            radius: size::FIELD_RADIUS,
            ..FieldMetrics::kit(&fields)
        });
        fields
    });
    &KIT
}

pub(crate) fn field_select_kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut select = kit().clone();
        select.c.bg_base = colors().raised;
        select.ty.ui_compact = type_::SECONDARY;
        select.elevation = select.elevation.with_input(Vec::new());
        select
    });
    &KIT
}

pub(crate) fn quiet_kit() -> &'static Kit {
    static KIT: LazyLock<Kit> = LazyLock::new(|| {
        let mut quiet = kit().clone();
        quiet.c.text_base = colors().muted;
        quiet.ty.ui_medium = type_::SECONDARY;
        quiet
    });
    &KIT
}

pub(crate) mod size {
    // Rune no longer leaves a trailing gap after a checkbox with a hidden label; this keeps the approved layout.
    pub(crate) const CHECKBOX_TRAILING_GAP: f32 = 12.0;
    pub(crate) const INSET: f32 = 8.0;
    pub(crate) const HANDLE: f32 = 7.0;
    pub(crate) const SIDEBAR_LENGTHS: std::ops::RangeInclusive<f32> = 170.0..=420.0;
    pub(crate) const INSPECTOR_LENGTHS: std::ops::RangeInclusive<f32> = 260.0..=560.0;
    pub(crate) const STRIP_LENGTHS: std::ops::RangeInclusive<f32> = 49.0..=320.0;
    pub(crate) const SHEET_RADIUS: f32 = 12.0;
    pub(crate) const SIDEBAR: f32 = 232.0;
    pub(crate) const INSPECTOR: f32 = 330.0;
    pub(crate) const HEADER: f32 = 50.0;
    pub(crate) const CRUMB_FOLDER: f32 = 320.0;
    pub(crate) const CRUMB_FOLDER_MIN: f32 = 120.0;
    pub(crate) const CAMERA_CHIP_MIN: f32 = 72.0;
    pub(crate) const LIBRARY_CRUMB_AND_SEPARATOR: f32 = 72.0;
    pub(crate) const REFRESH_BUTTON: f32 = 22.0;
    pub(crate) const REFRESH_TURN_SECONDS: f32 = 0.7;
    pub(crate) const BREADCRUMB_MIN: f32 =
        LIBRARY_CRUMB_AND_SEPARATOR + CRUMB_FOLDER_MIN + super::space::M + REFRESH_BUTTON;
    pub(crate) const VIEW_SWITCHER: f32 = 116.0;
    pub(crate) const HEADER_SIDEBAR_TOGGLE: f32 = 28.0;
    pub(crate) const FOOTER: f32 = 34.0;
    pub(crate) const SHEET_PAD: f32 = 18.0;
    pub(crate) const SCROLLBAR_WIDTH: f32 = 4.0;
    pub(crate) const SCROLLBAR_HOVER_WIDTH: f32 = 7.0;
    pub(crate) const SCROLLBAR_MIN_THUMB: f32 = 28.0;
    pub(crate) const SCROLLBAR_TRACK_INSET: f32 = 6.0;
    pub(crate) const SCROLLBAR_HOVER_ZONE: f32 = 16.0;
    pub(crate) const SCROLLBAR_HOLD: std::time::Duration = std::time::Duration::from_millis(750);
    pub(crate) const HAIRLINE: f32 = 1.0;
    pub(crate) const CROP_LINE: f32 = 1.0;
    pub(crate) const CROP_GRIP: f32 = 16.0;
    pub(crate) const CROP_CORNER: f32 = 14.0;
    pub(crate) const CROP_CORNER_LINE: f32 = 3.0;
    pub(crate) const CROP_ANGLE_SLIDER: f32 = 140.0;
    pub(crate) const CROP_ANGLE_FIELD: f32 = 72.0;
    // The stage widths from which the crop bar's parts stand beside each other.
    pub(crate) const CROP_TWO_ROWS: f32 = 360.0;
    pub(crate) const CROP_ONE_ROW: f32 = 692.0;
    // Measured widths of the crop bar's parts, so a row breaks before a long ratio name is cut off.
    pub(crate) const CROP_RATIO_CHARACTER: f32 = 8.0;
    pub(crate) const CROP_SHAPE_AROUND_NAME: f32 = 22.0;
    pub(crate) const CROP_REMOVE_RATIO: f32 = 24.0;
    pub(crate) const CROP_BUTTON_AND_GAP: f32 = 56.0;
    pub(crate) const CROP_TWO_ROWS_BESIDE_SHAPING: f32 = 156.0;
    // Leaves the angle slider 90 points.
    pub(crate) const CROP_ONE_ROW_BESIDE_SHAPING: f32 = 416.0;
    pub(crate) const CROP_RATIO_FIELD: f32 = 72.0;
    pub(crate) const FOCUS_LINE: f32 = 1.0;
    pub(crate) const HISTOGRAM: f32 = 64.0;
    pub(crate) const HISTOGRAM_MARK: f32 = 7.0;
    pub(crate) const HISTOGRAM_BASELINE: f32 = 1.0;
    pub(crate) const INFO_PREVIEW: f32 = DISPLAY_SETTINGS_LABEL + super::space::L + SETTINGS_SELECT;
    pub(crate) const INFO_PREVIEW_RADIUS: f32 = 10.0;
    pub(crate) const INFO_PREVIEW_ROW: f32 = 26.0;
    pub(crate) const INFO_PREVIEW_HISTOGRAM_ROW: f32 = 46.0;
    pub(crate) const INFO_PREVIEW_HISTOGRAM: f32 = 36.0;

    pub(crate) const NAV_ROW: f32 = 32.0;
    pub(crate) const FOLDER_CLOSE: f32 = 20.0;
    pub(crate) const FOLDER_INDENT: f32 = 24.0;
    pub(crate) const TREE_ELBOW: f32 = 10.0;
    pub(crate) const TREE_RADIUS: f32 = 4.0;
    pub(crate) const NAV_RADIUS: f32 = 7.0;
    pub(crate) const ICON: f32 = 16.0;
    pub(crate) const PROGRESS: f32 = 2.0;

    pub(crate) const GAP_X: f32 = 16.0;
    pub(crate) const GAP_Y: f32 = 20.0;
    pub(crate) const GRID_TOP: f32 = 8.0;
    pub(crate) const GROUP_HEADING: f32 = 36.0;
    pub(crate) const SETTINGS_SELECT: f32 = 280.0;
    pub(crate) const TRUNCATION_OPTION: f32 = 220.0;
    pub(crate) const TRUNCATION_SAMPLE: f32 = 112.0;
    pub(crate) const MONO_ADVANCE: f32 = 6.6;
    pub(crate) const CAPTION: f32 = 15.0;
    pub(crate) const CAPTION_GAP: f32 = 7.0;
    pub(crate) const OUTLINE: f32 = 2.0;
    pub(crate) const OUTLINE_OFFSET: f32 = 3.0;
    pub(crate) const DOT: f32 = 7.0;
    pub(crate) const IMAGE_RADIUS: f32 = 2.0;
    pub(crate) const PLACEHOLDER_RADIUS: f32 = 4.0;
    pub(crate) const PLACEHOLDER: f32 = 20.0;
    pub(crate) const MEMO_MARK: f32 = 12.0;

    pub(crate) const MARKS_GAP: f32 = 4.0;
    pub(crate) const UPLOAD_MARK: f32 = 10.0;
    pub(crate) const FLAG: f32 = 12.0;
    pub(crate) const REJECTED_MARK: f32 = 12.0;
    pub(crate) const REJECTED_DIMMED: f32 = 0.4;
    pub(crate) const HELP_TIME_HEIGHT: f32 = 16.0;
    pub(crate) const STRIP: f32 = 70.0;
    pub(crate) const STRIP_BEFORE_DENSER: f32 = 122.0;
    pub(crate) const STRIP_ROOMY_FROM: f32 = STRIP_BEFORE_DENSER;
    pub(crate) const STRIP_SMALLEST_FRAME: f32 = 28.0;
    pub(crate) const STRIP_ROOMY_FRAME: f32 = 84.0;
    pub(crate) const STRIP_COMPACT_STARS_BELOW: f32 = 36.0;
    pub(crate) const STRIP_NARROWEST: f32 = 0.66;
    pub(crate) const STRIP_WIDEST: f32 = 2.0;
    pub(crate) const STRIP_DIMMED: f32 = 0.42;
    pub(crate) const STRIP_OVERHEAD: (f32, f32) = (21.0, 38.0);
    pub(crate) const STRIP_FRAME_GAP: (f32, f32) = (5.0, 10.0);
    pub(crate) const STRIP_MARKS: (f32, f32) = (10.0, 12.0);
    pub(crate) const STRIP_MARKS_GAP: (f32, f32) = (3.0, 6.0);
    pub(crate) const STRIP_MARK_SPACING: (f32, f32) = (2.0, 4.0);
    pub(crate) const STRIP_OUTLINE_OFFSET: (f32, f32) = (2.0, 3.0);
    pub(crate) const STRIP_DOT: (f32, f32) = (4.0, 5.0);
    pub(crate) const STRIP_TAG: (f32, f32) = (6.0, 7.0);
    pub(crate) const STRIP_MEMO_MARK: (f32, f32) = (8.0, 10.0);
    pub(crate) const STRIP_UPLOAD_MARK: (f32, f32) = (7.0, 8.0);
    pub(crate) const STRIP_STARS: (f32, f32) = (6.0, 7.0);
    pub(crate) const STRIP_REJECTED_MARK: (f32, f32) = (8.0, 10.0);

    pub(crate) const DOT_BUTTON: f32 = 22.0;
    pub(crate) const FILTER_CELL: f32 = 22.0;
    pub(crate) const FILTER_FLAG: f32 = 13.0;
    pub(crate) const FILTER_STAR: f32 = 18.0;
    pub(crate) const HIDDEN_DOT: f32 = 11.0;
    pub(crate) const BAR_DIVIDER: f32 = 16.0;
    pub(crate) const UNCHECKED: f32 = 0.3;
    pub(crate) const FILTER_CLEAR: f32 = 32.0;
    pub(crate) const FILTER_BUTTON: f32 = 72.0;
    pub(crate) const FILTER_COUNT: f32 = 8.0;
    pub(crate) const FILTER_POPOVER: f32 = 240.0;
    pub(crate) const DETAIL_FILTER_LABEL: f32 = 32.0;
    pub(crate) const LENS_ROW: f32 = 22.0;
    // Rune's height for a menu row, so that the rows built here line up with its own.
    pub(crate) const MENU_ROW: f32 = 28.0;
    pub(crate) const MENU_SWATCH: f32 = 18.0;
    pub(crate) const MENU_SWATCH_RADIUS: f32 = 4.0;
    pub(crate) const MENU_DOT: f32 = 7.0;
    pub(crate) const STAR_BUTTON: f32 = 14.0;
    pub(crate) const LABEL_BUTTON: f32 = 15.0;
    pub(crate) const TAG_BUTTON: f32 = 16.0;
    pub(crate) const NARROWEST_MARK_BUTTON: f32 = 11.0;
    pub(crate) const MARK_DOT: f32 = 8.0;
    pub(crate) const INSPECTOR_REJECTED_MARK: f32 = 12.0;
    pub(crate) const MARK_RING: f32 = 1.3;
    pub(crate) const MARK_RING_OFFSET: f32 = 2.0;
    pub(crate) const SHIFT_FIELD: f32 = 64.0;
    pub(crate) const SEARCH_FIELD: f32 = 180.0;
    pub(crate) const SORT_BUTTON: f32 = 120.0;
    pub(crate) const SORT_ICON_BUTTON: f32 = 24.0;
    pub(crate) const SORT_ARROW: f32 = 14.0;
    pub(crate) const SLIDER: f32 = 96.0;
    pub(crate) const SLIDER_ICON: f32 = 14.0;
    pub(crate) const ZOOM_LEVEL: f32 = 96.0;
    pub(crate) const VIEW_CONTROL: f32 =
        SLIDER + 2.0 * (SLIDER_ICON + super::space::S) + HAIRLINE + super::space::L;
    pub(crate) const DIALOG: (f32, f32) = (760.0, 540.0);
    pub(crate) const CONFIRM_DIALOG: f32 = 320.0;
    pub(crate) const SHIFT_DIALOG: f32 = 520.0;
    pub(crate) const RENAME_DIALOG: f32 = 460.0;
    pub(crate) const RENAME_OLD_NAME: f32 = 200.0;
    pub(crate) const FIND_DIALOG: f32 = 520.0;
    pub(crate) const FIND_LABEL: f32 = 64.0;
    pub(crate) const CODE_DIALOG: (f32, f32) = (760.0, 560.0);
    pub(crate) const CODE_CHROME: f32 = 130.0;
    pub(crate) const CODE_ROW: f32 = 28.0;
    pub(crate) const CODE_COLUMN: (f32, f32) = (64.0, 220.0);
    pub(crate) const CODE_VARIATION: f32 = 120.0;
    pub(crate) const CODE_CELL_RADIUS: f32 = 4.0;
    pub(crate) const CODE_CELL_RING: f32 = 1.5;
    pub(crate) const TEMPLATE_DIALOG: f32 = 440.0;
    pub(crate) const TEMPLATE_EDITOR: (f32, f32) = (780.0, 560.0);
    pub(crate) const TEMPLATE_CHECKBOX: f32 = 16.0;
    pub(crate) const TEMPLATE_LABEL: f32 = 144.0;
    pub(crate) const TEMPLATE_MODE: f32 = 88.0;
    pub(crate) const COPY_FIELDS_POPOVER: f32 = 230.0;
    pub(crate) const BATCH_JOBS_POPOVER: f32 = 320.0;
    pub(crate) const BATCH_BAR_WIDTH: f32 = 72.0;
    pub(crate) const BATCH_BAR_HEIGHT: f32 = 3.0;
    pub(crate) const DIALOG_TABS: f32 = 172.0;
    pub(crate) const LICENCE_LIST: f32 = 200.0;
    pub(crate) const LICENCE_ROW: f32 = 44.0;
    pub(crate) const UPDATE_CONTROLS: f32 = 300.0;
    pub(crate) const RELEASE_NOTES: (f32, f32) = (480.0, 320.0);
    pub(crate) const TOAST_TITLE_LINE: f32 = 20.0;
    pub(crate) const UPDATE_QUESTION: f32 = 420.0;
    pub(crate) const SWITCHER_CARD: f32 = 148.0;
    pub(crate) const SWITCHER_RING: f32 = 1.5;
    pub(crate) const SWITCHER_MOSAIC_ASPECT: f32 = 1.5;
    pub(crate) const SWITCHER_REMOVE: f32 = 20.0;
    pub(crate) const SWITCHER_REMOVE_INSET: f32 = 1.0;
    pub(crate) const SWITCHER_SET_ICON: f32 = 13.0;
    pub(crate) const SWITCHER_NARROWEST_CARD: f32 = 88.0;
    pub(crate) const SWITCHER_NARROWEST_NAMED_CARD: f32 = 56.0;
    pub(crate) const SWITCHER_NAME_LINE: f32 = 16.25;
    pub(crate) const SWITCHER_COUNT_LINE: f32 = 13.75;
    pub(crate) const SWITCHER_PREVIEW_CARD: f32 = 84.0;
    pub(crate) const SWITCHER_PREVIEW_HEIGHT: f32 = 190.0;
    pub(crate) const SETTINGS_ROW: f32 = 34.0;
    pub(crate) const KEYS_RING: f32 = 1.5;
    pub(crate) const KEYS_RING_OFFSET: f32 = 2.0;
    pub(crate) const SETTINGS_LABEL: f32 = 120.0;
    pub(crate) const DISPLAY_SETTINGS_LABEL: f32 = 160.0;
    pub(crate) const SAVED_FILTER_LABEL: f32 = 72.0;
    pub(crate) const SAVED_FILTER_SELECT: f32 =
        INFO_PREVIEW - 2.0 * (super::space::L + HAIRLINE) - SAVED_FILTER_LABEL - super::space::L;
    pub(crate) const PREVIEW_CARET: (f32, f32) = (1.5, 14.0);
    pub(crate) const SHORTCUT_COLUMN: f32 = 250.0;
    pub(crate) const SHORTCUT_ROW: f32 = 22.0;
    pub(crate) const CARD_ROW: f32 = 30.0;
    // Under the card's name: past the checkbox, its trailing gap and the row's gap.
    pub(crate) const CARD_NOTE_INDENT: f32 = 38.0;
    pub(crate) const CARD_LIST_MAX_HEIGHT: f32 = 150.0;
    pub(crate) const CARD_AMOUNT: f32 = 180.0;
    pub(crate) const CARD_CANCEL: f32 = 18.0;
    pub(crate) const CARD_ACTIONS: f32 = 104.0;
    pub(crate) const CARD_SPEED: f32 = 72.0;
    pub(crate) const DISABLED: f32 = 0.4;
    pub(crate) const DETAILS_BUTTON: f32 = 18.0;
    pub(crate) const DETAILS_ICON: f32 = 14.0;
    pub(crate) const PROBLEM_DETAILS: f32 = 320.0;
    pub(crate) const PROBLEM_DETAILS_HEIGHT: f32 = 240.0;

    pub(crate) const FIELD: f32 = 30.0;
    pub(crate) const FIELD_RADIUS: f32 = 7.0;
    pub(crate) const CHIP: f32 = 24.0;
    pub(crate) const CHIP_RADIUS: f32 = 6.0;
    pub(crate) const KEYWORD_INPUT: f32 = 90.0;
    pub(crate) const KEYWORD_SUGGESTIONS: f32 = 220.0;
    pub(crate) const KEYWORD_SUGGESTION_ROW: f32 = 26.0;
    pub(crate) const CAPTION_LINES: (usize, usize) = (3, 12);
    pub(crate) const INSTRUCTION_LINES: (usize, usize) = (2, 6);
    pub(crate) const KV_KEY: f32 = 70.0;

    pub(crate) const KEYCAP: f32 = 17.0;
    pub(crate) const KEYCAP_RADIUS: f32 = 4.0;
    pub(crate) const SEGMENTED: f32 = 30.0;
    pub(crate) const SEGMENTED_RADIUS: f32 = 8.0;
    pub(crate) const SEGMENT_PAD: f32 = 11.0;
    pub(crate) const SEGMENT_INSET: f32 = 2.0;

    pub(crate) const UPLOAD_DIALOG: (f32, f32) = (560.0, 700.0);
    pub(crate) const QUALITY_SLIDER: f32 = 160.0;
    pub(crate) const SEQUENCE_FIELD: f32 = 84.0;
    pub(crate) const LIMIT_FIELD: f32 = 110.0;
    pub(crate) const WATERMARK_CELL: f32 = 16.0;
    pub(crate) const WATERMARK_CELL_GAP: f32 = 4.0;
    pub(crate) const WATERMARK_PERCENT: f32 = 40.0;
    pub(crate) const UPLOADS_LIST_MAX_HEIGHT: f32 = 180.0;
    pub(crate) const UPLOAD_JOB_ROW: f32 = 20.0;
    pub(crate) const EXPORT_DIALOG: (f32, f32) = (420.0, 300.0);
}

pub(crate) mod space {
    pub(crate) const XXS: f32 = 2.0;
    pub(crate) const XS: f32 = 4.0;
    pub(crate) const S: f32 = 6.0;
    pub(crate) const M: f32 = 8.0;
    pub(crate) const L: f32 = 10.0;
    pub(crate) const XL: f32 = 16.0;
    pub(crate) const XXL: f32 = 18.0;
    // Rune's left padding before a menu row's text.
    pub(crate) const MENU_TEXT: f32 = 12.0;
}

pub(crate) mod type_ {
    use super::TextStyle;

    const fn sans(size: f32) -> TextStyle {
        TextStyle::new(size, 400.0).features("'tnum' 1")
    }

    pub(crate) const CRUMB: TextStyle = sans(14.0);
    pub(crate) const BODY: TextStyle = sans(13.0);
    pub(crate) const SECONDARY: TextStyle = sans(12.0);
    pub(crate) const SMALL: TextStyle = sans(11.5);
    pub(crate) const CAPTION_BOX: TextStyle = sans(13.0).lh(20.0);
    pub(crate) const MARK_STAR: TextStyle = sans(14.0);
    pub(crate) const STARS: TextStyle = sans(10.0).tracking(1.0);
    pub(crate) const CELL_STARS: TextStyle = sans(8.0).tracking(-0.5);
    pub(crate) const fn strip_stars(size: f32) -> TextStyle {
        sans(size).tracking(-1.0)
    }
    pub(crate) const TITLE: TextStyle = TextStyle::new(14.0, 500.0);
    pub(crate) const MONO: TextStyle = sans(11.0).mono();
    pub(crate) const KEYCAP: TextStyle = sans(10.0).mono().lh(11.0);
    pub(crate) const HELP_TIME: TextStyle = sans(11.5).mono().lh(11.5);
}

pub(crate) fn label_color(label: ColorLabel) -> Color {
    palette_color(match label {
        ColorLabel::Red => "#c45a55",
        ColorLabel::Yellow => "#c2a04c",
        ColorLabel::Green => "#6fa572",
        ColorLabel::Blue => "#5d86b8",
        ColorLabel::Purple => "#8f73b5",
    })
}

fn palette_color(code: &str) -> Color {
    hex(code).expect("palette literals are valid hex colours")
}
