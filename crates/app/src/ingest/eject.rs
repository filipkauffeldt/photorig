use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Output};

use photorig_core::path::drive_designator;

#[derive(Debug, thiserror::Error)]
pub(crate) enum EjectError {
    #[error("No eject tool")]
    NoTool,
    #[error("No device")]
    NoDevice,
    #[error("{0}")]
    Refused(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    program: &'static str,
    arguments: Vec<String>,
    required: bool,
}

type Plan = Vec<Step>;

pub(crate) fn eject_card(mount_point: &Path) -> Result<(), EjectError> {
    let plans = plans_for_this_platform(mount_point)?;
    run_until_one_plan_works(plans)
}

fn plans_for_this_platform(mount_point: &Path) -> Result<Vec<Plan>, EjectError> {
    if cfg!(target_os = "windows") {
        windows_plans(mount_point)
    } else if cfg!(target_os = "macos") {
        Ok(macos_plans(mount_point))
    } else {
        Ok(linux_plans(mounted_device(mount_point), mount_point))
    }
}

#[cfg(target_os = "linux")]
fn mounted_device(mount_point: &Path) -> Option<String> {
    super::media::device_mounted_at(mount_point)
}

#[cfg(not(target_os = "linux"))]
fn mounted_device(_mount_point: &Path) -> Option<String> {
    None
}

fn linux_plans(device: Option<String>, mount_point: &Path) -> Vec<Plan> {
    let through_udisks = device.map(|device| {
        vec![
            step(
                "udisksctl",
                ["unmount", "-b", &format!("/dev/{device}")],
                true,
            ),
            step(
                "udisksctl",
                [
                    "power-off",
                    "-b",
                    &format!("/dev/{}", whole_disk_of(&device)),
                ],
                false,
            ),
        ]
    });
    let through_gio = vec![step(
        "gio",
        ["mount", "-e", &mount_point.to_string_lossy()],
        true,
    )];
    through_udisks.into_iter().chain([through_gio]).collect()
}

fn whole_disk_of(partition: &str) -> &str {
    let numbered_with_p = partition.starts_with("mmcblk") || partition.starts_with("nvme");
    let without_number = partition.trim_end_matches(|character: char| character.is_ascii_digit());
    match (numbered_with_p, without_number.strip_suffix('p')) {
        (true, Some(disk)) if !disk.is_empty() => disk,
        (true, _) => partition,
        (false, _) => without_number,
    }
}

fn windows_plans(mount_point: &Path) -> Result<Vec<Plan>, EjectError> {
    let drive = drive_designator(mount_point).ok_or(EjectError::NoDevice)?;
    let script = format!(
        "(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{drive}').InvokeVerb('Eject')"
    );
    Ok(vec![vec![step(
        "powershell",
        ["-NoProfile", "-NonInteractive", "-Command", &script],
        true,
    )]])
}

fn macos_plans(mount_point: &Path) -> Vec<Plan> {
    vec![vec![step(
        "diskutil",
        ["eject", &mount_point.to_string_lossy()],
        true,
    )]]
}

fn step<'a>(
    program: &'static str,
    arguments: impl IntoIterator<Item = &'a str>,
    required: bool,
) -> Step {
    Step {
        program,
        arguments: arguments.into_iter().map(str::to_owned).collect(),
        required,
    }
}

fn run_until_one_plan_works(plans: Vec<Plan>) -> Result<(), EjectError> {
    let mut last_failure = EjectError::NoTool;
    for plan in plans {
        match run_plan(&plan) {
            Ok(()) => return Ok(()),
            Err(EjectError::NoTool) => {}
            Err(failure) => last_failure = failure,
        }
    }
    Err(last_failure)
}

fn run_plan(plan: &[Step]) -> Result<(), EjectError> {
    for step in plan {
        match run_step(step) {
            Err(failure) if step.required => return Err(failure),
            Err(_) | Ok(()) => {}
        }
    }
    Ok(())
}

fn run_step(step: &Step) -> Result<(), EjectError> {
    let mut command = Command::new(step.program);
    command.args(&step.arguments);
    hide_console_window(&mut command);
    let output = command.output().map_err(|failure| match failure.kind() {
        ErrorKind::NotFound => EjectError::NoTool,
        _ => EjectError::Refused(failure.to_string()),
    })?;
    match output.status.success() {
        true => Ok(()),
        false => Err(EjectError::Refused(first_line_of_complaint(&output))),
    }
}

#[cfg(windows)]
fn hide_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console_window(_command: &mut Command) {}

