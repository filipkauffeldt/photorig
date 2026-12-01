use std::path::PathBuf;
use std::str::FromStr;

use crate::error::AppError;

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
    pub(crate) watches_for_cards: bool,
    pub(crate) card_folders: Vec<PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            folder: None,
            synthetic_count: 10_000,
            keymap: None,
            sidebar_layout: None,
            settings: None,
            config_directory: None,
            loupe_prefetch: 1,
            bench: false,
            bench_scale: 2.0,
            watches_for_cards: false,
            card_folders: Vec::new(),
        }
    }
}

pub(crate) fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Options, AppError> {
    let mut arguments = arguments.into_iter();
    let mut options = Options {
        watches_for_cards: true,
        ..Options::default()
    };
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
            "--synthetic" => options.synthetic_count = number(&flag, value()?)?,
            "--prefetch" => options.loupe_prefetch = number(&flag, value()?)?,
            "--bench-scale" => options.bench_scale = number(&flag, value()?)?,
            "--bench" => options.bench = true,
            // Anything else is for Rune, which reads the arguments itself (`--snap`, `--scene`).
            _ => {}
        }
    }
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
        assert_eq!(options.synthetic_count, 10_000);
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
