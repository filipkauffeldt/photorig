use std::borrow::Cow;
use std::collections::BTreeMap;
use std::ops::Range;

use crate::codes::{CodeReplacementSet, ReplacedRange};
use crate::variables::{ExpansionContext, expand_variables, folder_name_of};

// Photo Mechanic's declaration lines, which look like comments to anything that does not know them.
const LOOKUP_MARKER: &str = "//==";
const NAMES_MARKER: &str = "//##";
const DEFAULTS_MARKER: &str = "//??";
const NAMESPACE_MARKER: &str = "//$$";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HotCodes {
    namespaces: BTreeMap<String, Namespace>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Namespace {
    lookups: Vec<String>,
    codes: BTreeMap<String, HotCode>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct HotCode {
    reference: String,
    column: usize,
    default: String,
}

#[derive(Default)]
pub(crate) struct Declarations {
    current_namespace: String,
    namespaces: BTreeMap<String, Declared>,
}

#[derive(Default)]
struct Declared {
    lookups: Vec<String>,
    names: Vec<String>,
    defaults: Vec<String>,
}

impl Declarations {
    pub(crate) fn read_comment_line(&mut self, line: &str) {
        let Some((marker, payload)) = line.split_once('\t') else {
            return;
        };
        let columns = || {
            payload
                .split('\t')
                .take_while(|column| !column.starts_with("//"))
                .map(str::to_owned)
        };
        match marker.trim_end() {
            LOOKUP_MARKER => {
                let lookup = columns().next().unwrap_or_default().trim().to_owned();
                if !lookup.is_empty() {
                    self.declared().lookups.push(lookup);
                }
            }
            NAMES_MARKER => {
                let names: Vec<String> = columns().map(|name| name.trim().to_owned()).collect();
                if names.iter().any(|name| !name.is_empty()) {
                    self.declared().names = names;
                }
            }
            DEFAULTS_MARKER => self.declared().defaults = columns().collect(),
            NAMESPACE_MARKER => {
                let namespace = columns().next().unwrap_or_default().trim().to_owned();
                if !namespace.is_empty() {
                    self.current_namespace = namespace;
                }
            }
            _ => {}
        }
    }

    fn declared(&mut self) -> &mut Declared {
        self.namespaces
            .entry(self.current_namespace.clone())
            .or_default()
    }

    pub(crate) fn into_hot_codes(self) -> HotCodes {
        let mut hot_codes = HotCodes::default();
        for (written_namespace, declared) in self.namespaces {
            let namespace = hot_codes
                .namespaces
                .entry(written_namespace.to_lowercase())
                .or_default();
            namespace.lookups.extend(declared.lookups);
            let named = declared.names.into_iter().enumerate();
            for (column, name) in named.filter(|(_, name)| !name.is_empty()) {
                let code = HotCode {
                    reference: match written_namespace.as_str() {
                        "" => name.clone(),
                        namespace => format!("{namespace}.{name}"),
                    },
                    column,
                    default: declared.defaults.get(column).cloned().unwrap_or_default(),
                };
                namespace.codes.insert(name.to_lowercase(), code);
            }
        }
        hot_codes
    }
}

impl HotCodes {
    pub(crate) fn extend(&mut self, later: &HotCodes) {
        for (name, later_namespace) in &later.namespaces {
            let namespace = self.namespaces.entry(name.clone()).or_default();
            namespace
                .lookups
                .extend(later_namespace.lookups.iter().cloned());
            namespace.codes.extend(later_namespace.codes.clone());
        }
    }

    pub(crate) fn references(&self) -> Vec<&str> {
        let mut references = Vec::new();
        for namespace in self.namespaces.values() {
            let mut codes: Vec<&HotCode> = namespace.codes.values().collect();
            codes.sort_by_key(|code| code.column);
            references.extend(codes.into_iter().map(|code| code.reference.as_str()));
        }
        references
    }

    pub(crate) fn declares(&self, reference: &str) -> bool {
        self.find(reference).is_some()
    }

    fn find(&self, reference: &str) -> Option<(&Namespace, &HotCode)> {
        let wanted = reference.trim().to_lowercase();
        let find_in = |namespace: &str, name: &str| {
            let namespace = self.namespaces.get(namespace)?;
            Some((namespace, namespace.codes.get(name)?))
        };
        wanted
            .split_once('.')
            .and_then(|(namespace, name)| find_in(namespace.trim(), name.trim()))
            .or_else(|| find_in("", &wanted))
    }

    fn is_empty(&self) -> bool {
        self.namespaces
            .values()
            .all(|namespace| namespace.codes.is_empty())
    }
}

pub(crate) struct HotCodeExpansion {
    pub(crate) text: String,
    pub(crate) edits: Vec<ReplacedRange>,
}

// What is inserted still holds its variables, so that the one pass over variables that follows
// expands them: nothing read from a photo is ever scanned for a code of any kind.
pub(crate) fn expand_hot_codes(
    text: &str,
    set: &CodeReplacementSet,
    context: &ExpansionContext,
) -> HotCodeExpansion {
    let mut output = String::new();
    let mut edits = Vec::new();
    let mut copied = 0;
    if !set.hot_codes().is_empty() && text.contains('[') {
        let lookup_context = context_of_the_lookups(context);
        for (range, reference) in bracketed(text) {
            let Some((namespace, code)) = set.hot_codes().find(reference) else {
                continue;
            };
            let replacement = match first_row_looked_up(namespace, set, &lookup_context) {
                Some(row) => row.get(code.column).map(String::as_str).unwrap_or_default(),
                None => first_alternate_with_text(&code.default, context),
            };
            output.push_str(&text[copied..range.start]);
            let new_from = output.len();
            output.push_str(replacement);
            edits.push(ReplacedRange {
                from: range.start,
                to: range.end,
                new_from,
                new_to: output.len(),
            });
            copied = range.end;
        }
    }
    output.push_str(&text[copied..]);
    HotCodeExpansion {
        text: output,
        edits,
    }
}

// Every `[…]` with no other bracket or line break inside, with what is between the brackets.
pub(crate) fn bracketed(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    text.match_indices('[').filter_map(|(open, _)| {
        let inside = &text[open + 1..];
        let close = inside.find(['[', ']', '\r', '\n'])?;
        inside[close..]
            .starts_with(']')
            .then(|| (open..open + close + 2, &inside[..close]))
    })
}

fn context_of_the_lookups(context: &ExpansionContext) -> Cow<'_, ExpansionContext> {
    match &context.path_on_card {
        None => Cow::Borrowed(context),
        Some(path_on_card) => {
            let mut on_card = ExpansionContext {
                file_path: Some(path_on_card.clone()),
                file_name: None,
                file_name_base: None,
                ..context.clone()
            };
            on_card.photo_folder = Some(folder_name_of(&on_card));
            Cow::Owned(on_card)
        }
    }
}

fn first_row_looked_up<'set>(
    namespace: &Namespace,
    set: &'set CodeReplacementSet,
    context: &ExpansionContext,
) -> Option<&'set [String]> {
    namespace.lookups.iter().find_map(|lookup| {
        let code = expand_variables(lookup, context);
        let is_complete = !code.text.is_empty() && code.unknown_variables.is_empty();
        set.lookup(&code.text).filter(|_| is_complete)
    })
}

