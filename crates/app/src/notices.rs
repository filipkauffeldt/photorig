use std::sync::LazyLock;

use thiserror::Error;

pub(crate) const PHOTORIG_LICENCE: &str = include_str!("../../../LICENSE");
pub(crate) const PHOTORIG_LICENCE_NAME: &str = "GPL-3.0-or-later";
const THIRD_PARTY_NOTICES: &str = include_str!("../../../THIRD_PARTY_NOTICES.txt");
const SECTION_RULE: &str =
    "\n===============================================================================\n";
const TITLE_FIELD_SEPARATOR: &str = " | ";
const FONT_LICENCE: &str = "OFL-1.1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum PartGroup {
    Fonts,
    Libraries,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Part<'notices> {
    pub(crate) name: &'notices str,
    pub(crate) version: &'notices str,
    pub(crate) licence: &'notices str,
    pub(crate) homepage: &'notices str,
    pub(crate) group: PartGroup,
    pub(crate) licence_texts: Vec<&'notices str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum NoticesError {
    #[error("the notices have no sections")]
    NoSections,
    #[error("a section's title block has no closing rule")]
    UnclosedTitleBlock,
    #[error("a section names no parts")]
    SectionWithoutParts,
    #[error("the title line {0:?} is not \"name version | licence | homepage\"")]
    MalformedTitleLine(String),
    #[error("the section of {0} has no licence text")]
    MissingLicenceText(String),
}

pub(crate) fn third_party_parts() -> &'static [Part<'static>] {
    static PARTS: LazyLock<Vec<Part<'static>>> = LazyLock::new(|| {
        parse_notices(THIRD_PARTY_NOTICES)
            .expect("the compiled-in THIRD_PARTY_NOTICES.txt parses, as its test checks")
    });
    &PARTS
}

pub(crate) fn parse_notices(notices: &str) -> Result<Vec<Part<'_>>, NoticesError> {
    let sections = split_into_sections(notices)?;
    let mut parts: Vec<Part<'_>> = Vec::new();
    for (title_block, licence_text) in sections {
        let titled_parts = parse_title_block(title_block, licence_text)?;
        parts = merge_parts_listed_in_several_sections(parts, titled_parts);
    }
    sort_by_group_and_name(&mut parts);
    Ok(parts)
}

fn split_into_sections(notices: &str) -> Result<Vec<(&str, &str)>, NoticesError> {
    let mut pieces = notices.split(SECTION_RULE).skip(1);
    let mut sections = Vec::new();
    while let Some(title_block) = pieces.next() {
        let Some(licence_text) = pieces.next() else {
            return Err(NoticesError::UnclosedTitleBlock);
        };
        sections.push((title_block, licence_text.trim()));
    }
    match sections.is_empty() {
        true => Err(NoticesError::NoSections),
        false => Ok(sections),
    }
}

fn parse_title_block<'notices>(
    title_block: &'notices str,
    licence_text: &'notices str,
) -> Result<Vec<Part<'notices>>, NoticesError> {
    let titles: Vec<&str> = title_block
        .lines()
        .filter(|line| !line.is_empty())
        .collect();
    let Some(first_title) = titles.first() else {
        return Err(NoticesError::SectionWithoutParts);
    };
    if licence_text.is_empty() {
        return Err(NoticesError::MissingLicenceText((*first_title).to_owned()));
    }
    titles
        .into_iter()
        .map(|title| parse_title_line(title, licence_text))
        .collect()
}

fn parse_title_line<'notices>(
    line: &'notices str,
    licence_text: &'notices str,
) -> Result<Part<'notices>, NoticesError> {
    let malformed = || NoticesError::MalformedTitleLine(line.to_owned());
    let fields: Vec<&str> = line.split(TITLE_FIELD_SEPARATOR).collect();
    let [name_and_version, licence, homepage] = fields[..] else {
        return Err(malformed());
    };
    let Some((name, version)) = name_and_version.rsplit_once(' ') else {
        return Err(malformed());
    };
    if name.is_empty() || version.is_empty() || licence.is_empty() {
        return Err(malformed());
    }
    Ok(Part {
        name,
        version,
        licence,
        homepage,
        group: group_of(licence),
        licence_texts: vec![licence_text],
    })
}

fn group_of(licence: &str) -> PartGroup {
    match licence {
        FONT_LICENCE => PartGroup::Fonts,
        _ => PartGroup::Libraries,
    }
}

fn merge_parts_listed_in_several_sections<'notices>(
    mut parts: Vec<Part<'notices>>,
    titled_parts: Vec<Part<'notices>>,
) -> Vec<Part<'notices>> {
    for titled in titled_parts {
        let listed_before = parts
            .iter_mut()
            .find(|part| part.name == titled.name && part.version == titled.version);
        match listed_before {
            Some(part) => part.licence_texts.extend(titled.licence_texts),
            None => parts.push(titled),
        }
    }
    parts
}

