mod copies;
mod crop_pixels;
mod error;
mod log;
mod metadata;
mod options;
mod plan;
mod prepare;
mod render;
mod scratch;

pub(crate) use copies::{copy_folder_for, create_without_overwriting, save_copy};
pub(crate) use log::{LogLine, append_to_upload_log, format_log_line, result_of};
pub(crate) use metadata::embed_in_jpeg;
pub(crate) use options::{
    DEFAULT_SIZE_LIMIT_MEGABYTES, LOWEST_JPEG_QUALITY, PairedFiles, SendOptions, Transmit,
};
pub(crate) use plan::{PlannedFile, SendRequest, plan_files};
pub(crate) use prepare::prepare_file;
pub(crate) use scratch::remove_leftovers_from_a_previous_run;

#[cfg(test)]
mod preparation_tests;
