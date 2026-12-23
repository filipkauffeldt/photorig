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
mod second_half;
mod source_facts;
mod watermark;

pub(crate) use copies::{copy_folder_for, save_copy};
pub(crate) use log::{LogLine, append_to_upload_log, format_log_line, result_of};
pub(crate) use metadata::embed_in_upright_jpeg;
pub(crate) use options::{
    DEFAULT_SIZE_LIMIT_MEGABYTES, LOWEST_JPEG_QUALITY, PairedFiles, SIZE_LIMIT_MEGABYTES,
    SendOptions, Transmit,
};
#[cfg(test)]
pub(crate) use plan::Content;
pub(crate) use plan::{
    PlannedFile, SendRequest, name_with_extension, photo_files_to_send, plan_files,
    renders_from_the_raw,
};
pub(crate) use prepare::{PreparedFile, discard_prepared_file, prepare_file};
#[cfg(test)]
pub(crate) use render::RenderSpec;
pub(crate) use saved_plan::{SavedPlannedFile, restore_planned_file, save_planned_file};
pub(crate) use scratch::remove_leftovers_from_a_previous_run;
pub(crate) use second_half::{Held, SecondHalf, Stage};
pub(crate) use source_facts::{convert_to_srgb, has_grey_profile, read_source_facts};
pub(crate) use watermark::{
    DEFAULT_OPACITY_PERCENT, DEFAULT_SIZE_PERCENT, GridPosition, Watermark, WatermarkMark,
};

#[cfg(test)]
pub(crate) mod embedded_camera_tests;
#[cfg(test)]
mod preparation_tests;
