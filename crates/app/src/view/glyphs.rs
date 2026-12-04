use rune::Icon;

pub(super) static TAG: Icon = Icon {
    name: "tag",
    view: 16.0,
    body: r#"<path d="M2.5 3.5V7.3L8.7 13.5L13.5 8.7L7.3 2.5H3.5C2.95 2.5 2.5 2.95 2.5 3.5Z" stroke-linejoin="round" stroke="currentColor"/><circle cx="5.4" cy="5.4" r="0.9" fill="currentColor"/>"#,
};

pub(super) static STAR: Icon = Icon {
    name: "star",
    view: 16.0,
    body: r#"<path d="M8.00 2.20 L9.59 6.22 L13.90 6.48 L10.57 9.23 L11.64 13.42 L8.00 11.10 L4.36 13.42 L5.43 9.23 L2.10 6.48 L6.41 6.22Z" stroke-linejoin="round" stroke="currentColor"/>"#,
};

pub(super) static CIRCLE: Icon = Icon {
    name: "circle",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor"/>"#,
};

pub(super) static INFO: Icon = Icon {
    name: "info",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor"/><path d="M8 7.4V11" stroke-linecap="round" stroke="currentColor"/><circle cx="8" cy="5.1" r="0.8" fill="currentColor"/>"#,
};

pub(super) static EJECT: Icon = Icon {
    name: "eject",
    view: 16.0,
    body: r#"<path d="M8 3.2L13 9.2H3L8 3.2Z" stroke-linejoin="round" stroke="currentColor"/><path d="M3 12.5H13" stroke-linecap="round" stroke="currentColor"/>"#,
};
