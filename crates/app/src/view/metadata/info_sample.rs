use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::LazyLock;

use chrono::{Local, NaiveDateTime, NaiveTime};
use photorig_core::{
    CameraInfo, ColorLabel, ImageId, ImageRecord, Orientation, Rating, ShootingData,
};

use super::info::Described;
use crate::histogram::Histogram;
use crate::shooting_info::ShootingInfo;

const FILE: &str = "DSC_0001.NEF";
const SIZE: (u32, u32) = (6048, 4024);
const HOUR_TAKEN: u32 = 14;
const TIME_TAKEN: &str = "14:00:00.000";
const CAMERA: &str = "NIKON Z 6";
const LENS: &str = "NIKKOR Z 24-70mm f/2.8 S";
const SHUTTER_SECONDS: f64 = 1.0 / 1000.0;
const F_NUMBER: f64 = 2.8;
const ISO: u32 = 400;
const FOCAL_LENGTH_MILLIMETRES: f64 = 50.0;
const STARS: u8 = 3;
const LABEL: ColorLabel = ColorLabel::Green;
const HUMP_CENTRE: f32 = 120.0;
const HUMP_WIDTH: f32 = 38.0;
const HUMP_HEIGHT: f32 = 10_000.0;

pub(super) fn sample_photo<'any>() -> Described<'any> {
    let taken = today_at_two_in_the_afternoon();
    Described {
        records: vec![Cow::Owned(sample_record(taken))],
        infos: vec![sample_shooting_info()],
        taken: format!("{} {TIME_TAKEN}", taken.format("%Y-%m-%d")),
        histogram: Some(Cow::Borrowed(&*MID_TONE_HUMP)),
    }
}

fn today_at_two_in_the_afternoon() -> NaiveDateTime {
    let two_in_the_afternoon =
        NaiveTime::from_hms_opt(HOUR_TAKEN, 0, 0).expect("14:00:00 is a time of day");
    Local::now().date_naive().and_time(two_in_the_afternoon)
}

fn sample_record(taken: NaiveDateTime) -> ImageRecord {
    ImageRecord {
        id: ImageId(0),
        path: PathBuf::from(FILE),
        companion: None,
        voice_memo: None,
        source: None,
        capture_time: Some(taken),
        camera: CameraInfo {
            model: Some(CAMERA.to_owned()),
            serial: None,
        },
        orientation: Orientation::default(),
        file_size: 0,
        tagged: false,
        rating: Rating::new(STARS).unwrap_or_default(),
        label: Some(LABEL),
        shooting: sample_shooting(),
    }
}

fn sample_shooting_info() -> ShootingInfo {
    ShootingInfo {
        size: Some(SIZE),
        camera: Some(CAMERA.to_owned()),
        shooting: sample_shooting(),
        ..ShootingInfo::default()
    }
}

fn sample_shooting() -> ShootingData {
    ShootingData {
        shutter_seconds: Some(SHUTTER_SECONDS),
        f_number: Some(F_NUMBER),
        iso: Some(ISO),
        exposure_compensation_stops: None,
        focal_length_millimetres: Some(FOCAL_LENGTH_MILLIMETRES),
        lens: Some(LENS.to_owned()),
    }
}

static MID_TONE_HUMP: LazyLock<Histogram> = LazyLock::new(|| {
    Histogram::of_bins(std::array::from_fn(|bin| {
        let distance = (bin as f32 - HUMP_CENTRE) / HUMP_WIDTH;
        (HUMP_HEIGHT * (-distance * distance / 2.0).exp()) as u32
    }))
});
