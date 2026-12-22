const PASSIVE_WITH_PROGRESS: &str = "/P";
const RELAUNCH_WHEN_DONE: &str = "/R";
const KEEP_EXISTING_SHORTCUTS: &str = "/NS";

pub(crate) fn installer_arguments() -> Vec<String> {
    [
        PASSIVE_WITH_PROGRESS,
        RELAUNCH_WHEN_DONE,
        KEEP_EXISTING_SHORTCUTS,
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}
