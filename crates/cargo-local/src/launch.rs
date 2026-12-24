use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode, ExitStatus, Stdio};

use crate::LocalError;

const APP_PACKAGE: &str = "photorig-app";
const APP_BINARY: &str = "photorig";

pub(crate) fn require_build_tools() -> Result<(), LocalError> {
    // turbojpeg builds with CMake, and with NASM for its x86 code.
    let mut needed = vec![("CMake", "cmake", "--version")];
    if cfg!(any(target_arch = "x86_64", target_arch = "x86")) {
        needed.push(("NASM", "nasm", "-v"));
    }
    let missing: Vec<&'static str> = needed
        .into_iter()
        .filter(|(_, program, flag)| !answers(program, flag))
        .map(|(name, _, _)| name)
        .collect();
    match missing.is_empty() {
        true => Ok(()),
        false => Err(LocalError::MissingTools(missing)),
    }
}

fn answers(program: &str, flag: &str) -> bool {
    Command::new(program)
        .arg(flag)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

pub(crate) fn run_checkout_as_it_is(
    checkout: &Path,
    app_arguments: &[OsString],
) -> Result<ExitCode, LocalError> {
    let mut run = local_cargo();
    run.args(["run", "--release", "--package", APP_PACKAGE])
        .arg("--manifest-path")
        .arg(checkout.join("Cargo.toml"))
        .arg("--")
        .args(app_arguments);
    finish(run, Path::new("cargo"))
}

pub(crate) fn build_and_run(
    worktree: &Path,
    branch: &str,
    app_arguments: &[OsString],
) -> Result<ExitCode, LocalError> {
    let target = worktree.join("target");
    let status = local_cargo()
        .current_dir(worktree)
        .args(["build", "--release", "--locked", "--package", APP_PACKAGE])
        .env("PHOTORIG_LOCAL_NAME", branch)
        .env("CARGO_TARGET_DIR", &target)
        // why: rustup sets it for the toolchain of this checkout, not of the one being built.
        .env_remove("RUSTUP_TOOLCHAIN")
        .status();
    if !status.is_ok_and(|status| status.success()) {
        return Err(LocalError::BuildFailed);
    }
    let app = target
        .join("release")
        .join(format!("{APP_BINARY}{}", std::env::consts::EXE_SUFFIX));
    let mut run = Command::new(&app);
    run.args(app_arguments);
    finish(run, &app)
}

fn local_cargo() -> Command {
    let mut cargo = Command::new("cargo");
    cargo.env("PHOTORIG_CHANNEL", "local");
    cargo
}

fn finish(mut command: Command, program: &Path) -> Result<ExitCode, LocalError> {
    let status: ExitStatus = command.status().map_err(|error| LocalError::CannotStart {
        program: program.to_owned(),
        reason: error.to_string(),
    })?;
    Ok(match status.code() {
        Some(code) => u8::try_from(code).map_or(ExitCode::FAILURE, ExitCode::from),
        None => ExitCode::FAILURE,
    })
}
