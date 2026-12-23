use photorig_core::{MetadataFields, ShootingData};
use photorig_preview::{FocusArea, FocusPoints};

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
        preview_only_long_edge: None,
        camera_time: None,
        camera: text("NIKON Z 6"),
        shooting: ShootingData {
            shutter_seconds: Some(1.0 / 500.0),
            f_number: Some(4.0),
            iso: Some(1600),
            exposure_compensation_stops: Some(-1.0 / 3.0),
            focal_length_millimetres: Some(35.0),
            lens: text("NIKKOR Z 24-70mm f/2.8 S"),
        },
        focus: sample_focus(),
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

fn sample_focus() -> FocusPoints {
    FocusPoints {
        primary: Some(FocusArea {
            center_x: 0.5,
            center_y: 0.5,
            width: 0.05,
            height: 0.075,
        }),
        others: Vec::new(),
    }
}
