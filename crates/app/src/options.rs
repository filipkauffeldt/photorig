use std::path::PathBuf;
use std::str::FromStr;

use crate::error::AppError;
use crate::folder_dialog::FolderDialogBackend;
use crate::update_source::SuppliedUpdateSource;

const SYNTHETIC_COUNT_FOR_SCENES_AND_BENCH: u32 = 10_000;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Options {
    pub(crate) folder: Option<PathBuf>,
    pub(crate) synthetic_count: u32,
    pub(crate) keymap: Option<PathBuf>,
    pub(crate) sidebar_layout: Option<PathBuf>,
    pub(crate) settings: Option<PathBuf>,
    pub(crate) config_directory: Option<PathBuf>,
    pub(crate) loupe_prefetch: usize,
    pub(crate) bench: bool,
    pub(crate) bench_scale: f32,
    pub(crate) memory_scenario: Option<String>,
    pub(crate) ingest_destination: Option<PathBuf>,
    pub(crate) second_folder: Option<PathBuf>,
    pub(crate) watches_for_cards: bool,
    pub(crate) card_folders: Vec<PathBuf>,
    pub(crate) folder_dialog: FolderDialogBackend,
    pub(crate) update_source: Option<SuppliedUpdateSource>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: None,
            synthetic_count: 0,
            keymap: None,
            sidebar_layout: None,
            settings: None,
            config_directory: None,
            loupe_prefetch: 1,
            bench: false,
            bench_scale: 2.0,
            memory_scenario: None,
            ingest_destination: None,
            second_folder: None,
            watches_for_cards: false,
            card_folders: Vec::new(),
            folder_dialog: FolderDialogBackend::default(),
            update_source: None,
        }
    }
}

pub(crate) fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Options, AppError> {
    let mut arguments = arguments.into_iter();
    let mut options = Options {
        watches_for_cards: true,
        folder_dialog: FolderDialogBackend::Native,
        ..Options::default()
    };
    let mut requested_synthetic_count = None;
    let mut starts_from_a_scene = false;
    while let Some(flag) = arguments.next() {
        let mut value = || {
            arguments
                .next()
                .ok_or_else(|| AppError::MissingFlagValue { flag: flag.clone() })
        };
        match flag.as_str() {
            "--folder" => options.folder = Some(PathBuf::from(value()?)),
            "--card" => options.card_folders.push(PathBuf::from(value()?)),
            "--keymap" => options.keymap = Some(PathBuf::from(value()?)),
            "--settings" => options.settings = Some(PathBuf::from(value()?)),
            "--sidebar-layout" => options.sidebar_layout = Some(PathBuf::from(value()?)),
            "--config" => options.config_directory = Some(PathBuf::from(value()?)),
            "--synthetic" => requested_synthetic_count = Some(number(&flag, value()?)?),
            "--prefetch" => options.loupe_prefetch = number(&flag, value()?)?,
            "--bench-scale" => options.bench_scale = number(&flag, value()?)?,
            "--bench" => options.bench = true,
            "--bench-memory" => options.memory_scenario = Some(value()?),
            "--ingest-to" => options.ingest_destination = Some(PathBuf::from(value()?)),
            "--second-folder" => options.second_folder = Some(PathBuf::from(value()?)),
            "--scene" => starts_from_a_scene = true,
            _ => {}
        }
    }
    let needs_sample_photos = (starts_from_a_scene || options.bench) && options.folder.is_none();
    options.synthetic_count = requested_synthetic_count.unwrap_or(match needs_sample_photos {
        true => SYNTHETIC_COUNT_FOR_SCENES_AND_BENCH,
        false => 0,
    });
    Ok(options)
}

fn number<Number: FromStr>(flag: &str, value: String) -> Result<Number, AppError> {
    value.parse().map_err(|_| AppError::InvalidFlagValue {
        flag: flag.to_owned(),
        value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> Result<Options, AppError> {
        parse(words.iter().map(|word| (*word).to_owned()))
    }

    #[test]
    fn reads_its_own_flags_and_leaves_the_rest_alone() {
        let options = parse_words(&[
            "--snap",
            "out.png",
            "--folder",
            "/photos",
            "--config",
            "/settings",
            "--prefetch",
            "2",
        ])
        .unwrap();

        assert_eq!(options.folder, Some(PathBuf::from("/photos")));
        assert_eq!(options.config_directory, Some(PathBuf::from("/settings")));
        assert_eq!(options.loupe_prefetch, 2);
        assert_eq!(options.synthetic_count, 0);
    }

    #[test]
    fn makes_up_photos_only_when_asked_or_for_a_scene_or_bench_without_a_folder() {
        let synthetic_count = |words: &[&str]| parse_words(words).unwrap().synthetic_count;

        assert_eq!(synthetic_count(&[]), 0);
        assert_eq!(synthetic_count(&["--snap", "out.png"]), 0);
        assert_eq!(synthetic_count(&["--synthetic", "25"]), 25);
        assert_eq!(synthetic_count(&["--scene", "single"]), 10_000);
        assert_eq!(synthetic_count(&["--bench"]), 10_000);
        assert_eq!(
            synthetic_count(&["--scene", "single", "--synthetic", "25"]),
            25
        );
        assert_eq!(synthetic_count(&["--bench", "--folder", "/photos"]), 0);
    }

    #[test]
    fn rejects_a_missing_or_unparseable_value() {
        assert!(matches!(
            parse_words(&["--folder"]),
            Err(AppError::MissingFlagValue { .. })
        ));
        assert!(matches!(
            parse_words(&["--synthetic", "many"]),
            Err(AppError::InvalidFlagValue { .. })
        ));
    }
}
