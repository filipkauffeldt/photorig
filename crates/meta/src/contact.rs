// The members of `Iptc4xmpCore:CreatorContactInfo` may be attributes, or sit in a nested
// `rdf:Description` or an `rdf:parseType="Resource"` element; writing uses the last form.

use crate::xml::{XmlAttribute, XmlContent, XmlElement, parse_document, serialize_document};
use crate::xmp::{
    IPTC_CORE_NAMESPACE, RDF_NAMESPACE, append_element_to_description, element_value_texts,
    remove_property, simple,
};

const PREFIX: &str = "Iptc4xmpCore";
const STRUCTURE: &str = "CreatorContactInfo";
// IPTC Photo Metadata Standard, "Creator's Contact Info": the members shown as fields.
const SHOWN_MEMBERS: [&str; 8] = [
    "CiAdrExtadr",
    "CiAdrCity",
    "CiAdrRegion",
    "CiAdrPcode",
    "CiAdrCtry",
    "CiEmailWork",
    "CiTelWork",
    "CiUrlWork",
];

pub(crate) fn member_texts(document: &XmlElement, local: &str) -> Vec<String> {
    members_of_document(document)
        .iter()
        .filter(|member| is_member(member, local))
        .flat_map(element_value_texts)
        .collect()
}

pub(crate) fn has_member(document: &XmlElement, local: &str) -> bool {
    members_of_document(document)
        .iter()
        .any(|member| is_member(member, local))
}

pub(crate) fn set_member(document: &mut XmlElement, local: &str, text: Option<String>) {
    if text.is_none() && !has_member(document, local) {
        return;
    }
    let mut members = members_of_document(document);
    members.retain(|member| !is_member(member, local));
    if let Some(text) = text {
        members.push(XmlElement::qualified(IPTC_CORE_NAMESPACE, local, PREFIX).with_text(&text));
    }
    store_members(document, members);
}

pub(crate) fn unshown_contact_members(document: &XmlElement) -> Option<String> {
    let mut unshown = members_of_document(document);
    unshown.retain(|member| !is_shown(member));
    (!unshown.is_empty()).then(|| serialize_document(&structure_of(unshown)))
}

pub(crate) fn replace_unshown_members(document: &mut XmlElement, structure: Option<&str>) {
    let replacement = match structure.map(parse_document) {
        Some(Ok(parsed)) => members_of_structure(&parsed),
        Some(Err(_)) => return,
        None => Vec::new(),
    };
    let mut members = members_of_document(document);
    members.retain(is_shown);
    members.extend(replacement.into_iter().filter(|member| !is_shown(member)));
    store_members(document, members);
}

pub(crate) fn shown_members_of(structure: &str) -> Vec<(&'static str, String)> {
    let Ok(parsed) = parse_document(structure) else {
        return Vec::new();
    };
    let members = members_of_structure(&parsed);
    SHOWN_MEMBERS
        .into_iter()
        .filter_map(|local| {
            let member = members.iter().find(|member| is_member(member, local))?;
            let text = element_value_texts(member).join(", ");
            (!text.trim().is_empty()).then_some((local, text))
        })
        .collect()
}

pub(crate) fn without_shown_members(structure: &str) -> Option<String> {
    let Ok(parsed) = parse_document(structure) else {
        return Some(structure.to_owned());
    };
    let mut unshown = members_of_structure(&parsed);
    unshown.retain(|member| !is_shown(member));
    (!unshown.is_empty()).then(|| serialize_document(&structure_of(unshown)))
}

fn is_member(member: &XmlElement, local: &str) -> bool {
    member.namespace == IPTC_CORE_NAMESPACE && member.local == local
}

fn is_shown(member: &XmlElement) -> bool {
    SHOWN_MEMBERS
        .into_iter()
        .any(|local| is_member(member, local))
}

fn members_of_document(document: &XmlElement) -> Vec<XmlElement> {
    let mut members = Vec::new();
    collect_members(document, &mut Vec::new(), &mut members);
    members
}

