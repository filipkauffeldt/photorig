use std::collections::BTreeSet;

use photorig_core::Rating;

use crate::fields::{self, FieldName};
use crate::xmp::PhotoMetadata;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum MetadataPart {
    Field(FieldName),
    Rating,
    Label,
    Tagged,
    Orientation,
    CreatorContactInfo,
    Crop,
}

impl MetadataPart {
    fn every() -> impl Iterator<Item = MetadataPart> {
        FieldName::ALL.into_iter().map(MetadataPart::Field).chain([
            MetadataPart::Rating,
            MetadataPart::Label,
            MetadataPart::Tagged,
            MetadataPart::Orientation,
            MetadataPart::CreatorContactInfo,
            MetadataPart::Crop,
        ])
    }

    fn differs(self, one: &PhotoMetadata, other: &PhotoMetadata) -> bool {
        match self {
            MetadataPart::Field(field) => {
                fields::value(&one.fields, field) != fields::value(&other.fields, field)
            }
            MetadataPart::Rating => {
                (one.rating, one.raw_rating) != (other.rating, other.raw_rating)
            }
            MetadataPart::Label => (one.label, &one.raw_label) != (other.label, &other.raw_label),
            MetadataPart::Tagged => one.tagged != other.tagged,
            MetadataPart::Orientation => one.orientation != other.orientation,
            MetadataPart::CreatorContactInfo => {
                one.unshown_contact_info != other.unshown_contact_info
            }
            MetadataPart::Crop => one.crop != other.crop,
        }
    }

    fn copy(self, from: &PhotoMetadata, to: &mut PhotoMetadata) {
        match self {
            MetadataPart::Field(field) => {
                fields::set(&mut to.fields, field, fields::value(&from.fields, field));
            }
            MetadataPart::Rating => {
                to.rating = from.rating;
                to.raw_rating = from.raw_rating;
            }
            MetadataPart::Label => {
                to.label = from.label;
                to.raw_label.clone_from(&from.raw_label);
            }
            MetadataPart::Tagged => to.tagged = from.tagged,
            MetadataPart::Orientation => to.orientation = from.orientation,
            MetadataPart::CreatorContactInfo => {
                to.unshown_contact_info
                    .clone_from(&from.unshown_contact_info);
            }
            MetadataPart::Crop => to.crop = from.crop,
        }
    }
}

/// The values one edit gave the parts it changed; every other part of a photo stays as it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataChange {
    parts: BTreeSet<MetadataPart>,
    values: PhotoMetadata,
}

impl MetadataChange {
    pub fn between(before: &PhotoMetadata, after: &PhotoMetadata) -> Self {
        let parts: BTreeSet<MetadataPart> = MetadataPart::every()
            .filter(|part| part.differs(before, after))
            .collect();
        let mut values = PhotoMetadata::default();
        for part in &parts {
            part.copy(after, &mut values);
        }
        Self { parts, values }
    }

    pub fn of_rating(rating: Rating) -> Self {
        let mut values = PhotoMetadata::default();
        values.set_rating(rating);
        Self {
            parts: BTreeSet::from([MetadataPart::Rating]),
            values,
        }
    }

    pub fn and_rating(mut self, rating: Rating) -> Self {
        self.values.set_rating(rating);
        self.parts.insert(MetadataPart::Rating);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn parts(&self) -> impl Iterator<Item = MetadataPart> + '_ {
        self.parts.iter().copied()
    }

    pub fn changes(&self, part: MetadataPart) -> bool {
        self.parts.contains(&part)
    }

    pub fn changes_fields(&self) -> bool {
        self.parts
            .iter()
            .any(|part| matches!(part, MetadataPart::Field(_)))
    }

    /// This edit with `later` made on top of it.
    pub fn followed_by(mut self, later: &Self) -> Self {
        for part in later.parts() {
            part.copy(&later.values, &mut self.values);
            self.parts.insert(part);
        }
        self
    }

    pub(crate) fn only(&self, keep: impl Fn(MetadataPart) -> bool) -> Self {
        Self {
            parts: self.parts().filter(|&part| keep(part)).collect(),
            values: self.values.clone(),
        }
    }

    pub fn without(mut self, part: MetadataPart) -> Self {
        self.parts.remove(&part);
        self
    }

    /// Only the parts in which `metadata` still holds what `expected` gave them.
    pub fn where_still_holding(&self, metadata: &PhotoMetadata, expected: &Self) -> Self {
        Self {
            parts: self
                .parts()
                .filter(|part| !part.differs(metadata, &expected.values))
                .collect(),
            values: self.values.clone(),
        }
    }

    pub fn apply_to(&self, metadata: &mut PhotoMetadata) {
        for part in self.parts() {
            part.copy(&self.values, metadata);
        }
    }
}