fn sort_by_group_and_name(parts: &mut [Part<'_>]) {
    parts.sort_by_cached_key(|part| {
        (
            part.group,
            part.name.to_lowercase(),
            part.version.to_owned(),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: &str =
        "===============================================================================";

    fn notices(sections: &[(&[&str], &str)]) -> String {
        let body: String = sections
            .iter()
            .map(|(titles, text)| format!("\n{RULE}\n{}\n{RULE}\n\n{text}\n", titles.join("\n")))
            .collect();
        format!("Third-party notices\n\nGenerated, do not edit.\n{body}")
    }

    #[test]
    fn reads_the_name_version_licence_and_homepage_of_each_part() {
        let text = notices(&[(
            &["ab_glyph 0.2.32 | Apache-2.0 | https://github.com/alexheretic/ab-glyph"],
            "Apache License",
        )]);

        let parts = parse_notices(&text).unwrap();

        assert_eq!(
            parts,
            [Part {
                name: "ab_glyph",
                version: "0.2.32",
                licence: "Apache-2.0",
                homepage: "https://github.com/alexheretic/ab-glyph",
                group: PartGroup::Libraries,
                licence_texts: vec!["Apache License"],
            }]
        );
    }

    #[test]
    fn every_part_of_a_shared_section_gets_its_licence_text() {
        let text = notices(&[(
            &[
                "zeta 1.0.0 | MIT | https://z",
                "alpha 2.0.0 | MIT | https://a",
            ],
            "MIT License\n\nPermission is hereby granted",
        )]);

        let parts = parse_notices(&text).unwrap();

        let names: Vec<&str> = parts.iter().map(|part| part.name).collect();
        assert_eq!(names, ["alpha", "zeta"]);
        assert!(
            parts
                .iter()
                .all(|part| part.licence_texts == ["MIT License\n\nPermission is hereby granted"])
        );
    }

    #[test]
    fn a_part_in_several_sections_is_listed_once_with_every_text() {
        let text = notices(&[
            (&["ring 0.17.14 | Apache-2.0 AND ISC | https://r"], "Apache"),
            (&["ring 0.17.14 | Apache-2.0 AND ISC | https://r"], "ISC"),
        ]);

        let parts = parse_notices(&text).unwrap();

        assert_eq!(parts.len(), 1);
        assert_eq!(parts[0].licence_texts, ["Apache", "ISC"]);
    }

    #[test]
    fn fonts_come_before_libraries_and_names_sort_without_case() {
        let text = notices(&[
            (&["Zlib-thing 1.0 | Zlib | https://z"], "zlib"),
            (&["Inter 4.001 | OFL-1.1 | https://rsms.me/inter/"], "OFL"),
            (&["apple 1.0 | MIT | https://a"], "MIT"),
        ]);

        let parts = parse_notices(&text).unwrap();

        let listed: Vec<(PartGroup, &str)> =
            parts.iter().map(|part| (part.group, part.name)).collect();
        assert_eq!(
            listed,
            [
                (PartGroup::Fonts, "Inter"),
                (PartGroup::Libraries, "apple"),
                (PartGroup::Libraries, "Zlib-thing"),
            ]
        );
    }

    #[test]
    fn a_name_with_spaces_keeps_them() {
        let text = notices(&[(
            &["IBM Plex Mono 2.004 | OFL-1.1 | https://github.com/IBM/plex"],
            "OFL",
        )]);

        let parts = parse_notices(&text).unwrap();

        assert_eq!(
            (parts[0].name, parts[0].version),
            ("IBM Plex Mono", "2.004")
        );
    }

    #[test]
    fn a_title_line_without_its_fields_is_an_error() {
        let text = notices(&[(&["ab_glyph 0.2.32 (Apache-2.0)"], "Apache")]);

        assert_eq!(
            parse_notices(&text),
            Err(NoticesError::MalformedTitleLine(
                "ab_glyph 0.2.32 (Apache-2.0)".to_owned()
            ))
        );
    }

    #[test]
    fn a_section_without_licence_text_is_an_error() {
        let text = notices(&[(&["ab_glyph 0.2.32 | Apache-2.0 | https://a"], "")]);

        assert!(matches!(
            parse_notices(&text),
            Err(NoticesError::MissingLicenceText(_))
        ));
    }

    #[test]
    fn notices_without_sections_are_an_error() {
        assert_eq!(
            parse_notices("Third-party notices\n"),
            Err(NoticesError::NoSections)
        );
    }

    #[test]
    fn the_compiled_in_notices_list_the_fonts_libjpeg_turbo_and_the_crates() {
        let parts = parse_notices(THIRD_PARTY_NOTICES).unwrap();

        let named = |name: &str| parts.iter().find(|part| part.name == name);
        for font in ["Inter", "IBM Plex Mono", "Cantarell"] {
            assert_eq!(named(font).map(|part| part.group), Some(PartGroup::Fonts));
        }
        for library in ["libjpeg-turbo", "rune", "turbojpeg", "serde"] {
            assert_eq!(
                named(library).map(|part| part.group),
                Some(PartGroup::Libraries)
            );
        }
        assert!(parts.iter().all(|part| !part.licence_texts.is_empty()));
        assert!(parts.len() > 500, "{} parts", parts.len());
    }

    #[test]
    fn the_compiled_in_licence_is_the_gpl() {
        assert!(PHOTORIG_LICENCE.contains("GNU GENERAL PUBLIC LICENSE"));
        assert!(PHOTORIG_LICENCE.contains("Version 3"));
    }
}
