use rune::TextEdit;

use super::State;
use crate::notices::{PHOTORIG_LICENCE_NAME, Part, PartGroup};

pub(crate) const PHOTORIG: &str = "PhotoRig";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ShownLicence {
    #[default]
    PhotoRig,
    ThirdParty(usize),
}

pub(crate) struct AboutTab {
    pub(crate) filter: TextEdit,
    pub(crate) shown: ShownLicence,
}

impl Default for AboutTab {
    fn default() -> Self {
        Self {
            filter: TextEdit::new(""),
            shown: ShownLicence::PhotoRig,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LicenceListLine {
    PhotoRig,
    Heading { group: PartGroup, count: usize },
    Part(usize),
}

impl State {
    pub(crate) fn show_licence(&mut self, shown: ShownLicence) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.about.shown = shown;
        }
    }
}

pub(crate) fn licence_list_lines(parts: &[Part<'_>], filter: &str) -> Vec<LicenceListLine> {
    let wanted = filter.trim().to_lowercase();
    let photorig = matches_filter(PHOTORIG, PHOTORIG_LICENCE_NAME, &wanted)
        .then_some(LicenceListLine::PhotoRig);
    let groups = [PartGroup::Fonts, PartGroup::Libraries]
        .into_iter()
        .flat_map(|group| lines_of_group(parts, group, &wanted));
    photorig.into_iter().chain(groups).collect()
}

fn lines_of_group(parts: &[Part<'_>], group: PartGroup, wanted: &str) -> Vec<LicenceListLine> {
    let members: Vec<LicenceListLine> = parts
        .iter()
        .enumerate()
        .filter(|(_, part)| part.group == group && matches_filter(part.name, part.licence, wanted))
        .map(|(index, _)| LicenceListLine::Part(index))
        .collect();
    match members.is_empty() {
        true => Vec::new(),
        false => {
            let heading = LicenceListLine::Heading {
                group,
                count: members.len(),
            };
            std::iter::once(heading).chain(members).collect()
        }
    }
}

fn matches_filter(name: &str, licence: &str, wanted: &str) -> bool {
    name.to_lowercase().contains(wanted) || licence.to_lowercase().contains(wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(name: &'static str, licence: &'static str, group: PartGroup) -> Part<'static> {
        Part {
            name,
            version: "1.0.0",
            licence,
            homepage: "",
            group,
            licence_texts: vec!["text"],
        }
    }

    fn some_parts() -> Vec<Part<'static>> {
        vec![
            part("Inter", "OFL-1.1", PartGroup::Fonts),
            part("ab_glyph", "Apache-2.0", PartGroup::Libraries),
            part("serde", "MIT OR Apache-2.0", PartGroup::Libraries),
        ]
    }

    #[test]
    fn without_a_filter_photorig_comes_first_then_each_group_under_its_heading() {
        let lines = licence_list_lines(&some_parts(), "");

        assert_eq!(
            lines,
            [
                LicenceListLine::PhotoRig,
                LicenceListLine::Heading {
                    group: PartGroup::Fonts,
                    count: 1
                },
                LicenceListLine::Part(0),
                LicenceListLine::Heading {
                    group: PartGroup::Libraries,
                    count: 2
                },
                LicenceListLine::Part(1),
                LicenceListLine::Part(2),
            ]
        );
    }

    #[test]
    fn the_filter_matches_names_and_licences_without_case_and_drops_empty_groups() {
        let lines = licence_list_lines(&some_parts(), " apache ");

        assert_eq!(
            lines,
            [
                LicenceListLine::Heading {
                    group: PartGroup::Libraries,
                    count: 2
                },
                LicenceListLine::Part(1),
                LicenceListLine::Part(2),
            ]
        );
    }

    #[test]
    fn photorig_is_found_by_its_name_or_the_gpl() {
        for filter in ["photo", "GPL"] {
            assert_eq!(
                licence_list_lines(&some_parts(), filter),
                [LicenceListLine::PhotoRig]
            );
        }
    }

    #[test]
    fn a_filter_that_matches_nothing_lists_nothing() {
        assert!(licence_list_lines(&some_parts(), "zzz").is_empty());
    }
}
