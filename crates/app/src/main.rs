#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod action_names;
mod app;
mod bench;
mod build_info;
mod chords;
mod config_files;
mod crash_log;
mod crop_geometry;
mod decode;
mod detail_region;
mod diagnostics;
mod dispatch;
mod drag_files;
mod error;
mod external_editor;
mod facts;
mod file_ops;
mod focus_geometry;
mod folder_dialog;
mod folder_identity;
mod folder_views_file;
mod freed_pictures;
#[cfg(test)]
mod headless_tests;
mod histogram;
mod inbox;
mod ingest;
mod keys;
mod library;
mod loader;
mod memory_choices;
mod metadata;
mod operating_system;
mod options;
mod problem;
mod sample;
mod scenes;
mod send;
mod settings;
mod shooting_info;
mod sidebar_layout;
#[cfg(test)]
mod sidebar_tests;
mod state;
mod strip_geometry;
mod synthetic;
mod template_draft;
mod template_name;
mod theme;
mod upload;
mod view;
mod view_text;
mod voice_memo;
mod zoom_geometry;

use std::process::ExitCode;

use crate::error::{AppError, describe};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("cull-app: {}", describe(&error));
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), AppError> {
    let options = options::Options {
        memory: memory_choices::MemoryChoices::from_environment(),
        ..options::parse(std::env::args().skip(1))?
    };
    if options.memory.caps_the_mmap_threshold {
        freed_pictures::return_freed_pictures_to_the_system();
    }
    if let Some(scenario) = &options.memory_scenario {
        return bench::run_memory_scenario(&options, scenario);
    }
    if options.bench {
        return bench::run(&options);
    }
    install_crash_logging(&options);
    send::remove_leftovers_from_a_previous_run();
    use_executable_icon_for_windows();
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
