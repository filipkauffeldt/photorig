use cull_core::MetadataFields;

use crate::shooting_info::ShootingInfo;

pub(crate) fn metadata_fields() -> MetadataFields {
    let text = |value: &str| Some(value.to_owned());
    MetadataFields {
        description: text(
            "20261201 Supporters of FC Example including Jane Doe (23) pose by the team bus \
             ahead of the derby in Leipzig, Germany.",
        ),
        keywords: ["football", "fans", "derby", "team bus"]
            .map(str::to_owned)
            .to_vec(),
        headline: text("Away fans arrive before the derby"),
        city: text("Leipzig"),
        country: text("Germany"),
        creator: text("Alex Example"),
        credit_line: text("Example Sport"),
        ..MetadataFields::default()
    }
}

pub(crate) fn shooting_info() -> ShootingInfo {
    let text = |value: &str| Some(value.to_owned());
    ShootingInfo {
        size: Some((6048, 4024)),
        taken: text("2026-12-01 17:42:08.31"),
        camera: text("NIKON Z 6"),
        lens: text("24–70 mm"),
    }
}

pub(crate) fn template_fields() -> MetadataFields {
    let text = |value: &str| Some(value.to_owned());
    MetadataFields {
        city: text("Dresden"),
        country: text("Germany"),
        creator: text("Alex Example"),
        credit_line: text("Example Sport"),
        ..MetadataFields::default()
    }
}