fn collect_members<'a>(
    element: &'a XmlElement,
    declarations: &mut Vec<&'a XmlAttribute>,
    members: &mut Vec<XmlElement>,
) {
    let outer = declarations.len();
    declarations.extend(element.attributes.iter().filter(|each| declares(each)));
    if element.namespace == IPTC_CORE_NAMESPACE && element.local == STRUCTURE {
        for member in members_of_structure(element) {
            members.push(declaring(member, declarations));
        }
    } else {
        for child in element.child_elements() {
            collect_members(child, declarations, members);
        }
    }
    declarations.truncate(outer);
}

fn members_of_structure(structure: &XmlElement) -> Vec<XmlElement> {
    let mut members: Vec<XmlElement> = structure
        .attributes
        .iter()
        .filter(|attribute| is_member_attribute(attribute))
        .map(element_of_attribute)
        .collect();
    for child in structure.child_elements() {
        match child.namespace == RDF_NAMESPACE && child.local == "Description" {
            true => members.extend(members_of_structure(child)),
            false => members.push(child.without_indentation()),
        }
    }
    members
}

fn declares(attribute: &XmlAttribute) -> bool {
    attribute.name == "xmlns" || attribute.name.starts_with("xmlns:")
}

fn is_member_attribute(attribute: &XmlAttribute) -> bool {
    // An attribute that was built rather than parsed has its prefix for a namespace.
    !declares(attribute)
        && !["", "rdf", "xml"].contains(&prefix_of(&attribute.name))
        && attribute.namespace != RDF_NAMESPACE
}

fn element_of_attribute(attribute: &XmlAttribute) -> XmlElement {
    let prefix = prefix_of(&attribute.name);
    let element = XmlElement::qualified(&attribute.namespace, &attribute.local, prefix)
        .with_text(&attribute.value);
    match attribute.namespace == IPTC_CORE_NAMESPACE {
        true => element,
        false => element.with_attribute(&format!("xmlns:{prefix}"), &attribute.namespace),
    }
}

fn prefix_of(name: &str) -> &str {
    name.split_once(':').map_or("", |(prefix, _)| prefix)
}

// A member moves out of the elements that declared its prefixes, so it declares them itself.
fn declaring(mut member: XmlElement, declarations: &[&XmlAttribute]) -> XmlElement {
    for declaration in declarations.iter().rev() {
        let prefix = declaration.name.strip_prefix("xmlns:").unwrap_or("");
        let is_common = [PREFIX, "rdf", ""].contains(&prefix);
        if !is_common
            && uses_prefix(&member, prefix)
            && member.attribute(&declaration.name).is_none()
        {
            member.set_attribute(&declaration.name, &declaration.value);
        }
    }
    member
}

fn uses_prefix(element: &XmlElement, prefix: &str) -> bool {
    prefix_of(&element.name) == prefix
        || element
            .attributes
            .iter()
            .any(|attribute| !declares(attribute) && prefix_of(&attribute.name) == prefix)
        || element
            .child_elements()
            .any(|child| uses_prefix(child, prefix))
}

fn structure_of(members: Vec<XmlElement>) -> XmlElement {
    let mut structure = XmlElement::qualified(IPTC_CORE_NAMESPACE, STRUCTURE, PREFIX)
        .with_attribute(&format!("xmlns:{PREFIX}"), IPTC_CORE_NAMESPACE)
        .with_attribute("xmlns:rdf", RDF_NAMESPACE)
        .with_attribute("rdf:parseType", "Resource");
    structure
        .content
        .extend(members.into_iter().map(XmlContent::Element));
    structure
}

fn store_members(document: &mut XmlElement, members: Vec<XmlElement>) {
    remove_property(document, simple(IPTC_CORE_NAMESPACE, PREFIX, STRUCTURE));
    if !members.is_empty() {
        append_element_to_description(document, structure_of(members));
    }
}
