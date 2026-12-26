use rune::Icon;

pub(super) static TAGGED_FLAG: Icon = Icon {
    name: "tagged-flag",
    view: 12.0,
    body: r#"<path d="M1.5 11.25V1.25" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/><path d="M1.5 1.25H11L9.2 4.4L11 7.5H1.5Z" stroke-linejoin="round" stroke="currentColor" fill="currentColor"/>"#,
};

pub(super) static UNTAGGED_FLAG: Icon = Icon {
    name: "untagged-flag",
    view: 12.0,
    body: r#"<path d="M1.5 11.25V1.25H11L9.2 4.4L11 7.5H1.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static REJECTED_FLAG: Icon = Icon {
    name: "rejected-flag",
    view: 12.0,
    body: r#"<path d="M1.5 11.25V1H11V8H1.5M4.75 3L7.75 6M7.75 3L4.75 6" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static SLASH: Icon = Icon {
    name: "slash",
    view: 16.0,
    body: r#"<path d="M3 13L13 3" stroke-linecap="round" stroke="currentColor"/>"#,
};

pub(super) static SLASH_GAP: Icon = Icon {
    name: "slash-gap",
    view: 16.0,
    body: r#"<path d="M3 13L13 3" stroke-width="2.2" stroke="currentColor"/>"#,
};

pub(super) static STAR: Icon = Icon {
    name: "star",
    view: 16.0,
    body: r#"<path d="M8.00 2.20 L9.59 6.22 L13.90 6.48 L10.57 9.23 L11.64 13.42 L8.00 11.10 L4.36 13.42 L5.43 9.23 L2.10 6.48 L6.41 6.22Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static STAR_FILLED: Icon = Icon {
    name: "star-filled",
    view: 16.0,
    body: r#"<path d="M8.00 2.20 L9.59 6.22 L13.90 6.48 L10.57 9.23 L11.64 13.42 L8.00 11.10 L4.36 13.42 L5.43 9.23 L2.10 6.48 L6.41 6.22Z" stroke-linejoin="round" stroke="currentColor" fill="currentColor"/>"#,
};

pub(super) static INFO: Icon = Icon {
    name: "info",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor"/><path d="M8 7.4V11" stroke-linecap="round" stroke="currentColor"/><circle cx="8" cy="5.1" r="0.8" fill="currentColor"/>"#,
};

pub(super) static GRID: Icon = Icon {
    name: "grid",
    view: 16.0,
    body: r#"<path d="M2.5 2.5H6.5V6.5H2.5ZM9.5 2.5H13.5V6.5H9.5ZM2.5 9.5H6.5V13.5H2.5ZM9.5 9.5H13.5V13.5H9.5Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static SINGLE: Icon = Icon {
    name: "single",
    view: 16.0,
    body: r#"<path d="M2.5 3H13.5V13H2.5Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static COMPARE: Icon = Icon {
    name: "compare",
    view: 16.0,
    body: r#"<path d="M2 3H6.5V13H2ZM9.5 3H14V13H9.5Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static AUTO_ADVANCE: Icon = Icon {
    name: "auto-advance",
    view: 16.0,
    body: r#"<path d="M3 3.5L9 8L3 12.5ZM12.5 3.5V12.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static SMALL_THUMBNAILS: Icon = Icon {
    name: "small-thumbnails",
    view: 16.0,
    body: r#"<path d="M2.5 2.5h2.5v2.5h-2.5ZM6.75 2.5h2.5v2.5h-2.5ZM11 2.5h2.5v2.5h-2.5ZM2.5 6.75h2.5v2.5h-2.5ZM6.75 6.75h2.5v2.5h-2.5ZM11 6.75h2.5v2.5h-2.5ZM2.5 11h2.5v2.5h-2.5ZM6.75 11h2.5v2.5h-2.5ZM11 11h2.5v2.5h-2.5Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static LARGE_THUMBNAILS: Icon = Icon {
    name: "large-thumbnails",
    view: 16.0,
    body: r#"<path d="M2.5 2.5H13.5V13.5H2.5Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static SORT: Icon = Icon {
    name: "sort",
    view: 16.0,
    body: r#"<path d="M5 13V3M2.5 5.5L5 3L7.5 5.5M11 3V13M8.5 10.5L11 13L13.5 10.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static ARROW_DOWN: Icon = Icon {
    name: "arrow-down",
    view: 16.0,
    body: r#"<path d="M8 3V13M4.5 9.5L8 13L11.5 9.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static EJECT: Icon = Icon {
    name: "eject",
    view: 16.0,
    body: r#"<path d="M8 3.2L13 9.2H3L8 3.2Z" stroke-linejoin="round" stroke="currentColor"/><path d="M3 12.5H13" stroke-linecap="round" stroke="currentColor"/>"#,
};

pub(super) static STACKED_FOLDERS: Icon = Icon {
    name: "stacked-folders",
    view: 16.0,
    body: r#"<path d="M1.5 13.5V5.5H5L7 7.5H12.5V13.5H1.5Z" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/><path d="M3.5 5.5V2.5H6.5L8.5 4.5H14.5V11.5H12.5" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static FILTER: Icon = Icon {
    name: "filter",
    view: 16.0,
    body: r#"<path d="M2.5 3.5H13.5L9.4 8.3V12.2L6.6 13.5V8.3L2.5 3.5Z" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static ROTATE_LEFT: Icon = Icon {
    name: "rotate-left",
    view: 16.0,
    body: r#"<path d="M2.5 8A5.5 5.5 0 1 0 8 2.5C6.45 2.5 4.97 3.12 3.86 4.19L2.5 5.55M2.5 2.5V5.55H5.55" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static ROTATE_RIGHT: Icon = Icon {
    name: "rotate-right",
    view: 16.0,
    body: r#"<path d="M13.5 8A5.5 5.5 0 1 1 8 2.5C9.55 2.5 11.03 3.12 12.14 4.19L13.5 5.55M13.5 2.5V5.55H10.45" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static PASTE: Icon = Icon {
    name: "paste",
    view: 16.0,
    body: r#"<path d="M5.5 3H3.5V14H12.5V3H10.5M5.5 2H10.5V4.5H5.5Z" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static SAME_AS_PREVIOUS: Icon = Icon {
    name: "same-as-previous",
    view: 16.0,
    body: r#"<path d="M3 3H13M13 13V8.5H3.5M6 6L3.5 8.5L6 11" stroke-linecap="round" stroke-linejoin="round" stroke="currentColor"/>"#,
};
