use photorig_update::DevIdentity;

pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const COMMIT: &str = env!("PHOTORIG_GIT_COMMIT");

const REPOSITORY_URL: &str = "https://github.com/filipkauffeldt/photorig";
const UNKNOWN_COMMIT: &str = "unknown";

pub(crate) fn dev_identity() -> Option<DevIdentity> {
    // The publisher reads the marker out of the program, so it must stay in it whole.
    let marker = std::hint::black_box(env!("PHOTORIG_BUILD_MARKER"));
    let built = env!("PHOTORIG_BUILD_SECONDS").parse().ok()?;
    DevIdentity::from_marker(marker, built)
}

pub(crate) fn source_code_url() -> String {
    source_code_url_at(COMMIT)
}

fn source_code_url_at(commit: &str) -> String {
    match commit {
        UNKNOWN_COMMIT => REPOSITORY_URL.to_owned(),
        known => format!("{REPOSITORY_URL}/tree/{known}"),
    }
}

pub(crate) fn version_with_commit() -> String {
    format!("{VERSION} · {COMMIT}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_followed_by_the_commit_it_was_built_from() {
        assert_eq!(version_with_commit(), format!("{VERSION} · {COMMIT}"));
        assert!(!COMMIT.is_empty());
    }

    #[test]
    fn the_source_link_points_at_the_commit_the_build_was_made_from() {
        assert_eq!(
            source_code_url_at("385ef04"),
            "https://github.com/filipkauffeldt/photorig/tree/385ef04"
        );
    }

    #[test]
    fn the_source_link_points_at_the_repository_when_the_commit_is_unknown() {
        assert_eq!(
            source_code_url_at("unknown"),
            "https://github.com/filipkauffeldt/photorig"
        );
    }

    #[test]
    fn this_builds_source_link_is_the_url_for_its_own_commit() {
        assert_eq!(source_code_url(), source_code_url_at(COMMIT));
    }
}
