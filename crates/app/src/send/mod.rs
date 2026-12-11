mod copies;
mod crop_pixels;
mod error;
mod log;
mod metadata;
mod options;
mod plan;
mod prepare;
mod render;
mod saved_plan;
mod scratch;
mod watermark;

pub(crate) use copies::{copy_folder_for, create_without_overwriting, save_copy};
pub(crate) use log::{LogLine, append_to_upload_log, format_log_line, result_of};
pub(crate) use metadata::embed_in_upright_jpeg;
pub(crate) use options::{
    DEFAULT_SIZE_LIMIT_MEGABYTES, LOWEST_JPEG_QUALITY, PairedFiles, SIZE_LIMIT_MEGABYTES,
    SendOptions, Transmit,
};
#[cfg(test)]
pub(crate) use plan::Content;
pub(crate) use plan::{PlannedFile, SendRequest, plan_files, without_path_separators};
pub(crate) use prepare::prepare_file;
#[cfg(test)]
pub(crate) use render::RenderSpec;
pub(crate) use saved_plan::{SavedPlannedFile, restore_planned_file, save_planned_file};
pub(crate) use scratch::remove_leftovers_from_a_previous_run;
pub(crate) use watermark::{
    DEFAULT_OPACITY_PERCENT, DEFAULT_SIZE_PERCENT, GridPosition, Watermark, WatermarkMark,
};

#[cfg(test)]
mod preparation_tests;
