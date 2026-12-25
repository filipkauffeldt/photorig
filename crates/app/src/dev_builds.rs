use photorig_update::{DevBuild, DevIdentity, DevList, UpdateError};

const SHORT_COMMIT_DIGITS: usize = 7;

/// The listed build of main, if it is newer than the one that runs.
pub(crate) fn newer_build<'list>(
    running: &DevIdentity,
    list: &'list DevList,
) -> Result<Option<&'list DevBuild>, UpdateError> {
    if list.published < running.built {
        return Err(UpdateError::ListOlderThanBuild);
    }
    let is_newer =
        |build: &&DevBuild| build.commit != running.commit && build.built > running.built;
    Ok(list.main.as_ref().filter(is_newer))
}

pub(crate) fn short_commit(commit: &str) -> &str {
    commit.get(..SHORT_COMMIT_DIGITS).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_later_build_of_another_commit_is_newer() {
        let listed = DevBuild {
            commit: "new".to_owned(),
            built: 400,
            run: 1,
            files: Vec::new(),
        };
        let list = DevList::new(500, "dev-builds-101".to_owned(), Some(listed.clone()));
        let running = |commit: &str, built| DevIdentity {
            commit: commit.to_owned(),
            built,
        };
        for (commit, built, expected) in [
            ("old", 100, Some(&listed)),
            ("new", 100, None),
            ("local", 450, None),
        ] {
            let newer = newer_build(&running(commit, built), &list).expect("the list is current");
            assert_eq!(newer, expected, "{commit} {built}");
        }
        assert!(matches!(
            newer_build(&running("newest", 501), &list),
            Err(UpdateError::ListOlderThanBuild)
        ));
    }
}
