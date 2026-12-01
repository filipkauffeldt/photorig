pub(crate) struct Card {
    pub(crate) name: &'static str,
    pub(crate) speed: &'static str,
    pub(crate) done: u32,
    pub(crate) total: u32,
    pub(crate) media: &'static str,
    pub(crate) time_left: &'static str,
}

pub(crate) struct Details {
    pub(crate) taken: &'static str,
    pub(crate) camera: &'static str,
    pub(crate) exposure: &'static str,
    pub(crate) caption: &'static str,
    pub(crate) keywords: &'static [&'static str],
    pub(crate) headline: &'static str,
    pub(crate) city: &'static str,
    pub(crate) country: &'static str,
    pub(crate) template: &'static str,
}

pub(crate) const CARDS: &[Card] = &[
    Card {
        name: "NIKON Z 6",
        speed: "318 MB/s",
        done: 612,
        total: 980,
        media: "CFexpress B",
        time_left: "1:42",
    },
    Card {
        name: "NIKON D5",
        speed: "402 MB/s",
        done: 241,
        total: 640,
        media: "XQD",
        time_left: "1:42",
    },
    Card {
        name: "NIKON D750",
        speed: "88 MB/s",
        done: 395,
        total: 488,
        media: "SD",
        time_left: "1:42",
    },
];

pub(crate) const FOLDERS: &[(&str, usize)] = &[
    ("2026-12-01 Match day", 1_248),
    ("2026-11-29 Training", 412),
    ("2026-11-24 Cup final", 2_031),
];

pub(crate) const CAMERAS: &[(&str, usize)] =
    &[("NIKON Z 6", 612), ("NIKON D5", 241), ("NIKON D750", 395)];

pub(crate) const UPLOADS: usize = 12;

pub(crate) const DETAILS: Details = Details {
    taken: "2026-12-01 17:42:08.31",
    camera: "NIKON Z 6 · 24–70 mm",
    exposure: "1/500 f/2.8 ISO 3200",
    caption: "20261201 Supporters of FC Example including Jane Doe (23) pose by the team \
              bus ahead of the derby in Leipzig, Germany.",
    keywords: &["football", "fans", "derby", "team bus"],
    headline: "Away fans arrive before the derby",
    city: "Leipzig",
    country: "Germany",
    template: "Match day template",
};
