use std::path::PathBuf;

use photorig_transfer::IfExists;
use serde::{Deserialize, Serialize};

use super::watermark::Watermark;

pub(crate) const DEFAULT_JPEG_QUALITY: u8 = 90;
pub(crate) const LOWEST_JPEG_QUALITY: u8 = 40;
pub(crate) const DEFAULT_SIZE_LIMIT_MEGABYTES: f64 = 2.0;
pub(crate) const DEFAULT_COPY_SUBFOLDER: &str = "sent";
pub(crate) const FIRST_SEQUENCE_NUMBER: u32 = 1;

const BYTES_PER_MEGABYTE: f64 = 1_000_000.0;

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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) resize_long_edge: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) watermark: Option<Watermark>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) metadata_template: Option<PathBuf>,
    pub(crate) rename_template: String,
    pub(crate) next_sequence: u32,
    pub(crate) save_copy: bool,
    pub(crate) save_copy_folder: String,
    #[serde(skip_serializing_if = "Option::is_none")]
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
        Some((megabytes * BYTES_PER_MEGABYTE) as u64)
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
        assert_eq!(options.watermark, None);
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
