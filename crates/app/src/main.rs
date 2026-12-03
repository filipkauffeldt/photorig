mod action_names;
mod app;
mod bench;
mod chords;
mod config_files;
mod crop_geometry;
mod decode;
mod dispatch;
mod error;
mod external_editor;
mod facts;
mod file_ops;
mod focus_geometry;
mod folder_identity;
#[cfg(test)]
mod headless_tests;
mod histogram;
mod ingest;
mod keys;
mod library;
mod loader;
mod metadata;
mod options;
mod sample;
mod scenes;
mod send;
mod settings;
mod shooting_info;
mod sidebar_layout;
#[cfg(test)]
mod sidebar_tests;
mod state;
mod synthetic;
mod template_name;
mod theme;
mod upload;
mod view;
mod view_text;
mod voice_memo;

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
    let options = options::parse(std::env::args().skip(1))?;
    if options.bench {
        return bench::run(&options);
    }
    send::remove_leftovers_from_a_previous_run();
    app::build(&options)?.run();
    Ok(())
}
