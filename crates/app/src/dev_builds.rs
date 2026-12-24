use photorig_update::{DevBuild, DevIdentity, DevList, DevSource, UpdateError};

const SHORT_COMMIT_DIGITS: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Suggestion {
    Nothing,
    NewerBuild(DevSource),
    MainAfter { closed_pull_request: u32 },
}

pub(crate) fn suggestion(running: &DevIdentity, list: &DevList) -> Result<Suggestion, UpdateError> {
    if list.published < running.built {
        return Err(UpdateError::ListOlderThanBuild);
    }
    if let DevSource::PullRequest(number) = running.source
        && list.pull_request(number).is_none()
    {
        return Ok(match list.main {
            Some(_) => Suggestion::MainAfter {
                closed_pull_request: number,
            },
            None => Suggestion::Nothing,
        });
    }
    let has_newer = (list.build_of(running.source)).is_some_and(|build| is_newer(build, running));
    Ok(match has_newer {
        true => Suggestion::NewerBuild(running.source),
        false => Suggestion::Nothing,
    })
}

pub(crate) fn is_newer(build: &DevBuild, running: &DevIdentity) -> bool {
    build.commit != running.commit && build.built > running.built
}

pub(crate) fn name_of(source: DevSource, list: Option<&DevList>) -> String {
    match source {
        DevSource::Main => "main".to_owned(),
        DevSource::PullRequest(number) => match list.and_then(|list| list.pull_request(number)) {
            Some(pull_request) => format!("#{number} {}", pull_request.title),
            None => format!("#{number}"),
        },
    }
}

pub(crate) fn short_commit(commit: &str) -> &str {
    commit.get(..SHORT_COMMIT_DIGITS).unwrap_or(commit)
}

#[cfg(test)]
mod tests {
    use photorig_update::DevPullRequest;

    use super::*;

    fn build(commit: &str, built: u64) -> DevBuild {
        DevBuild {
            commit: commit.to_owned(),
            built,
            run: 1,
            files: Vec::new(),
        }
    }

    #[test]
    fn suggests_a_newer_build_of_the_same_source_or_main_once_the_pull_request_is_gone() {
        use DevSource::{Main, PullRequest};
        use Suggestion::{MainAfter, NewerBuild, Nothing};
        let list = DevList::new(
            500,
            "dev-builds-101".to_owned(),
            Some(build("new", 400)),
            vec![DevPullRequest {
                number: 284,
                title: "Copy a crop".to_owned(),
                build: Some(build("head", 300)),
            }],
        );
        let closed = MainAfter {
            closed_pull_request: 249,
        };
        for (source, commit, built, expected) in [
            (Main, "old", 100, NewerBuild(Main)),
            (Main, "new", 400, Nothing),
            (Main, "local", 450, Nothing),
            (PullRequest(284), "old", 100, NewerBuild(PullRequest(284))),
            (PullRequest(284), "head", 100, Nothing),
            (PullRequest(249), "old", 100, closed),
        ] {
            let running = DevIdentity {
                source,
                commit: commit.to_owned(),
                built,
            };
            let suggested = suggestion(&running, &list).expect("the list is current");
            assert_eq!(suggested, expected, "{source} {commit} {built}");
        }
        let newer_than_the_list = DevIdentity {
            source: Main,
            commit: "newest".to_owned(),
            built: 501,
        };
        assert!(matches!(
            suggestion(&newer_than_the_list, &list),
            Err(UpdateError::ListOlderThanBuild)
        ));
        assert_eq!(name_of(PullRequest(284), Some(&list)), "#284 Copy a crop");
        assert_eq!(name_of(PullRequest(249), Some(&list)), "#249");
    }
}
