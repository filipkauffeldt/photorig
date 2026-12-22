use std::ops::RangeInclusive;
use std::path::PathBuf;

use photorig_transfer::IfExists;
use serde::{Deserialize, Serialize};

use super::watermark::Watermark;

pub(crate) const DEFAULT_JPEG_QUALITY: u8 = 90;
pub(crate) const LOWEST_JPEG_QUALITY: u8 = 40;
pub(crate) const DEFAULT_SIZE_LIMIT_MEGABYTES: f64 = 2.0;
pub(crate) const SIZE_LIMIT_MEGABYTES: RangeInclusive<f64> = 0.1..=100.0;
pub(crate) const DEFAULT_COPY_SUBFOLDER: &str = "sent";
pub(crate) const FIRST_SEQUENCE_NUMBER: u32 = 1;

const BYTES_PER_MEGABYTE: f64 = 1_000_000.0;
const LARGEST_SAVEABLE_BYTES: u64 = i64::MAX as u64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Transmit {
    #[default]
    Original,
    SavedAsJpeg,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum PairedFiles {
    #[default]
    Both,
    RawOnly,
    JpegOnly,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct SendOptions {
    pub(crate) if_exists: IfExists,
    pub(crate) transmit: Transmit,
    pub(crate) jpeg_quality: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) size_limit_megabytes: Option<f64>,
    pub(crate) paired_files: PairedFiles,
    pub(crate) voice_memos: bool,
    pub(crate) apply_crop: bool,
    pub(crate) convert_to_srgb: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) resize_long_edge: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) watermark: Option<Watermark>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) metadata_template: Option<PathBuf>,
    pub(crate) rename_template: String,
    pub(crate) next_sequence: u32,
    pub(crate) save_copy: bool,
    pub(crate) save_copy_folder: String,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) upload_log_folder: Option<PathBuf>,
}

impl Default for SendOptions {
    fn default() -> Self {
        Self {
            if_exists: IfExists::default(),
            transmit: Transmit::default(),
            jpeg_quality: DEFAULT_JPEG_QUALITY,
            size_limit_megabytes: None,
            paired_files: PairedFiles::default(),
            voice_memos: false,
            apply_crop: true,
            convert_to_srgb: false,
            resize_long_edge: None,
            watermark: None,
            metadata_template: None,
            rename_template: String::new(),
            next_sequence: FIRST_SEQUENCE_NUMBER,
            save_copy: false,
            save_copy_folder: DEFAULT_COPY_SUBFOLDER.to_owned(),
            upload_log_folder: None,
        }
    }
}

impl SendOptions {
    pub(crate) fn rename(&self) -> Option<String> {
        let trimmed = self.rename_template.trim();
        (!trimmed.is_empty()).then(|| trimmed.to_owned())
    }

    pub(crate) fn saves_as_jpeg(&self) -> bool {
        self.transmit == Transmit::SavedAsJpeg
    }

    pub(crate) fn size_limit_bytes(&self) -> Option<u64> {
        let megabytes = self.size_limit_megabytes.filter(|limit| *limit > 0.0)?;
        let bytes = (megabytes * BYTES_PER_MEGABYTE) as u64;
        Some(bytes.min(LARGEST_SAVEABLE_BYTES))
    }

    pub(crate) fn with_size_limit_in_range(mut self) -> Self {
        self.size_limit_megabytes = (self.size_limit_megabytes)
            .filter(|megabytes| !megabytes.is_nan())
            .map(|megabytes| {
                megabytes.clamp(*SIZE_LIMIT_MEGABYTES.start(), *SIZE_LIMIT_MEGABYTES.end())
            });
        self
    }

    pub(crate) fn jpeg_quality_in_range(&self) -> u8 {
        self.jpeg_quality.clamp(LOWEST_JPEG_QUALITY, 100)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_destination_sends_the_originals_and_replaces_what_the_server_has() {
        let options = SendOptions::default();

        assert_eq!(options.transmit, Transmit::Original);
        assert_eq!(options.if_exists, IfExists::Replace);
        assert_eq!(options.paired_files, PairedFiles::Both);
        assert!(!options.voice_memos);
        assert_eq!(options.resize_long_edge, None);
        assert!(!options.convert_to_srgb);
        assert_eq!(options.watermark, None);
    }

    #[test]
    fn an_absurd_size_limit_stays_within_what_a_saved_file_can_hold() {
        let options = SendOptions {
            size_limit_megabytes: Some(1e30),
            ..SendOptions::default()
        };

        assert_eq!(options.size_limit_bytes(), Some(i64::MAX as u64));
    }

    #[test]
    fn a_size_limit_outside_what_the_field_allows_is_brought_into_range() {
        let limited = |megabytes| {
            SendOptions {
                size_limit_megabytes: Some(megabytes),
                ..SendOptions::default()
            }
            .with_size_limit_in_range()
            .size_limit_megabytes
        };

        assert_eq!(limited(1e30), Some(100.0));
        assert_eq!(limited(f64::INFINITY), Some(100.0));
        assert_eq!(limited(-4.0), Some(0.1));
        assert_eq!(limited(2.5), Some(2.5));
        assert_eq!(limited(f64::NAN), None);
    }

    #[test]
    fn a_size_limit_counts_in_decimal_megabytes() {
        let options = SendOptions {
            size_limit_megabytes: Some(1.5),
            ..SendOptions::default()
        };

        assert_eq!(options.size_limit_bytes(), Some(1_500_000));
        assert_eq!(SendOptions::default().size_limit_bytes(), None);
    }
}
