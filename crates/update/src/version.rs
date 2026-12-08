use std::cmp::Ordering;

use semver::Version;

use crate::UpdateError;

pub fn is_release_version(text: &str) -> bool {
    parse_version(text).is_ok_and(|version| is_stable(&version))
}

pub(crate) fn release_version_of_this_build(text: &str) -> Result<Version, UpdateError> {
    let version = parse_version(text)?;
    match is_stable(&version) {
        true => Ok(version),
        false => Err(UpdateError::DevelopmentBuild),
    }
}

pub(crate) fn parse_version(text: &str) -> Result<Version, UpdateError> {
    let trimmed = text.trim();
    let without_prefix = trimmed.strip_prefix('v').unwrap_or(trimmed);
    Version::parse(without_prefix).map_err(|_| UpdateError::InvalidVersion {
        text: text.to_owned(),
    })
}

pub(crate) fn is_offered_update(running: &Version, offered: &Version) -> bool {
    is_stable(offered) && offered.cmp_precedence(running) == Ordering::Greater
}

fn is_stable(version: &Version) -> bool {
    version.pre.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Version {
        parse_version(text).expect("test versions parse")
    }

    #[test]
    fn a_newer_stable_release_is_an_update() {
        assert!(is_offered_update(&version("0.1.0"), &version("0.1.1")));
        assert!(is_offered_update(&version("0.1.9"), &version("0.2.0")));
        assert!(is_offered_update(&version("0.9.0"), &version("1.0.0")));
    }

    #[test]
    fn the_same_version_is_not_an_update() {
        assert!(!is_offered_update(&version("0.2.0"), &version("0.2.0")));
    }

    #[test]
    fn an_older_release_is_never_offered_as_a_downgrade() {
        assert!(!is_offered_update(&version("0.3.0"), &version("0.2.9")));
    }

    #[test]
    fn a_prerelease_is_never_offered() {
        assert!(!is_offered_update(
            &version("0.1.0"),
            &version("0.2.0-beta.1")
        ));
    }

    #[test]
    fn build_metadata_does_not_make_a_release_newer() {
        assert!(!is_offered_update(&version("0.2.0"), &version("0.2.0+abc")));
    }

    #[test]
    fn a_leading_v_is_accepted() {
        assert_eq!(version("v1.2.3"), version("1.2.3"));
    }

    #[test]
    fn development_builds_never_check() {
        assert!(matches!(
            release_version_of_this_build("0.0.0-dev"),
            Err(UpdateError::DevelopmentBuild)
        ));
        assert!(matches!(
            release_version_of_this_build("0.0.0-dev.gabc1234"),
            Err(UpdateError::DevelopmentBuild)
        ));
        assert!(!is_release_version("0.0.0-dev.gabc1234"));
    }

    #[test]
    fn a_stable_build_may_check() {
        assert!(release_version_of_this_build("0.1.0").is_ok());
        assert!(is_release_version("0.1.0"));
    }

    #[test]
    fn a_running_version_that_is_not_a_version_is_an_error() {
        assert!(matches!(
            release_version_of_this_build("latest"),
            Err(UpdateError::InvalidVersion { .. })
        ));
    }
}
