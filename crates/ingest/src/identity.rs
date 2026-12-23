use chrono::NaiveDateTime;
use photorig_core::ShootingData;
use photorig_preview::RawInfo;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShotIdentity {
    // Lowercased, as FAT and exFAT ignore letter case.
    pub(crate) card_stem: String,
    make: String,
    model: String,
    serial: Option<String>,
    pub(crate) captured: NaiveDateTime,
    has_subseconds: bool,
    shooting: ShootingData,
}

impl ShotIdentity {
    pub(crate) fn of(card_stem: &str, info: &RawInfo) -> Option<Self> {
        Some(Self {
            card_stem: card_stem.to_lowercase(),
            make: info.camera_make.clone()?,
            model: info.camera.model.clone()?,
            serial: info.camera.serial.clone(),
            captured: info.capture_time?,
            has_subseconds: info.capture_time_has_subseconds,
            shooting: info.shooting.clone(),
        })
    }

    pub(crate) fn is_same_shot(&self, other: &Self) -> bool {
        let is_same_camera_and_moment = self.card_stem == other.card_stem
            && self.make == other.make
            && self.model == other.model
            && self.serial == other.serial
            && self.captured == other.captured
            && self.has_subseconds == other.has_subseconds;
        let can_be_another_body_or_frame = self.serial.is_none() || !self.has_subseconds;
        is_same_camera_and_moment && (!can_be_another_body_or_frame || self.was_exposed_like(other))
    }

    // Two photographers with one kind of camera and no serial can share a name and a second.
    fn was_exposed_like(&self, other: &Self) -> bool {
        let (ours, theirs) = (&self.shooting, &other.shooting);
        ours.shutter_seconds.is_some()
            && ours.iso.is_some()
            && ours.shutter_seconds == theirs.shutter_seconds
            && ours.f_number == theirs.f_number
            && ours.iso == theirs.iso
            && ours.focal_length_millimetres == theirs.focal_length_millimetres
            && ours.lens == theirs.lens
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use photorig_core::CameraInfo;

    use super::*;

    type Change = fn(&mut RawInfo);

    fn a_shot() -> RawInfo {
        let captured = NaiveDate::from_ymd_opt(2026, 9, 24)
            .and_then(|date| date.and_hms_milli_opt(17, 0, 50, 70));
        RawInfo {
            capture_time: captured,
            capture_time_has_subseconds: true,
            camera_make: Some("Canon".to_owned()),
            camera: CameraInfo {
                model: Some("Canon EOS R6 Mark III".to_owned()),
                serial: Some("161402002255".to_owned()),
            },
            shooting: ShootingData {
                shutter_seconds: Some(0.002),
                f_number: Some(7.1),
                iso: Some(100),
                focal_length_millimetres: Some(70.0),
                lens: Some("RF70-200mm F2.8 L IS USM".to_owned()),
                ..ShootingData::default()
            },
            ..RawInfo::default()
        }
    }

    fn without_serial(info: &mut RawInfo) {
        info.camera.serial = None;
    }

    fn without_subseconds(info: &mut RawInfo) {
        info.capture_time = info
            .capture_time
            .and_then(|time| chrono::Timelike::with_nanosecond(&time, 0));
        info.capture_time_has_subseconds = false;
    }

    #[test]
    fn tells_whether_two_files_are_one_shot() {
        let unchanged: Change = |_| {};
        let other_exposure: Change = |info| info.shooting.iso = Some(200);
        let cases: [(&str, &[Change], &[Change], bool); 16] = [
            ("alike", &[], &[], true),
            (
                "another model",
                &[],
                &[|info| info.camera.model = Some("R5".into())],
                false,
            ),
            (
                "another make",
                &[],
                &[|info| info.camera_make = Some("Nikon".into())],
                false,
            ),
            (
                "another body",
                &[],
                &[|info| info.camera.serial = Some("7".into())],
                false,
            ),
            ("serial in one only", &[], &[without_serial], false),
            (
                "another hundredth",
                &[],
                &[|info| {
                    info.capture_time = info
                        .capture_time
                        .map(|time| time + chrono::TimeDelta::milliseconds(10))
                }],
                false,
            ),
            ("fraction in one only", &[], &[without_subseconds], false),
            (
                "serial and fraction, exposure differs",
                &[],
                &[other_exposure],
                true,
            ),
            (
                "no serial, exposed alike",
                &[without_serial],
                &[without_serial],
                true,
            ),
            (
                "no serial, another ISO",
                &[without_serial],
                &[without_serial, other_exposure],
                false,
            ),
            (
                "no serial, another shutter speed",
                &[without_serial],
                &[without_serial, |info| {
                    info.shooting.shutter_seconds = Some(0.004)
                }],
                false,
            ),
            (
                "no serial, another aperture",
                &[without_serial],
                &[without_serial, |info| info.shooting.f_number = Some(2.8)],
                false,
            ),
            (
                "no serial, another focal length",
                &[without_serial],
                &[without_serial, |info| {
                    info.shooting.focal_length_millimetres = Some(85.0)
                }],
                false,
            ),
            (
                "no serial, another lens",
                &[without_serial],
                &[without_serial, |info| info.shooting.lens = None],
                false,
            ),
            (
                "no fraction, another ISO",
                &[without_subseconds],
                &[without_subseconds, other_exposure],
                false,
            ),
            (
                "no serial and no exposure data to compare",
                &[without_serial, |info| {
                    info.shooting = ShootingData::default()
                }],
                &[without_serial, |info| {
                    info.shooting = ShootingData::default()
                }],
                false,
            ),
        ];

        for (case, ours, theirs, is_same) in cases {
            let identity = |changes: &[Change]| {
                let mut info = a_shot();
                for change in std::iter::once(&unchanged).chain(changes) {
                    change(&mut info);
                }
                ShotIdentity::of("_95A0528", &info).unwrap()
            };

            assert_eq!(
                identity(ours).is_same_shot(&identity(theirs)),
                is_same,
                "{case}"
            );
        }
    }

    #[test]
    fn the_name_on_the_card_is_part_of_the_shot_and_its_letter_case_is_not() {
        let identity = |stem| ShotIdentity::of(stem, &a_shot()).unwrap();

        assert!(identity("DSC_0001").is_same_shot(&identity("dsc_0001")));
        assert!(!identity("DSC_0001").is_same_shot(&identity("DSC_0002")));
    }
}
