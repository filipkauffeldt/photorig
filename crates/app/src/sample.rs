//! The mockups' content for the panels this spike can't fill yet (ingest, EXIF, metadata).
//! Shown with synthetic images only; an opened folder shows nothing it doesn't know.

pub struct Card {
    pub name: &'static str,
    pub speed: &'static str,
    pub done: u32,
    pub total: u32,
    pub media: &'static str,
    pub left: &'static str,
}

pub struct Details {
    pub taken: &'static str,
    pub camera: &'static str,
    pub exposure: &'static str,
    pub caption_date: &'static str,
    pub caption: &'static str,
    pub keywords: &'static [&'static str],
    pub headline: &'static str,
    pub city: &'static str,
    pub country: &'static str,
    pub template: &'static str,
}

pub const CARDS: &[Card] = &[
    Card {
        name: "NIKON Z 6",
        speed: "318 MB/s",
        done: 612,
        total: 980,
        media: "CFexpress B",
        left: "1:42",
    },
    Card {
        name: "NIKON D5",
        speed: "402 MB/s",
        done: 241,
        total: 640,
        media: "XQD",
        left: "1:42",
    },
    Card {
        name: "NIKON D750",
        speed: "88 MB/s",
        done: 395,
        total: 488,
        media: "SD",
        left: "1:42",
    },
];

/// The first is the one open.
pub const FOLDERS: &[(&str, usize)] = &[
    ("2026-12-01 Match day", 1_248),
    ("2026-11-29 Training", 412),
    ("2026-11-24 Cup final", 2_031),
];

pub const CAMERAS: &[(&str, usize)] = &[("NIKON Z 6", 612), ("NIKON D5", 241), ("NIKON D750", 395)];

pub const UPLOADS: usize = 12;

pub const DETAILS: Details = Details {
    taken: "2026-12-01 17:42:08.31",
    camera: "NIKON Z 6 · 24–70 mm",
    exposure: "1/500 f/2.8 ISO 3200",
    caption_date: "20261201",
    caption: "Supporters of FC Example including Jane Doe (23) pose by the team bus ahead of \
              the derby in Leipzig, Germany.",
    keywords: &["football", "fans", "derby", "team bus"],
    headline: "Away fans arrive before the derby",
    city: "Leipzig",
    country: "Germany",
    template: "Match day template",
};
