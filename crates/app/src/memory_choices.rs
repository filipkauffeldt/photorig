#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoupeFullResolution {
    Always,
    CurrentPhoto,
    WhileZoomed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HistogramSource {
    ShownPicture,
    File,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct MemoryChoices {
    pub(crate) caps_the_mmap_threshold: bool,
    pub(crate) histogram_source: HistogramSource,
    pub(crate) loupe_full_resolution: LoupeFullResolution,
}

impl Default for MemoryChoices {
    fn default() -> Self {
        Self {
            caps_the_mmap_threshold: true,
            histogram_source: HistogramSource::ShownPicture,
            loupe_full_resolution: LoupeFullResolution::WhileZoomed,
        }
    }
}

impl MemoryChoices {
    pub(crate) fn from_environment() -> Self {
        Self::from_variables(|name| std::env::var(name).ok())
    }

    fn from_variables(variable: impl Fn(&str) -> Option<String>) -> Self {
        let defaults = Self::default();
        Self {
            caps_the_mmap_threshold: variable("CULL_MEMORY_THRESHOLD").as_deref() != Some("0"),
            histogram_source: match variable("CULL_HISTOGRAM_FROM_FILE").as_deref() {
                Some("1") => HistogramSource::File,
                _ => defaults.histogram_source,
            },
            loupe_full_resolution: match variable("CULL_LOUPE_FULL").as_deref() {
                Some("always") => LoupeFullResolution::Always,
                Some("current") => LoupeFullResolution::CurrentPhoto,
                _ => defaults.loupe_full_resolution,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices(variables: &[(&str, &str)]) -> MemoryChoices {
        MemoryChoices::from_variables(|name| {
            variables
                .iter()
                .find(|(set, _)| *set == name)
                .map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn every_saving_is_on_when_nothing_is_set() {
        assert_eq!(choices(&[]), MemoryChoices::default());
        assert!(MemoryChoices::default().caps_the_mmap_threshold);
    }

    #[test]
    fn each_variable_turns_its_saving_off() {
        let off = choices(&[
            ("CULL_MEMORY_THRESHOLD", "0"),
            ("CULL_HISTOGRAM_FROM_FILE", "1"),
            ("CULL_LOUPE_FULL", "always"),
        ]);

        assert!(!off.caps_the_mmap_threshold);
        assert_eq!(off.histogram_source, HistogramSource::File);
        assert_eq!(off.loupe_full_resolution, LoupeFullResolution::Always);
    }

    #[test]
    fn the_loupe_can_keep_full_resolution_for_the_current_photo_only() {
        let current = choices(&[("CULL_LOUPE_FULL", "current")]);

        assert_eq!(
            current.loupe_full_resolution,
            LoupeFullResolution::CurrentPhoto
        );
    }

    #[test]
    fn unknown_values_keep_the_defaults() {
        let unknown = choices(&[
            ("CULL_MEMORY_THRESHOLD", "yes"),
            ("CULL_HISTOGRAM_FROM_FILE", "0"),
            ("CULL_LOUPE_FULL", "sometimes"),
        ]);

        assert_eq!(unknown, MemoryChoices::default());
    }
}
