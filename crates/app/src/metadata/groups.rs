use serde::{Deserialize, Serialize};

use super::field::Field;

pub(crate) const ALWAYS_SHOWN: [Field; 4] = [
    Field::Description,
    Field::Keywords,
    Field::Headline,
    Field::Title,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum FoldedGroup {
    Credits,
    Location,
    EventAndJob,
}

impl FoldedGroup {
    pub(crate) const ALL: [FoldedGroup; 3] = [
        FoldedGroup::Credits,
        FoldedGroup::Location,
        FoldedGroup::EventAndJob,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            FoldedGroup::Credits => "Credits",
            FoldedGroup::Location => "Location",
            FoldedGroup::EventAndJob => "Event / job",
        }
    }

    pub(crate) fn fields(self) -> &'static [Field] {
        match self {
            FoldedGroup::Credits => &[
                Field::Creator,
                Field::CreatorJobTitle,
                Field::CreditLine,
                Field::Source,
                Field::CopyrightNotice,
                Field::DescriptionWriter,
            ],
            FoldedGroup::Location => &[
                Field::City,
                Field::ProvinceState,
                Field::Country,
                Field::CountryCode,
                Field::Sublocation,
            ],
            FoldedGroup::EventAndJob => &[
                Field::Event,
                Field::JobId,
                Field::Instructions,
                Field::DateCreated,
            ],
        }
    }
}