fn first_alternate_with_text<'a>(default: &'a str, context: &ExpansionContext) -> &'a str {
    default
        .split('|')
        .find(|alternate| !expand_variables(alternate, context).text.is_empty())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use photorig_core::MetadataFields;

    use super::*;
    use crate::codes::parse_code_replacement_file;
    use crate::expand::{expand_codes_then_variables, map_caret_through_expansion};

    const PHOTOGRAPHERS: &str = "// who shot what\n\
        //==\t{serial}\n\
        //==\t{fbas:0,3}\n\
        //##\tfull\tlast\ttitle\teditor\n\
        //??\tUnknown\tOther\t\tE\n\
        6012345\tAlex Example\tExample\tPhotographer\tA\n\
        JDX\tJane Doe\tDoe\tPhotographer\tB\n\
        backupExample\tSam Spare\n";

    fn set_of(files: &[&str]) -> CodeReplacementSet {
        let tables: Vec<_> = files
            .iter()
            .map(|text| parse_code_replacement_file(text))
            .collect();
        CodeReplacementSet::merged(&tables, None, None)
    }

    fn shot_by(serial: &str, file_name: &str) -> ExpansionContext {
        ExpansionContext {
            camera_serial: Some(serial.to_owned()),
            file_path: Some(format!("/photos/match/{file_name}")),
            ..ExpansionContext::default()
        }
    }

    fn expanded(text: &str, context: &ExpansionContext, set: &CodeReplacementSet) -> String {
        expand_codes_then_variables(text, context, Some(set)).text
    }

    #[test]
    fn the_first_lookup_with_a_row_gives_each_name_its_column() {
        let set = set_of(&[PHOTOGRAPHERS]);
        for (serial, file_name, expected) in [
            ("6012345", "JDX_0001.NEF", "Alex Example/Photographer/A"),
            ("999", "JDX_0001.NEF", "Jane Doe/Photographer/B"),
            ("999", "DSC_0001.NEF", "Unknown//E"),
        ] {
            let context = shot_by(serial, file_name);

            let text = expanded("[full]/[ Title ]/[EDITOR]", &context, &set);

            assert_eq!(text, expected, "{serial} {file_name}");
        }
    }

    #[test]
    fn a_default_takes_the_first_alternate_that_is_not_empty() {
        let set = set_of(&["//##\twho\n//??\t{byline}|{city}|Nobody"]);
        for (byline, city, expected) in [
            (Some("Ada"), Some("Leeds"), "Ada"),
            (None, Some("Leeds"), "Leeds"),
            (None, None, "Nobody"),
        ] {
            let context = ExpansionContext {
                fields: Some(MetadataFields {
                    creator: byline.map(str::to_owned),
                    city: city.map(str::to_owned),
                    ..MetadataFields::default()
                }),
                ..ExpansionContext::default()
            };

            assert_eq!(expanded("[who]", &context, &set), expected);
        }
    }

    #[test]
    fn a_row_with_no_such_column_gives_nothing_rather_than_the_default() {
        let set = set_of(&[PHOTOGRAPHERS, "//==\t{model}\nNIKON Z 6\tZ"]);
        let context = ExpansionContext {
            camera_model: Some("NIKON Z 6".to_owned()),
            ..ExpansionContext::default()
        };

        assert_eq!(expanded("<[full]><[last]>", &context, &set), "<Z><>");
    }

    #[test]
    fn only_declared_names_are_replaced_and_nothing_else_is_reported() {
        let set = set_of(&[PHOTOGRAPHERS]);

        let outcome = expand_codes_then_variables(
            "[sic] [file photo] [[last]] [full",
            &shot_by("6012345", "a.NEF"),
            Some(&set),
        );

        assert_eq!(outcome.text, "[sic] [file photo] [Example] [full");
        assert!(outcome.unresolved.is_empty());
    }

    #[test]
    fn a_hot_code_is_resolved_before_the_code_around_it() {
        let set = set_of(&[PHOTOGRAPHERS]);

        let text = expanded("=backup[last]=", &shot_by("6012345", "a.NEF"), &set);

        assert_eq!(text, "Sam Spare");
    }

    #[test]
    fn a_replacement_may_hold_variables_and_codes() {
        let set = set_of(&["//==\t{serial}\n//##\tdesk\n1\t=d= in {city}\nd\tDesk"]);
        let context = ExpansionContext {
            camera_serial: Some("1".to_owned()),
            fields: Some(MetadataFields {
                city: Some("Leeds".to_owned()),
                ..MetadataFields::default()
            }),
            ..ExpansionContext::default()
        };

        assert_eq!(expanded("[desk]", &context, &set), "Desk in Leeds");
    }

    #[test]
    fn what_a_photo_holds_is_never_expanded_again() {
        let set = set_of(&[PHOTOGRAPHERS, "//##\tcredit\n//??\t{byline}\nx\tINJECTED"]);
        for planted in ["=x=", "{city}", "[full]"] {
            let context = ExpansionContext {
                camera_serial: Some(planted.to_owned()),
                fields: Some(MetadataFields {
                    creator: Some(planted.to_owned()),
                    city: Some("Leeds".to_owned()),
                    ..MetadataFields::default()
                }),
                ..shot_by("", "a.NEF")
            };

            let text = expanded("[credit] {serial} [full]", &context, &set);

            assert_eq!(text, format!("{planted} {planted} Unknown"));
        }
    }

    #[test]
    fn a_namespace_has_its_own_lookups_and_defaults_over_shared_rows() {
        let set = set_of(&[&format!(
            "{PHOTOGRAPHERS}//$$\tSecond\n//==\t{{model}}\n//##\tfull\n//??\tNo camera\n\
             D5\tThe D5\n"
        )]);
        let context = ExpansionContext {
            camera_model: Some("D5".to_owned()),
            ..shot_by("6012345", "a.NEF")
        };

        let text = expanded("[full], [second.full], [other.full]", &context, &set);
        let without_model = expanded("[Second.Full]", &shot_by("6012345", "a.NEF"), &set);

        assert_eq!(text, "Alex Example, The D5, [other.full]");
        assert_eq!(without_model, "No camera");
        assert_eq!(
            set.hot_code_names(),
            ["full", "last", "title", "editor", "Second.full"]
        );
    }

    #[test]
    fn a_later_file_redeclares_a_name_and_its_lookups_follow_the_earlier_ones() {
        let set = set_of(&[
            "//==\t{serial}\n//##\tfull\tlast\n//??\tNone\tNone\nfirst\tF\tL",
            "//==\t{model}\n//##\tshort\tfull\n//??\tx\tLater\nsecond\tS\tFull second",
        ]);
        let by = |serial: &str, model: &str| {
            let context = ExpansionContext {
                camera_serial: Some(serial.to_owned()),
                camera_model: Some(model.to_owned()),
                ..ExpansionContext::default()
            };
            expanded("[full] [last]", &context, &set)
        };

        assert_eq!(by("first", "second"), "L L");
        assert_eq!(by("", "second"), "Full second Full second");
        assert_eq!(by("", ""), "Later None");
    }

    #[test]
    fn lookups_that_cannot_be_completed_are_passed_over() {
        let set = set_of(&[
            "//==\t{serial}\n//==\tdesk {nosuch}\n//==\tfallback\n//##\tfull\n\
             desk {nosuch}\tNever\nfallback\tFound",
        ]);

        assert_eq!(
            expanded("[full]", &ExpansionContext::default(), &set),
            "Found"
        );
    }

    #[test]
    fn a_damaged_declaration_is_ignored_and_the_rest_of_the_file_still_works() {
        let set = set_of(&["//== {serial}\n\
             //##\n\
             //##\t\t\n\
             //$$\n\
             //??\tdefault without names\n\
             //==\t\n\
             jd\tJane Doe\n"]);

        let text = expanded("[full] =jd=", &shot_by("jd", "a.NEF"), &set);

        assert_eq!(text, "[full] Jane Doe");
        assert!(set.hot_code_names().is_empty());
    }

    #[test]
    fn a_lookup_sees_the_folder_and_name_on_the_card() {
        let set = set_of(&[
            "//==\t{folder}/{photofolder}/{fbas}\n//##\twho\n101CAMB/101CAMB/DSC_7\tCamera B",
        ]);
        let context = ExpansionContext {
            path_on_card: Some("/media/card/DCIM/101CAMB/DSC_7.NEF".to_owned()),
            ..shot_by("1", "renamed_0001.NEF")
        };

        let text = expanded("[who]: {folder}/{fbas}", &context, &set);

        assert_eq!(text, "Camera B: match/renamed_0001");
    }

    #[test]
    fn the_caret_stays_with_the_text_it_was_beside() {
        let set = set_of(&[PHOTOGRAPHERS]);
        let typed = "[full] and {serial}!";

        let outcome = expand_codes_then_variables(typed, &shot_by("6012345", "a.NEF"), Some(&set));
        let caret = map_caret_through_expansion(typed.len() - 1, &outcome);

        assert_eq!(&outcome.text[caret..], "!");
    }
}