fn first_line_of_complaint(output: &Output) -> String {
    let complaint = String::from_utf8_lossy(&output.stderr);
    let complaint = match complaint.trim().is_empty() {
        true => String::from_utf8_lossy(&output.stdout),
        false => complaint,
    };
    let line = complaint.lines().next().unwrap_or("").trim();
    let line = line
        .rsplit_once(": ")
        .map_or(line, |(_, reason)| reason)
        .trim_end_matches('.');
    match line.is_empty() {
        true => "Refused".to_owned(),
        false => line.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn programs(plans: &[Plan]) -> Vec<Vec<&str>> {
        plans
            .iter()
            .map(|plan| plan.iter().map(|step| step.program).collect())
            .collect()
    }

    #[test]
    fn linux_unmounts_the_partition_then_powers_off_the_whole_disk() {
        let plans = linux_plans(Some("sdb1".to_owned()), Path::new("/media/a/NIKON"));

        let udisks = &plans[0];
        assert_eq!(udisks[0].arguments, ["unmount", "-b", "/dev/sdb1"]);
        assert!(udisks[0].required);
        assert_eq!(udisks[1].arguments, ["power-off", "-b", "/dev/sdb"]);
        assert!(!udisks[1].required);
    }

    #[test]
    fn linux_falls_back_to_gio_when_udisks_is_missing() {
        let plans = linux_plans(Some("sdb1".to_owned()), Path::new("/media/a/NIKON"));

        assert_eq!(
            programs(&plans),
            [vec!["udisksctl", "udisksctl"], vec!["gio"]]
        );
        assert_eq!(plans[1][0].arguments, ["mount", "-e", "/media/a/NIKON"]);
    }

    #[test]
    fn linux_without_a_known_device_only_tries_gio() {
        let plans = linux_plans(None, Path::new("/media/a/NIKON"));

        assert_eq!(programs(&plans), [vec!["gio"]]);
    }

    #[test]
    fn the_whole_disk_drops_the_partition_number_of_each_kind_of_device() {
        assert_eq!(whole_disk_of("sdb1"), "sdb");
        assert_eq!(whole_disk_of("mmcblk0p1"), "mmcblk0");
        assert_eq!(whole_disk_of("nvme1n1p2"), "nvme1n1");
        assert_eq!(whole_disk_of("mmcblk0"), "mmcblk0");
    }

    #[test]
    fn windows_ejects_the_drive_through_the_shell_verb() {
        let plans = windows_plans(Path::new(r"\\?\D:\")).unwrap();

        let script = plans[0][0].arguments.last().unwrap();
        assert_eq!(plans[0][0].program, "powershell");
        assert!(script.contains("ParseName('D:')") && script.contains("InvokeVerb('Eject')"));
    }

    #[test]
    fn windows_cannot_eject_a_path_that_is_not_a_drive() {
        assert!(matches!(
            windows_plans(Path::new("/media/card")),
            Err(EjectError::NoDevice)
        ));
    }

    #[test]
    fn macos_ejects_the_mount_point_with_diskutil() {
        let plans = macos_plans(Path::new("/Volumes/NIKON D5"));

        assert_eq!(plans[0][0].program, "diskutil");
        assert_eq!(plans[0][0].arguments, ["eject", "/Volumes/NIKON D5"]);
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_is_not_installed_is_skipped_and_the_next_plan_runs() {
        let missing = vec![step("photorig-no-such-tool", ["x"], true)];
        let works = vec![step("true", [], true)];

        assert!(run_until_one_plan_works(vec![missing, works]).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn a_tool_that_refuses_reports_its_reason() {
        let refuses = vec![step(
            "sh",
            ["-c", "echo 'Error unmounting: target is busy.' >&2; exit 1"],
            true,
        )];

        let failure = run_until_one_plan_works(vec![refuses]).unwrap_err();

        assert_eq!(failure.to_string(), "target is busy");
    }

    #[cfg(unix)]
    #[test]
    fn an_optional_step_that_fails_does_not_fail_the_plan() {
        let plan = vec![step("true", [], true), step("false", [], false)];

        assert!(run_until_one_plan_works(vec![plan]).is_ok());
    }

    #[test]
    fn with_no_tool_at_all_the_eject_says_so() {
        let missing = vec![step("photorig-no-such-tool", ["x"], true)];

        assert!(matches!(
            run_until_one_plan_works(vec![missing]),
            Err(EjectError::NoTool)
        ));
    }
}
