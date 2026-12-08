pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");
pub(crate) const COMMIT: &str = env!("PHOTORIG_GIT_COMMIT");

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
}
