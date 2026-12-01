mod app;
mod bench;
mod decode;
mod embedded;
mod error;
mod keys;
mod library;
mod loader;
mod metadata;
mod options;
mod sample;
mod scenes;
mod settings;
mod shooting_info;
mod sidebar_layout;
mod state;
mod synthetic;
mod theme;
mod view;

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
    app::build(&options)?.run();
    Ok(())
}

#[cfg(test)]
mod sidebar_tests;
