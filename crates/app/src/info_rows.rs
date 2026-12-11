use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InfoRow {
    File,
    Size,
    Taken,
    Camera,
    Lens,
    Exposure,
    Focal,
    Rating,
    Histogram,
}

impl InfoRow {
    pub(crate) const ALL: [InfoRow; 9] = [
        InfoRow::File,
        InfoRow::Size,
        InfoRow::Taken,
        InfoRow::Camera,
        InfoRow::Lens,
        InfoRow::Exposure,
        InfoRow::Focal,
        InfoRow::Rating,
        InfoRow::Histogram,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            InfoRow::File => "File",
            InfoRow::Size => "Size",
            InfoRow::Taken => "Taken",
            InfoRow::Camera => "Camera",
            InfoRow::Lens => "Lens",
            InfoRow::Exposure => "Exposure",
            InfoRow::Focal => "Focal",
            InfoRow::Rating => "Rating",
            InfoRow::Histogram => "Histogram",
        }
    }

    pub(crate) fn key(self) -> &'static str {
        match self {
            InfoRow::File => "info-row-file",
            InfoRow::Size => "info-row-size",
            InfoRow::Taken => "info-row-taken",
            InfoRow::Camera => "info-row-camera",
            InfoRow::Lens => "info-row-lens",
            InfoRow::Exposure => "info-row-exposure",
            InfoRow::Focal => "info-row-focal",
            InfoRow::Rating => "info-row-rating",
            InfoRow::Histogram => "info-row-histogram",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct HiddenInfoRows(Vec<InfoRow>);

impl HiddenInfoRows {
    pub(crate) fn shows(&self, row: InfoRow) -> bool {
        !self.0.contains(&row)
    }

    pub(crate) fn toggle(&mut self, row: InfoRow) {
        let hidden = match self.shows(row) {
            true => self.0.iter().copied().chain([row]).collect(),
            false => self.0.iter().copied().filter(|&kept| kept != row).collect(),
        };
        self.0 = in_display_order(hidden);
    }

    pub(crate) fn shown(&self) -> impl Iterator<Item = InfoRow> + '_ {
        InfoRow::ALL.into_iter().filter(|&row| self.shows(row))
    }
}

fn in_display_order(hidden: Vec<InfoRow>) -> Vec<InfoRow> {
    InfoRow::ALL
        .into_iter()
        .filter(|row| hidden.contains(row))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn every_row_shows_by_default_and_for_settings_files_written_before_the_switches() {
        let older: Settings = toml::from_str("[general]\nauto_advance = true\n").unwrap();

        for row in InfoRow::ALL {
            assert!(Settings::default().general.hidden_info_rows.shows(row));
            assert!(older.general.hidden_info_rows.shows(row));
        }
    }

    #[test]
    fn hidden_rows_are_saved_by_name_in_display_order() {
        let mut settings = Settings::default();
        settings.general.hidden_info_rows.toggle(InfoRow::Histogram);
        settings.general.hidden_info_rows.toggle(InfoRow::Size);

        let saved = settings.to_toml().unwrap();
        let read_back: Settings = toml::from_str(&saved).unwrap();

        let size_at = saved.find("\"size\"").expect("size is saved by name");
        let histogram_at = saved
            .find("\"histogram\"")
            .expect("histogram is saved by name");
        assert!(size_at < histogram_at, "{saved}");
        assert_eq!(
            read_back.general.hidden_info_rows,
            settings.general.hidden_info_rows
        );
    }

    #[test]
    fn hidden_rows_read_back_from_settings_toml() {
        let read: Settings =
            toml::from_str("[general]\nhidden_info_rows = [\"camera\", \"rating\"]\n").unwrap();

        let shown: Vec<InfoRow> = read.general.hidden_info_rows.shown().collect();

        assert_eq!(
            shown,
            [
                InfoRow::File,
                InfoRow::Size,
                InfoRow::Taken,
                InfoRow::Lens,
                InfoRow::Exposure,
                InfoRow::Focal,
                InfoRow::Histogram,
            ]
        );
    }

    #[test]
    fn toggling_a_hidden_row_shows_it_again() {
        let mut hidden = HiddenInfoRows::default();
        hidden.toggle(InfoRow::Lens);
        hidden.toggle(InfoRow::Lens);

        assert!(hidden.shows(InfoRow::Lens));
        assert_eq!(hidden, HiddenInfoRows::default());
    }
}
