use serde::{Deserialize, Serialize};

const LONGEST_SHUTTER_SHOWN_AS_FRACTION_SECONDS: f64 = 0.3;
const MINUS_SIGN: char = '\u{2212}';

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShootingData {
    pub shutter_seconds: Option<f64>,
    pub f_number: Option<f64>,
    pub iso: Option<u32>,
    pub exposure_compensation_stops: Option<f64>,
    pub focal_length_millimetres: Option<f64>,
    pub lens: Option<String>,
}

impl ShootingData {
    pub fn shutter_text(&self) -> Option<String> {
        self.shutter_seconds.and_then(shutter_text)
    }

    pub fn aperture_text(&self) -> Option<String> {
        self.f_number.and_then(aperture_text)
    }

    pub fn iso_text(&self) -> Option<String> {
        self.iso.filter(|iso| *iso > 0).map(|iso| iso.to_string())
    }

    pub fn exposure_compensation_text(&self) -> Option<String> {
        self.exposure_compensation_stops
            .and_then(exposure_compensation_text)
    }

    pub fn focal_length_text(&self) -> Option<String> {
        self.focal_length_millimetres.and_then(focal_length_text)
    }

    pub fn exposure_summary(&self) -> String {
        let iso = self.iso_text().map(|iso| format!("ISO {iso}"));
        let compensation = self
            .exposure_compensation_text()
            .map(|stops| stops.replacen('-', &MINUS_SIGN.to_string(), 1));
        [self.shutter_text(), self.aperture_text(), iso, compensation]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("  ")
    }

    pub fn focal_length_summary(&self) -> String {
        self.focal_length_text()
            .map(|millimetres| format!("{millimetres} mm"))
            .unwrap_or_default()
    }
}

fn shutter_text(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    Some(match seconds < LONGEST_SHUTTER_SHOWN_AS_FRACTION_SECONDS {
        true => format!("1/{}", (1.0 / seconds).round() as u64),
        false => format!("{} s", trimmed_decimal(seconds, 1)),
    })
}

fn aperture_text(f_number: f64) -> Option<String> {
    (f_number.is_finite() && f_number > 0.0).then(|| format!("f/{}", trimmed_decimal(f_number, 1)))
}

fn exposure_compensation_text(stops: f64) -> Option<String> {
    let to_a_tenth = (stops * 10.0).round() / 10.0;
    (stops.is_finite() && to_a_tenth != 0.0).then(|| format!("{to_a_tenth:+.1}"))
}

fn focal_length_text(millimetres: f64) -> Option<String> {
    (millimetres.is_finite() && millimetres > 0.0).then(|| trimmed_decimal(millimetres, 1))
}

fn trimmed_decimal(value: f64, decimals: usize) -> String {
    let fixed = format!("{value:.decimals$}");
    match fixed.contains('.') {
        true => fixed.trim_end_matches('0').trim_end_matches('.').to_owned(),
        false => fixed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot() -> ShootingData {
        ShootingData {
            shutter_seconds: Some(1.0 / 500.0),
            f_number: Some(4.0),
            iso: Some(1600),
            exposure_compensation_stops: Some(-1.0 / 3.0),
            focal_length_millimetres: Some(35.0),
            lens: Some("NIKKOR Z 24-70mm f/2.8 S".into()),
        }
    }

    #[test]
    fn the_exposure_row_lists_shutter_aperture_iso_and_compensation() {
        assert_eq!(
            shot().exposure_summary(),
            "1/500  f/4  ISO 1600  \u{2212}0.3"
        );
    }

    #[test]
    fn the_exposure_row_leaves_out_a_compensation_of_zero() {
        let level = ShootingData {
            exposure_compensation_stops: Some(0.0),
            ..shot()
        };

        assert_eq!(level.exposure_summary(), "1/500  f/4  ISO 1600");
    }

    #[test]
    fn the_exposure_row_skips_what_the_file_does_not_say() {
        let only_iso = ShootingData {
            iso: Some(200),
            ..ShootingData::default()
        };

        assert_eq!(only_iso.exposure_summary(), "ISO 200");
        assert_eq!(ShootingData::default().exposure_summary(), "");
    }

    #[test]
    fn long_exposures_read_in_seconds() {
        let at = |seconds: f64| ShootingData {
            shutter_seconds: Some(seconds),
            ..ShootingData::default()
        };

        assert_eq!(at(0.4).shutter_text().as_deref(), Some("0.4 s"));
        assert_eq!(at(2.0).shutter_text().as_deref(), Some("2 s"));
        assert_eq!(at(30.0).shutter_text().as_deref(), Some("30 s"));
        assert_eq!(at(0.25).shutter_text().as_deref(), Some("1/4"));
    }

    #[test]
    fn apertures_keep_one_decimal_only_when_they_have_one() {
        let at = |f_number: f64| ShootingData {
            f_number: Some(f_number),
            ..ShootingData::default()
        };

        assert_eq!(at(2.8).aperture_text().as_deref(), Some("f/2.8"));
        assert_eq!(at(5.6).aperture_text().as_deref(), Some("f/5.6"));
        assert_eq!(at(11.0).aperture_text().as_deref(), Some("f/11"));
    }

    #[test]
    fn compensation_text_carries_its_sign_and_vanishes_at_zero() {
        let at = |stops: f64| ShootingData {
            exposure_compensation_stops: Some(stops),
            ..ShootingData::default()
        };

        assert_eq!(
            at(0.7).exposure_compensation_text().as_deref(),
            Some("+0.7")
        );
        assert_eq!(
            at(-2.0).exposure_compensation_text().as_deref(),
            Some("-2.0")
        );
        assert_eq!(at(0.0).exposure_compensation_text(), None);
    }

    #[test]
    fn focal_length_reads_in_millimetres() {
        assert_eq!(shot().focal_length_summary(), "35 mm");
        let fractional = ShootingData {
            focal_length_millimetres: Some(24.5),
            ..ShootingData::default()
        };
        assert_eq!(fractional.focal_length_summary(), "24.5 mm");
        assert_eq!(ShootingData::default().focal_length_summary(), "");
    }
}
