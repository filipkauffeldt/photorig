#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action_names;
mod app;
mod bench;
mod build_info;
mod chords;
mod clip_picture;
mod config_files;
mod contained_panic;
mod crash_log;
mod crop_clipboard;
mod crop_frame;
mod crop_geometry;
mod crop_picture;
mod crop_shape;
mod crop_tool;
mod decode;
mod desktop_entry;
mod detail_region;
mod dev_builds;
mod diagnostics;
mod dispatch;
mod display_color;
mod drag_files;
mod durable_copy;
mod error;
mod external_editor;
mod facts;
mod file_ops;
mod focus_geometry;
mod folder_history;
mod folder_identity;
mod freed_pictures;
#[cfg(test)]
mod headless_tests;
mod held_crop;
mod histogram;
mod inbox;
mod info_rows;
mod ingest;
mod jpeg_thumbnail;
mod keymap_file;
mod keys;
mod latest_request_worker;
mod library;
mod licence_text;
mod loader;
mod local_first_run;
mod metadata;
mod notices;
mod operating_system;
mod options;
mod panels;
mod picture_file;
mod problem;
mod recent_templates;
mod release_data;
mod release_notes;
mod sample;
mod saved_filters;
mod saved_folder_view;
mod saved_marks;
mod saved_path;
mod saved_state;
mod scenes;
mod send;
mod settings;
mod shooting_info;
mod sidebar_layout;
#[cfg(test)]
mod sidebar_tests;
mod spelling;
mod state;
mod stop_geometry;
mod strip_geometry;
mod switcher_fit;
mod synthetic;
mod template_draft;
mod template_name;
mod theme;
mod thumbnails_per_row;
mod update_source;
mod upload;
mod view;
mod view_text;
mod voice_memo;
mod work_gate;
mod zoom_geometry;

use std::process::ExitCode;

use photorig_core::Channel;

use crate::error::{AppError, describe};

fn main() -> ExitCode {
    if let Some(self_test) = photorig_update::run_self_test_if_requested(
        env!("CARGO_PKG_VERSION"),
        build_info::dev_identity().as_ref(),
    ) {
        return exit_code_of_update_self_test(self_test);
    }
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("photorig: {}", describe(&error));
            ExitCode::FAILURE
        }
    }
}

fn exit_code_of_update_self_test(self_test: Result<(), photorig_update::UpdateError>) -> ExitCode {
    match self_test {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("photorig: update self-test failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), AppError> {
    freed_pictures::return_freed_pictures_to_the_system();
    let options = options::parse(std::env::args().skip(1))?;
    if options.prints_channel {
        println!("{}", Channel::CURRENT.word());
        return Ok(());
    }
    release_data::refuse_the_release_apps_data(&options)?;
    if let Some(scenario) = &options.memory_scenario {
        return bench::run_memory_scenario(&options, scenario);
    }
    if options.bench {
        return bench::run(&options);
    }
    install_crash_logging(&options);
    send::remove_leftovers_from_a_previous_run();
    use_executable_icon_for_windows();
    desktop_entry::match_windows_to_the_desktop_entry();
    app::build(&options)?.run();
    Ok(())
}

fn install_crash_logging(options: &options::Options) {
    let directory = options
        .config_directory
        .clone()
        .or_else(config_files::default_directory);
    if let Some(directory) = directory {
        crash_log::install_panic_hook(
            config_files::crash_log_folder(&directory),
            options.config_directory.is_some(),
        );
    }
}

#[cfg(windows)]
fn use_executable_icon_for_windows() {
    const EXECUTABLE_ICON_RESOURCE_ID: u16 = 1;
    rune::set_app_icon_resource(EXECUTABLE_ICON_RESOURCE_ID);
}

#[cfg(not(windows))]
fn use_executable_icon_for_windows() {}
