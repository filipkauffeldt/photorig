use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct ThumbnailsPerRow(f32);

impl ThumbnailsPerRow {
    pub(crate) const FEWEST: f32 = 2.0;
    pub(crate) const MOST: f32 = 6.0;

    pub(crate) fn new(per_row: f32) -> Self {
        match per_row.is_finite() {
            true => Self(per_row.clamp(Self::FEWEST, Self::MOST)),
            false => Self::default(),
        }
    }

    pub(crate) fn from_size_fraction(fraction: f32) -> Self {
        Self::new(Self::MOST * (Self::FEWEST / Self::MOST).powf(fraction.clamp(0.0, 1.0)))
    }

    pub(crate) fn size_fraction(self) -> f32 {
        (self.0 / Self::MOST).ln() / (Self::FEWEST / Self::MOST).ln()
    }

    pub(crate) fn count(self) -> f32 {
        self.0
    }

    pub(crate) fn one_fewer(self) -> Self {
        Self::new(self.0.ceil() - 1.0)
    }

    pub(crate) fn one_more(self) -> Self {
        Self::new(self.0.floor() + 1.0)
    }
}

impl Default for ThumbnailsPerRow {
    fn default() -> Self {
        Self(5.0)
    }
}

impl<'de> Deserialize<'de> for ThumbnailsPerRow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f32::deserialize(deserializer).map(Self::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_size_out_of_range_is_clamped() {
        #[derive(Deserialize)]
        struct Saved {
            per_row: ThumbnailsPerRow,
        }

        let saved: Saved = toml::from_str("per_row = 40.0").unwrap();

        assert_eq!(saved.per_row.count(), 6.0);
    }

    #[test]
    fn the_size_fraction_runs_from_six_per_row_to_two() {
        assert_eq!(ThumbnailsPerRow::from_size_fraction(0.0).count(), 6.0);
        assert!((ThumbnailsPerRow::from_size_fraction(1.0).count() - 2.0).abs() < 1e-5);
        assert!((ThumbnailsPerRow::new(2.0).size_fraction() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn key_steps_land_on_whole_thumbnails_per_row() {
        let between = ThumbnailsPerRow::new(3.4);

        assert_eq!(between.one_fewer().count(), 3.0);
        assert_eq!(between.one_more().count(), 4.0);
        assert_eq!(ThumbnailsPerRow::new(2.0).one_fewer().count(), 2.0);
        assert_eq!(ThumbnailsPerRow::new(6.0).one_more().count(), 6.0);
    }
}
