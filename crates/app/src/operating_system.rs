use std::sync::OnceLock;

static DESCRIPTION: OnceLock<String> = OnceLock::new();

pub(crate) fn describe_in_the_background() {
    std::thread::Builder::new()
        .name("operating-system".into())
        .spawn(|| {
            description();
        })
        .ok();
}

pub(crate) fn description() -> &'static str {
    DESCRIPTION.get_or_init(describe)
}

pub(crate) fn description_if_known() -> &'static str {
    DESCRIPTION
        .get()
        .map_or(std::env::consts::OS, String::as_str)
}

fn describe() -> String {
    let name = std::env::consts::OS;
    match version_details() {
        Some(details) => format!("{name} {details}"),
        None => name.to_owned(),
    }
}

#[cfg(target_os = "linux")]
fn version_details() -> Option<String> {
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease")
        .ok()
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty());
    let distribution = std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|text| pretty_name_in(&text));
    match (kernel, distribution) {
        (Some(kernel), Some(distribution)) => Some(format!("{kernel} ({distribution})")),
        (Some(kernel), None) => Some(kernel),
        (None, distribution) => distribution,
    }
}

#[cfg(windows)]
fn version_details() -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("cmd")
        .args(["/C", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(target_os = "macos")]
fn version_details() -> Option<String> {
    let output = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn version_details() -> Option<String> {
    None
}

#[cfg(any(target_os = "linux", test))]
fn pretty_name_in(os_release: &str) -> Option<String> {
    os_release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|value| value.trim().trim_matches('"').to_owned())
        .filter(|name| !name.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_distribution_from_an_os_release_file() {
        let file = "NAME=\"Ubuntu\"\nPRETTY_NAME=\"Ubuntu 24.04.3 LTS\"\nID=ubuntu\n";

        assert_eq!(pretty_name_in(file).as_deref(), Some("Ubuntu 24.04.3 LTS"));
        assert_eq!(pretty_name_in("ID=ubuntu\n"), None);
    }

    #[test]
    fn the_description_starts_with_the_operating_system_name() {
        assert!(description().starts_with(std::env::consts::OS));
    }
}
