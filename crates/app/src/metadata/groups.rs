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
    Categories,
    Rights,
    Contact,
    Accessibility,
}

impl FoldedGroup {
    pub(crate) const ALL: [FoldedGroup; 7] = [
        FoldedGroup::Credits,
        FoldedGroup::Location,
        FoldedGroup::EventAndJob,
        FoldedGroup::Categories,
        FoldedGroup::Rights,
        FoldedGroup::Contact,
        FoldedGroup::Accessibility,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            FoldedGroup::Credits => "Credits",
            FoldedGroup::Location => "Location",
            FoldedGroup::EventAndJob => "Event / job",
            FoldedGroup::Categories => "Categories",
            FoldedGroup::Rights => "Rights",
            FoldedGroup::Contact => "Contact",
            FoldedGroup::Accessibility => "Accessibility",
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
                Field::PersonsShown,
                Field::JobId,
                Field::Instructions,
                Field::DateCreated,
            ],
            FoldedGroup::Categories => &[
                Field::Category,
                Field::SupplementalCategories,
                Field::Urgency,
            ],
            FoldedGroup::Rights => &[
                Field::UsageTerms,
                Field::WebStatement,
                Field::DigitalSourceType,
            ],
            FoldedGroup::Contact => &[
                Field::CreatorAddress,
                Field::CreatorCity,
                Field::CreatorRegion,
                Field::CreatorPostalCode,
                Field::CreatorCountry,
                Field::CreatorEmail,
                Field::CreatorPhone,
                Field::CreatorWebsite,
            ],
            FoldedGroup::Accessibility => &[Field::AltText, Field::ExtendedDescription],
        }
    }
}
