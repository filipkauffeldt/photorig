use photorig_core::{ColorLabel, MetadataFields, Orientation, Rating};
use serde::{Deserialize, Serialize};

use crate::change::MetadataPart;
use crate::contact::{self, contact_members, member_texts, serialize_unshown};
use crate::crop::{CropStatement, crop_statement_of, remove_crop_statement, states_a_crop};
use crate::fields::{self, FieldName, FieldValue};
use crate::namespaces::{declare_namespaces_of, repair_undeclared_prefixes};
use crate::xml::{XmlAttribute, XmlContent, XmlElement, parse_document, serialize_document};

pub const RDF_NAMESPACE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const XMPMETA_NAMESPACE: &str = "adobe:ns:meta/";
pub const DC_NAMESPACE: &str = "http://purl.org/dc/elements/1.1/";
pub const PHOTOSHOP_NAMESPACE: &str = "http://ns.adobe.com/photoshop/1.0/";
pub const IPTC_CORE_NAMESPACE: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
pub const IPTC_EXT_NAMESPACE: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
pub const XMP_NAMESPACE: &str = "http://ns.adobe.com/xap/1.0/";
pub const PHOTOMECHANIC_NAMESPACE: &str = "http://ns.camerabits.com/photomechanic/1.0/";
pub const TIFF_NAMESPACE: &str = "http://ns.adobe.com/tiff/1.0/";
pub const XMP_RIGHTS_NAMESPACE: &str = "http://ns.adobe.com/xap/1.0/rights/";

const XPACKET_HEADER: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n";
const XPACKET_FOOTER: &str = "<?xpacket end=\"w\"?>\n";
// XMP Specification Part 1, "Packet Padding": 2 to 4 KB of blanks, broken into lines.
const PACKET_PADDING_BYTES: usize = 2048;
const PADDING_LINE_BYTES: usize = 100;
const LOWEST_TIFF_ORIENTATION: u16 = 1;
const HIGHEST_TIFF_ORIENTATION: u16 = 8;
const XPACKET_TRAILER_START: &[u8] = b"<?xpacket end=";
const DEFAULT_LANGUAGE: &str = "x-default";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoMetadata {
    pub fields: MetadataFields,
    pub rating: Rating,
    pub label: Option<ColorLabel>,
    pub tagged: bool,
    #[serde(default)]
    pub orientation: Option<Orientation>,
    /// The members of `CreatorContactInfo` that are no [`FieldName`], as that structure.
    #[serde(default)]
    pub unshown_contact_info: Option<String>,
    #[serde(skip)]
    pub crop: CropStatement,
    /// An `xmp:Rating` that is no [`Rating`], kept until a rating is set.
    #[serde(skip)]
    pub raw_rating: Option<i32>,
    #[serde(skip)]
    pub raw_label: Option<String>,
}

impl PhotoMetadata {
    pub fn set_rating(&mut self, rating: Rating) {
        self.rating = rating;
        self.raw_rating = None;
    }

    pub fn set_label(&mut self, label: Option<ColorLabel>) {
        self.label = label;
        self.raw_label = None;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    Simple,
    Bag,
    Seq,
    Alt,
    ContactMember,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct PropertySpec {
    namespace: &'static str,
    prefix: &'static str,
    local: &'static str,
    container: Container,
}

impl PropertySpec {
    pub(crate) fn local_name(self) -> &'static str {
        self.local
    }
}

#[derive(Debug, Clone, Copy)]
struct FieldProperty {
    field: FieldName,
    spec: PropertySpec,
}

pub(crate) const fn simple(
    namespace: &'static str,
    prefix: &'static str,
    local: &'static str,
) -> PropertySpec {
    PropertySpec {
        namespace,
        prefix,
        local,
        container: Container::Simple,
    }
}

const fn bag(namespace: &'static str, prefix: &'static str, local: &'static str) -> PropertySpec {
    PropertySpec {
        namespace,
        prefix,
        local,
        container: Container::Bag,
    }
}

const fn seq(namespace: &'static str, prefix: &'static str, local: &'static str) -> PropertySpec {
    PropertySpec {
        namespace,
        prefix,
        local,
        container: Container::Seq,
    }
}

const fn alt(namespace: &'static str, prefix: &'static str, local: &'static str) -> PropertySpec {
    PropertySpec {
        namespace,
        prefix,
        local,
        container: Container::Alt,
    }
}

const fn contact_member(local: &'static str) -> PropertySpec {
    PropertySpec {
        namespace: IPTC_CORE_NAMESPACE,
        prefix: "Iptc4xmpCore",
        local,
        container: Container::ContactMember,
    }
}

// Names and types: IPTC Photo Metadata Standard, IPTC Core and Extension, XMP representation.
const FIELD_PROPERTIES: [FieldProperty; 36] = [
    FieldProperty {
        field: FieldName::Headline,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Headline"),
    },
    FieldProperty {
        field: FieldName::Description,
        spec: alt(DC_NAMESPACE, "dc", "description"),
    },
    FieldProperty {
        field: FieldName::DescriptionWriter,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "CaptionWriter"),
    },
    FieldProperty {
        field: FieldName::Title,
        spec: alt(DC_NAMESPACE, "dc", "title"),
    },
    FieldProperty {
        field: FieldName::Keywords,
        spec: bag(DC_NAMESPACE, "dc", "subject"),
    },
    FieldProperty {
        field: FieldName::Creator,
        spec: seq(DC_NAMESPACE, "dc", "creator"),
    },
    FieldProperty {
        field: FieldName::CreatorJobTitle,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "AuthorsPosition"),
    },
    FieldProperty {
        field: FieldName::CreditLine,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Credit"),
    },
    FieldProperty {
        field: FieldName::Source,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Source"),
    },
    FieldProperty {
        field: FieldName::CopyrightNotice,
        spec: alt(DC_NAMESPACE, "dc", "rights"),
    },
    FieldProperty {
        field: FieldName::Instructions,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Instructions"),
    },
    FieldProperty {
        field: FieldName::JobId,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "TransmissionReference"),
    },
    FieldProperty {
        field: FieldName::DateCreated,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "DateCreated"),
    },
    FieldProperty {
        field: FieldName::Sublocation,
        spec: simple(IPTC_CORE_NAMESPACE, "Iptc4xmpCore", "Location"),
    },
    FieldProperty {
        field: FieldName::City,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "City"),
    },
    FieldProperty {
        field: FieldName::ProvinceState,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "State"),
    },
    FieldProperty {
        field: FieldName::Country,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Country"),
    },
    FieldProperty {
        field: FieldName::CountryCode,
        spec: simple(IPTC_CORE_NAMESPACE, "Iptc4xmpCore", "CountryCode"),
    },
    FieldProperty {
        field: FieldName::Category,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Category"),
    },
    FieldProperty {
        field: FieldName::SupplementalCategories,
        spec: bag(PHOTOSHOP_NAMESPACE, "photoshop", "SupplementalCategories"),
    },
    FieldProperty {
        field: FieldName::Urgency,
        spec: simple(PHOTOSHOP_NAMESPACE, "photoshop", "Urgency"),
    },
    FieldProperty {
        field: FieldName::Event,
        spec: simple(IPTC_EXT_NAMESPACE, "Iptc4xmpExt", "Event"),
    },
    FieldProperty {
        field: FieldName::PersonsShown,
        spec: bag(IPTC_EXT_NAMESPACE, "Iptc4xmpExt", "PersonInImage"),
    },
    FieldProperty {
        field: FieldName::UsageTerms,
        spec: alt(XMP_RIGHTS_NAMESPACE, "xmpRights", "UsageTerms"),
    },
    FieldProperty {
        field: FieldName::WebStatement,
        spec: simple(XMP_RIGHTS_NAMESPACE, "xmpRights", "WebStatement"),
    },
    FieldProperty {
        field: FieldName::DigitalSourceType,
        spec: simple(IPTC_EXT_NAMESPACE, "Iptc4xmpExt", "DigitalSourceType"),
    },
    FieldProperty {
        field: FieldName::CreatorAddress,
        spec: contact_member("CiAdrExtadr"),
    },
    FieldProperty {
        field: FieldName::CreatorCity,
        spec: contact_member("CiAdrCity"),
    },
    FieldProperty {
        field: FieldName::CreatorRegion,
        spec: contact_member("CiAdrRegion"),
    },
    FieldProperty {
        field: FieldName::CreatorPostalCode,
        spec: contact_member("CiAdrPcode"),
    },
    FieldProperty {
        field: FieldName::CreatorCountry,
        spec: contact_member("CiAdrCtry"),
    },
    FieldProperty {
        field: FieldName::CreatorEmail,
        spec: contact_member("CiEmailWork"),
    },
    FieldProperty {
        field: FieldName::CreatorPhone,
        spec: contact_member("CiTelWork"),
    },
    FieldProperty {
        field: FieldName::CreatorWebsite,
        spec: contact_member("CiUrlWork"),
    },
    FieldProperty {
        field: FieldName::AltText,
        spec: alt(IPTC_CORE_NAMESPACE, "Iptc4xmpCore", "AltTextAccessibility"),
    },
    FieldProperty {
        field: FieldName::ExtendedDescription,
        spec: alt(IPTC_CORE_NAMESPACE, "Iptc4xmpCore", "ExtDescrAccessibility"),
    },
];

pub(crate) const RATING_PROPERTY: PropertySpec = simple(XMP_NAMESPACE, "xmp", "Rating");
pub(crate) const LABEL_PROPERTY: PropertySpec = simple(XMP_NAMESPACE, "xmp", "Label");
pub(crate) const TAGGED_PROPERTY: PropertySpec =
    simple(PHOTOMECHANIC_NAMESPACE, "photomechanic", "Tagged");
const ORIENTATION_PROPERTY: PropertySpec = simple(TIFF_NAMESPACE, "tiff", "Orientation");

pub const EXIF_NAMESPACE: &str = "http://ns.adobe.com/exif/1.0/";

pub fn parse_xmp(packet: &str) -> crate::error::Result<XmlElement> {
    let mut document = parse_document(packet)?;
    repair_undeclared_prefixes(&mut document);
    Ok(document)
}

pub fn serialize_packet(document: &XmlElement) -> String {
    format!(
        "{XPACKET_HEADER}{}{XPACKET_FOOTER}",
        serialize_document(document)
    )
}

/// The packet made `length` bytes long with blanks before its trailer, or `None` when it is
/// longer than that already.
pub(crate) fn packet_padded_to(packet: &[u8], length: usize) -> Option<Vec<u8>> {
    let body = packet.strip_suffix(XPACKET_FOOTER.as_bytes())?;
    let padding = (0..length.checked_sub(packet.len())?).map(|position| {
        match position % PADDING_LINE_BYTES == PADDING_LINE_BYTES - 1 {
            true => b'\n',
            false => b' ',
        }
    });
    Some(
        body.iter()
            .copied()
            .chain(padding)
            .chain(XPACKET_FOOTER.bytes())
            .collect(),
    )
}

/// The length to write `packet` at where `room` bytes held the last one: the same, unless that
/// leaves a later save too little to write over.
pub(crate) fn length_with_padding(packet: &[u8], room: usize) -> usize {
    room.max(packet.len() + PACKET_PADDING_BYTES)
}

/// Whether a packet lets a program write another over it.
pub(crate) fn is_marked_writable(packet: &[u8]) -> bool {
    let trailer = packet
        .windows(XPACKET_TRAILER_START.len())
        .rposition(|window| window == XPACKET_TRAILER_START)
        .and_then(|start| packet.get(start + XPACKET_TRAILER_START.len()..));
    trailer.is_some_and(|rest| rest.starts_with(b"\"w\"") || rest.starts_with(b"'w'"))
}

pub fn new_document() -> XmlElement {
    let description = XmlElement::qualified(RDF_NAMESPACE, "Description", "rdf")
        .with_attribute("rdf:about", "")
        .with_attribute("xmlns:rdf", RDF_NAMESPACE)
        .with_attribute("xmlns:dc", DC_NAMESPACE)
        .with_attribute("xmlns:photoshop", PHOTOSHOP_NAMESPACE)
        .with_attribute("xmlns:xmp", XMP_NAMESPACE)
        .with_attribute("xmlns:xmpRights", XMP_RIGHTS_NAMESPACE)
        .with_attribute("xmlns:Iptc4xmpCore", IPTC_CORE_NAMESPACE)
        .with_attribute("xmlns:Iptc4xmpExt", IPTC_EXT_NAMESPACE)
        .with_attribute("xmlns:photomechanic", PHOTOMECHANIC_NAMESPACE);
    let rdf = XmlElement::qualified(RDF_NAMESPACE, "RDF", "rdf")
        .with_attribute("xmlns:rdf", RDF_NAMESPACE)
        .with_child(description);
    XmlElement::qualified(XMPMETA_NAMESPACE, "xmpmeta", "x")
        .with_attribute("xmlns:x", XMPMETA_NAMESPACE)
        .with_attribute("x:xmptk", "cull")
        .with_child(rdf)
}

pub fn packet_for(metadata: &PhotoMetadata) -> String {
    let mut document = new_document();
    merge_metadata(&mut document, metadata);
    serialize_packet(&document)
}

pub fn read_metadata(document: &XmlElement) -> PhotoMetadata {
    let mut fields = MetadataFields::default();
    let contact_members = contact_members(document);
    for property in FIELD_PROPERTIES {
        let texts = match property.spec.container {
            Container::ContactMember => member_texts(&contact_members, property.spec.local),
            _ => property_texts(document, property.spec),
        };
        assign_field(&mut fields, property.field, texts);
    }
    let (rating, raw_rating) = rating_of(document);
    let (label, raw_label) = label_of(document);
    PhotoMetadata {
        fields,
        rating,
        label,
        tagged: tagged_of(document),
        orientation: orientation_of(document),
        unshown_contact_info: serialize_unshown(contact_members),
        crop: crop_statement_of(document),
        raw_rating,
        raw_label,
    }
}

// A sidecar's property wins even when empty, which is how it clears the file's value. Crop edges
// only mean something together, so they are replaced together.
pub(crate) fn overlay_sidecar(metadata: &mut PhotoMetadata, sidecar: &XmlElement) {
    let stated = read_metadata(sidecar);
    for property in FIELD_PROPERTIES {
        if has_property(sidecar, property.spec) {
            let value = fields::value(&stated.fields, property.field);
            fields::set(&mut metadata.fields, property.field, value);
        }
    }
    if has_property(sidecar, RATING_PROPERTY) {
        metadata.rating = stated.rating;
        metadata.raw_rating = stated.raw_rating;
    }
    if has_property(sidecar, LABEL_PROPERTY) {
        metadata.label = stated.label;
        metadata.raw_label = stated.raw_label;
    }
    if has_property(sidecar, TAGGED_PROPERTY) {
        metadata.tagged = stated.tagged;
    }
    if has_property(sidecar, ORIENTATION_PROPERTY) {
        metadata.orientation = stated.orientation;
    }
    if stated.unshown_contact_info.is_some() {
        metadata.unshown_contact_info = stated.unshown_contact_info;
    }
    if stated.crop != CropStatement::Unstated {
        metadata.crop = stated.crop;
    }
}

pub(crate) fn states_part(document: &XmlElement, part: MetadataPart) -> bool {
    match spec_of(part) {
        Some(spec) => has_property(document, spec),
        None if part == MetadataPart::Crop => states_a_crop(document),
        None => contact::unshown_contact_members(document).is_some(),
    }
}

pub(crate) fn remove_part(document: &mut XmlElement, part: MetadataPart) {
    match spec_of(part) {
        Some(spec) => remove_property(document, spec),
        // why: replacing with nothing rewrites the structure, even where there is nothing to drop
        None if !states_part(document, part) => {}
        None if part == MetadataPart::Crop => remove_crop_statement(document),
        None => contact::replace_unshown_members(document, None),
    }
}

/// States the part as empty, so that it stands over what a file underneath still says.
pub(crate) fn state_as_empty(document: &mut XmlElement, part: MetadataPart) {
    let Some(spec) = spec_of(part) else {
        return;
    };
    let no_stars = (part == MetadataPart::Rating).then(|| Rating::default().stars().to_string());
    replace_property(document, spec, Some(no_stars.into_iter().collect()));
}

// None for what is not one property: the contact members that are no field, and a crop.
fn spec_of(part: MetadataPart) -> Option<PropertySpec> {
    let spec = match part {
        MetadataPart::Field(field) => property_of(field),
        MetadataPart::Rating => RATING_PROPERTY,
        MetadataPart::Label => LABEL_PROPERTY,
        MetadataPart::Tagged => TAGGED_PROPERTY,
        MetadataPart::Orientation => ORIENTATION_PROPERTY,
        MetadataPart::CreatorContactInfo | MetadataPart::Crop => return None,
    };
    Some(spec)
}

pub fn merge_metadata(document: &mut XmlElement, metadata: &PhotoMetadata) {
    let current = read_metadata(document);
    for property in FIELD_PROPERTIES {
        let new_value = fields::value(&metadata.fields, property.field);
        if new_value == fields::value(&current.fields, property.field) {
            continue;
        }
        let texts = field_texts(&metadata.fields, property.field);
        replace_property(
            document,
            property.spec,
            (!texts.is_empty()).then_some(texts),
        );
    }
    let rating_is_set =
        metadata.rating != current.rating || metadata.raw_rating != current.raw_rating;
    if rating_is_set {
        remove_property(document, RATING_PROPERTY);
        let stated = Some(metadata.rating).filter(|&rating| rating != Rating::default());
        let stated = stated.map(|rating| i32::from(i8::from(rating)));
        if let Some(value) = stated.or(metadata.raw_rating) {
            append_property(document, RATING_PROPERTY, vec![value.to_string()]);
        }
    }
    let label_is_set = metadata.label != current.label || metadata.raw_label != current.raw_label;
    if label_is_set {
        remove_property(document, LABEL_PROPERTY);
        let color_name = metadata
            .label
            .map(|label| color_label_name(label).to_owned());
        if let Some(text) = color_name.or_else(|| metadata.raw_label.clone()) {
            append_property(document, LABEL_PROPERTY, vec![text]);
        }
    }
    if metadata.tagged != current.tagged {
        remove_property(document, TAGGED_PROPERTY);
        if metadata.tagged {
            append_property(document, TAGGED_PROPERTY, vec!["True".to_owned()]);
        }
    }
    if metadata.orientation != current.orientation {
        remove_property(document, ORIENTATION_PROPERTY);
        if let Some(orientation) = metadata.orientation {
            let exif_value = (orientation as u16).to_string();
            append_property(document, ORIENTATION_PROPERTY, vec![exif_value]);
        }
    }
    if metadata.unshown_contact_info != current.unshown_contact_info {
        contact::replace_unshown_members(document, metadata.unshown_contact_info.as_deref());
    }
}

fn field_texts(fields: &MetadataFields, field: FieldName) -> Vec<String> {
    match fields::value(fields, field) {
        Some(FieldValue::Text(text)) if !text.trim().is_empty() => vec![text],
        Some(FieldValue::Number(number)) => vec![number.to_string()],
        Some(FieldValue::List(items)) => items,
        _ => Vec::new(),
    }
}

pub(crate) fn set_simple_date(
    document: &mut XmlElement,
    namespace: &'static str,
    prefix: &'static str,
    local: &'static str,
    value: &str,
) {
    let spec = simple(namespace, prefix, local);
    remove_property(document, spec);
    append_property(document, spec, vec![value.to_owned()]);
}

pub(crate) fn carries_no_properties(document: &XmlElement) -> bool {
    let Some(rdf) = document.find(RDF_NAMESPACE, "RDF") else {
        return true;
    };
    rdf.child_elements().all(|description| {
        description.child_elements().next().is_none()
            && description.attributes.iter().all(|attribute| {
                attribute.name == "rdf:about" || attribute.name.starts_with("xmlns")
            })
    })
}

pub(crate) fn remove_simple_date(
    document: &mut XmlElement,
    namespace: &'static str,
    prefix: &'static str,
    local: &'static str,
) {
    remove_property(document, simple(namespace, prefix, local));
}

pub(crate) fn simple_date_text(
    document: &XmlElement,
    namespace: &'static str,
    local: &'static str,
) -> Option<String> {
    let spec = simple(namespace, "", local);
    property_texts(document, spec).into_iter().next()
}

fn assign_field(fields: &mut MetadataFields, field: FieldName, texts: Vec<String>) {
    if texts.is_empty() {
        return;
    }
    if field.takes_a_list() {
        let items = texts
            .into_iter()
            .map(|text| text.trim().to_owned())
            .collect();
        fields::set(fields, field, Some(FieldValue::List(items)));
    } else {
        let text = texts.join(", ").trim().to_owned();
        fields::set(fields, field, Some(FieldValue::Text(text)));
    }
}

fn rating_of(document: &XmlElement) -> (Rating, Option<i32>) {
    let texts = property_texts(document, RATING_PROPERTY);
    let Some(text) = texts.first() else {
        return (Rating::default(), None);
    };
    let Ok(value) = text.trim().parse::<i32>() else {
        return (Rating::default(), None);
    };
    match i8::try_from(value).map(Rating::try_from) {
        Ok(Ok(rating)) => (rating, None),
        _ => (Rating::default(), Some(value)),
    }
}

fn label_of(document: &XmlElement) -> (Option<ColorLabel>, Option<String>) {
    let texts = property_texts(document, LABEL_PROPERTY);
    let Some(text) = texts.first() else {
        return (None, None);
    };
    let trimmed = text.trim();
    match color_label_of(trimmed) {
        Some(label) => (Some(label), None),
        None if trimmed.is_empty() => (None, None),
        None => (None, Some(trimmed.to_owned())),
    }
}

fn orientation_of(document: &XmlElement) -> Option<Orientation> {
    let texts = property_texts(document, ORIENTATION_PROPERTY);
    let value: u16 = texts.first()?.trim().parse().ok()?;
    (LOWEST_TIFF_ORIENTATION..=HIGHEST_TIFF_ORIENTATION)
        .contains(&value)
        .then(|| Orientation::from_exif(value))
}

fn tagged_of(document: &XmlElement) -> bool {
    property_texts(document, TAGGED_PROPERTY)
        .first()
        .map(|text| matches!(text.trim().to_lowercase().as_str(), "true" | "yes" | "1"))
        .unwrap_or(false)
}

pub(crate) fn append_element_to_description(document: &mut XmlElement, mut element: XmlElement) {
    let root_attributes = document.attributes.clone();
    let rdf = ensure_rdf_container(document);
    let target_index = description_index_for(rdf, &element.namespace);
    let enclosing_attributes = [rdf.attributes.clone(), root_attributes].concat();
    if let XmlContent::Element(target) = &mut rdf.content[target_index] {
        declare_namespaces_of(&mut element, target, &enclosing_attributes);
        target.content.push(XmlContent::Element(element));
    }
}

pub(crate) fn property_of(field: FieldName) -> PropertySpec {
    FIELD_PROPERTIES
        .iter()
        .find(|property| property.field == field)
        .expect("every field has an XMP property")
        .spec
}

pub(crate) fn has_property(element: &XmlElement, spec: PropertySpec) -> bool {
    if spec.container == Container::ContactMember {
        return contact::has_member(element, spec.local);
    }
    element
        .attributes
        .iter()
        .any(|attribute| attribute_matches_spec(attribute, spec))
        || element.child_elements().any(|child| {
            (child.namespace == spec.namespace && child.local == spec.local)
                || has_property(child, spec)
        })
}

pub(crate) fn replace_property(
    document: &mut XmlElement,
    spec: PropertySpec,
    texts: Option<Vec<String>>,
) {
    if spec.container == Container::ContactMember {
        let text = texts.map(|texts| texts.into_iter().next().unwrap_or_default());
        contact::set_member(document, spec.local, text);
        return;
    }
    match texts {
        None => remove_property(document, spec),
        Some(texts) => replace_property_texts(document, spec, texts),
    }
}

fn replace_property_texts(document: &mut XmlElement, spec: PropertySpec, texts: Vec<String>) {
    let existing_alt = existing_alt(document, spec);
    remove_property(document, spec);
    match existing_alt {
        Some(mut alt) if texts.len() == 1 => {
            replace_alt_text(&mut alt, &texts[0]);
            let property =
                XmlElement::qualified(spec.namespace, spec.local, spec.prefix).with_child(alt);
            append_element_to_description(document, property);
        }
        _ => append_property(document, spec, texts),
    }
}

fn existing_alt(document: &XmlElement, spec: PropertySpec) -> Option<XmlElement> {
    if spec.container != Container::Alt {
        return None;
    }
    find_property_element_with_alt(document, spec.namespace, spec.local)
        .and_then(rdf_alt_child)
        .cloned()
}

fn find_property_element_with_alt<'a>(
    element: &'a XmlElement,
    namespace: &str,
    local: &str,
) -> Option<&'a XmlElement> {
    element.child_elements().find_map(|child| {
        if child.namespace == namespace && child.local == local && rdf_alt_child(child).is_some() {
            return Some(child);
        }
        find_property_element_with_alt(child, namespace, local)
    })
}

fn rdf_alt_child(element: &XmlElement) -> Option<&XmlElement> {
    element
        .child_elements()
        .find(|child| child.namespace == RDF_NAMESPACE && child.local == "Alt")
}

fn replace_alt_text(alt: &mut XmlElement, text: &str) {
    drop_repeated_default_language(alt);
    match default_language_text(alt) {
        Some(old_default) => replace_default_language_text(alt, &old_default, text),
        None => replace_text_without_default_language(alt, text),
    }
}

fn drop_repeated_default_language(alt: &mut XmlElement) {
    let repeated_defaults: Vec<usize> = alt
        .content
        .iter()
        .enumerate()
        .filter(|(_, content)| is_default_language_content(content))
        .map(|(index, _)| index)
        .skip(1)
        .collect();
    for index in repeated_defaults.into_iter().rev() {
        alt.content.remove(index);
    }
}

fn is_default_language_content(content: &XmlContent) -> bool {
    matches!(
        content,
        XmlContent::Element(item) if is_alt_item(item) && is_default_language(item)
    )
}

fn default_language_text(alt: &XmlElement) -> Option<String> {
    alt.child_elements()
        .find(|item| is_alt_item(item) && is_default_language(item))
        .map(XmlElement::direct_text)
}

fn replace_default_language_text(alt: &mut XmlElement, old_default: &str, text: &str) {
    for item in alt.child_elements_mut() {
        if !is_alt_item(item) {
            continue;
        }
        if is_default_language(item) || item.direct_text() == old_default {
            replace_direct_text(item, text);
        }
    }
}

fn replace_text_without_default_language(alt: &mut XmlElement, text: &str) {
    let item_count = alt
        .child_elements()
        .filter(|item| is_alt_item(item))
        .count();
    if item_count == 1 {
        let item = alt
            .child_elements_mut()
            .find(|item| is_alt_item(item))
            .expect("the Alt has one item");
        replace_direct_text(item, text);
    } else {
        append_default_language_item(alt, text);
    }
}

fn append_default_language_item(alt: &mut XmlElement, text: &str) {
    // The reader joins every language without x-default, so an x-default entry wins on read-back.
    let prefix = alt.name.split_once(':').map_or("rdf", |(prefix, _)| prefix);
    let item = XmlElement::qualified(RDF_NAMESPACE, "li", prefix)
        .with_attribute("xml:lang", DEFAULT_LANGUAGE)
        .with_text(text);
    alt.content.push(XmlContent::Element(item));
}

fn is_alt_item(element: &XmlElement) -> bool {
    element.namespace == RDF_NAMESPACE && element.local == "li"
}

fn is_default_language(element: &XmlElement) -> bool {
    element.attribute("xml:lang") == Some(DEFAULT_LANGUAGE)
}

fn replace_direct_text(element: &mut XmlElement, text: &str) {
    element
        .content
        .retain(|content| !matches!(content, XmlContent::Text(_)));
    element.content.push(XmlContent::Text(text.to_owned()));
}

fn append_property(document: &mut XmlElement, spec: PropertySpec, texts: Vec<String>) {
    append_element_to_description(document, property_element(spec, &texts));
}

fn property_element(spec: PropertySpec, texts: &[String]) -> XmlElement {
    let element = XmlElement::qualified(spec.namespace, spec.local, spec.prefix);
    match spec.container {
        Container::Simple | Container::ContactMember => {
            let text = texts.first().cloned().unwrap_or_default();
            element.with_text(&text)
        }
        Container::Bag => element.with_child(rdf_container_element("Bag", texts, None)),
        Container::Seq => element.with_child(rdf_container_element("Seq", texts, None)),
        Container::Alt => {
            element.with_child(rdf_container_element("Alt", texts, Some(DEFAULT_LANGUAGE)))
        }
    }
}

fn rdf_container_element(kind: &str, texts: &[String], language: Option<&str>) -> XmlElement {
    let mut container = XmlElement::qualified(RDF_NAMESPACE, kind, "rdf");
    for text in texts {
        let mut item = XmlElement::qualified(RDF_NAMESPACE, "li", "rdf").with_text(text);
        if let Some(language) = language {
            item = item.with_attribute("xml:lang", language);
        }
        container.content.push(XmlContent::Element(item));
    }
    container
}

fn ensure_rdf_container(document: &mut XmlElement) -> &mut XmlElement {
    if is_rdf_element(document) {
        return document;
    }
    let index = match document.content.iter().position(is_rdf_content) {
        Some(index) => index,
        None => {
            let rdf = XmlElement::qualified(RDF_NAMESPACE, "RDF", "rdf")
                .with_attribute("xmlns:rdf", RDF_NAMESPACE);
            document.content.push(XmlContent::Element(rdf));
            document.content.len() - 1
        }
    };
    match &mut document.content[index] {
        XmlContent::Element(rdf) => rdf,
        _ => unreachable!("the RDF element was just found or pushed"),
    }
}

fn is_rdf_content(item: &XmlContent) -> bool {
    matches!(item, XmlContent::Element(element) if is_rdf_element(element))
}

fn is_rdf_element(element: &XmlElement) -> bool {
    element.namespace == RDF_NAMESPACE && element.local == "RDF"
}

fn description_index_for(rdf: &mut XmlElement, namespace: &str) -> usize {
    let declared = rdf
        .content
        .iter()
        .position(|item| describes_namespace(item, namespace));
    if let Some(index) = declared {
        return index;
    }
    let first = rdf.content.iter().position(is_description_content);
    if let Some(index) = first {
        return index;
    }
    let description = XmlElement::qualified(RDF_NAMESPACE, "Description", "rdf")
        .with_attribute("rdf:about", "")
        .with_attribute("xmlns:rdf", RDF_NAMESPACE);
    rdf.content.push(XmlContent::Element(description));
    rdf.content.len() - 1
}

fn is_description_content(item: &XmlContent) -> bool {
    matches!(item, XmlContent::Element(element) if is_description(element))
}

pub(crate) fn is_description(element: &XmlElement) -> bool {
    element.namespace == RDF_NAMESPACE && element.local == "Description"
}

fn describes_namespace(item: &XmlContent, namespace: &str) -> bool {
    match item {
        XmlContent::Element(element) => {
            is_description_content(item) && description_declares(element, namespace)
        }
        XmlContent::Text(_) => false,
    }
}

fn description_declares(description: &XmlElement, namespace: &str) -> bool {
    description.attributes.iter().any(|attribute| {
        (attribute.name.starts_with("xmlns:") || attribute.name == "xmlns")
            && attribute.value == namespace
    })
}

pub(crate) fn remove_property(element: &mut XmlElement, spec: PropertySpec) {
    if spec.container == Container::ContactMember {
        contact::set_member(element, spec.local, None);
        return;
    }
    element.content.retain(|item| !is_spec_element(item, spec));
    element
        .attributes
        .retain(|attribute| !attribute_matches_spec(attribute, spec));
    for child in element.child_elements_mut() {
        remove_property(child, spec);
    }
}

fn is_spec_element(item: &XmlContent, spec: PropertySpec) -> bool {
    matches!(item, XmlContent::Element(element)
        if element.namespace == spec.namespace && element.local == spec.local)
}

fn attribute_matches_spec(attribute: &XmlAttribute, spec: PropertySpec) -> bool {
    let canonical_name = format!("{}:{}", spec.prefix, spec.local);
    (attribute.namespace == spec.namespace && attribute.local == spec.local)
        || (attribute.namespace.is_empty() && attribute.name == canonical_name)
}

// The helpers below see only what the top-level descriptions say: saved snapshots nest settings
// of their own under the same names.
pub(crate) fn described_text(document: &XmlElement, spec: PropertySpec) -> Option<String> {
    let rdf = match is_rdf_element(document) {
        true => document,
        false => document.find(RDF_NAMESPACE, "RDF")?,
    };
    let mut descriptions = rdf.child_elements().filter(|child| is_description(child));
    descriptions.find_map(|description| {
        let attribute = description
            .attributes
            .iter()
            .find(|attribute| attribute_matches_spec(attribute, spec));
        match attribute {
            Some(attribute) => Some(attribute.value.clone()),
            None => description
                .find(spec.namespace, spec.local)
                .map(XmlElement::direct_text),
        }
    })
}

pub(crate) fn set_described_text(document: &mut XmlElement, spec: PropertySpec, text: &str) {
    remove_described(document, spec.namespace, |local| local == spec.local);
    append_property(document, spec, vec![text.to_owned()]);
}

pub(crate) fn remove_described(
    document: &mut XmlElement,
    namespace: &str,
    is_unwanted: impl Fn(&str) -> bool,
) {
    let rdf = ensure_rdf_container(document);
    for description in rdf
        .child_elements_mut()
        .filter(|child| is_description(child))
    {
        description.remove_children_where(|child| {
            child.namespace != namespace || !is_unwanted(&child.local)
        });
        description
            .attributes
            .retain(|attribute| attribute.namespace != namespace || !is_unwanted(&attribute.local));
    }
}

pub(crate) fn property_texts(document: &XmlElement, spec: PropertySpec) -> Vec<String> {
    if spec.container == Container::ContactMember {
        return member_texts(&contact_members(document), spec.local);
    }
    let mut texts = Vec::new();
    collect_property_texts(document, spec, &mut texts);
    texts
}

fn collect_property_texts(element: &XmlElement, spec: PropertySpec, texts: &mut Vec<String>) {
    for attribute in &element.attributes {
        if attribute_matches_spec(attribute, spec) {
            texts.push(attribute.value.clone());
        }
    }
    for child in element.child_elements() {
        if child.namespace == spec.namespace && child.local == spec.local {
            texts.extend(element_value_texts(child));
        } else {
            collect_property_texts(child, spec, texts);
        }
    }
}

pub(crate) fn element_value_texts(element: &XmlElement) -> Vec<String> {
    let container = element.child_elements().find(|child| {
        child.namespace == RDF_NAMESPACE && matches!(child.local.as_str(), "Bag" | "Seq" | "Alt")
    });
    let Some(container) = container else {
        // RDF also writes a URI value as an attribute.
        if let Some(uri) = element.attribute("rdf:resource") {
            return vec![uri.to_owned()];
        }
        let text = element.direct_text();
        return if text.trim().is_empty() {
            Vec::new()
        } else {
            vec![text]
        };
    };
    let items: Vec<&XmlElement> = container
        .child_elements()
        .filter(|child| child.namespace == RDF_NAMESPACE && child.local == "li")
        .collect();
    if container.local == "Alt" {
        let default_language: Vec<&XmlElement> = items
            .iter()
            .copied()
            .filter(|item| item.attribute("xml:lang") == Some(DEFAULT_LANGUAGE))
            .collect();
        if !default_language.is_empty() {
            return default_language
                .into_iter()
                .map(|item| item.direct_text())
                .collect();
        }
    }
    items.into_iter().map(|item| item.direct_text()).collect()
}

pub(crate) fn color_label_name(label: ColorLabel) -> &'static str {
    match label {
        ColorLabel::Red => "Red",
        ColorLabel::Yellow => "Yellow",
        ColorLabel::Green => "Green",
        ColorLabel::Blue => "Blue",
        ColorLabel::Purple => "Purple",
    }
}

fn color_label_of(text: &str) -> Option<ColorLabel> {
    match text.to_lowercase().as_str() {
        "red" => Some(ColorLabel::Red),
        "yellow" => Some(ColorLabel::Yellow),
        "green" => Some(ColorLabel::Green),
        "blue" => Some(ColorLabel::Blue),
        "purple" => Some(ColorLabel::Purple),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_metadata() -> PhotoMetadata {
        PhotoMetadata {
            fields: MetadataFields {
                headline: Some("FCB 2–1 Sevilla".to_owned()),
                description: Some("Lewandowski scores\nthe winner".to_owned()),
                description_writer: Some("Ada Lind".to_owned()),
                title: Some("FCB-SEV-001".to_owned()),
                keywords: vec!["football".to_owned(), "la liga".to_owned()],
                creator: Some("Ada Lind".to_owned()),
                creator_job_title: Some("Staff photographer".to_owned()),
                credit_line: Some("Sportfotografen".to_owned()),
                source: Some("Sportfotografen".to_owned()),
                copyright_notice: Some("© Ada Lind".to_owned()),
                instructions: Some("Credit required".to_owned()),
                job_id: Some("JOB-2026-042".to_owned()),
                date_created: Some("2026-10-27T20:15:04".to_owned()),
                sublocation: Some("Spotify Camp Nou".to_owned()),
                city: Some("Barcelona".to_owned()),
                province_state: Some("Catalonia".to_owned()),
                country: Some("Spain".to_owned()),
                country_code: Some("ES".to_owned()),
                category: Some("SPO".to_owned()),
                supplemental_categories: vec!["soccer".to_owned()],
                urgency: Some(3),
                event: Some("La Liga matchday 8".to_owned()),
                persons_shown: vec!["Lewandowski".to_owned()],
                ..MetadataFields::default()
            },
            rating: Rating::new(4).unwrap(),
            label: Some(ColorLabel::Green),
            tagged: true,
            orientation: Some(Orientation::Rotate90),
            unshown_contact_info: None,
            crop: CropStatement::Unstated,
            raw_rating: None,
            raw_label: None,
        }
    }

    #[test]
    fn round_trips_every_field_through_a_fresh_packet() {
        let metadata = sample_metadata();
        let packet = packet_for(&metadata);
        let reparsed = parse_xmp(&packet).unwrap();
        assert_eq!(read_metadata(&reparsed), metadata);
    }

    #[test]
    fn an_empty_metadata_packet_reads_back_as_default() {
        let packet = packet_for(&PhotoMetadata::default());
        let reparsed = parse_xmp(&packet).unwrap();
        assert_eq!(read_metadata(&reparsed), PhotoMetadata::default());
    }

    #[test]
    fn merging_into_a_sidecar_preserves_unknown_properties() {
        let existing = parse_xmp(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\" xmlns:crs=\"http://ns.adobe.com/camera-raw-settings/1.0/\">
  <rdf:Description rdf:about=\"\">
   <crs:Exposure2012>+0.35</crs:Exposure2012>
   <crs:Presence>
    <rdf:Description>
     <crs:Clarity>5</crs:Clarity>
    </rdf:Description>
   </crs:Presence>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>",
        )
        .unwrap();
        let mut merged = existing.clone();
        merge_metadata(
            &mut merged,
            &PhotoMetadata {
                fields: MetadataFields {
                    city: Some("Göteborg".to_owned()),
                    ..MetadataFields::default()
                },
                ..PhotoMetadata::default()
            },
        );
        let read_back = read_metadata(&merged);
        assert_eq!(read_back.fields.city.as_deref(), Some("Göteborg"));
        assert!(read_back.fields.headline.is_none());
        let serialized = serialize_document(&merged);
        assert!(serialized.contains("crs:Exposure2012"));
        assert!(serialized.contains("crs:Clarity"));
    }

    #[test]
    fn merging_replaces_only_known_properties() {
        let mut document = new_document();
        merge_metadata(&mut document, &sample_metadata());
        let second = PhotoMetadata {
            fields: MetadataFields {
                city: Some("Stockholm".to_owned()),
                keywords: Vec::new(),
                ..MetadataFields::default()
            },
            rating: Rating::default(),
            label: None,
            tagged: false,
            orientation: None,
            unshown_contact_info: None,
            crop: CropStatement::Unstated,
            raw_rating: None,
            raw_label: None,
        };
        merge_metadata(&mut document, &second);
        let read_back = read_metadata(&document);
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
        assert_eq!(read_back.fields.headline, None);
        assert!(read_back.fields.keywords.is_empty());
        assert_eq!(read_back.rating, Rating::default());
        assert_eq!(read_back.label, None);
        assert!(!read_back.tagged);
    }

    #[test]
    fn reads_the_compact_attribute_form_of_xmp() {
        let document = parse_xmp(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">
  <rdf:Description rdf:about=\"\" photoshop:City=\"Oslo\" xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"/>
 </rdf:RDF>
</x:xmpmeta>",
        )
        .unwrap();
        let read_back = read_metadata(&document);
        assert_eq!(read_back.fields.city.as_deref(), Some("Oslo"));
    }

    #[test]
    fn merging_rewrites_the_compact_attribute_form_as_an_element() {
        let mut document = parse_xmp(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">
  <rdf:Description rdf:about=\"\" photoshop:City=\"Oslo\" xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\"/>
 </rdf:RDF>
</x:xmpmeta>",
        )
        .unwrap();
        merge_metadata(
            &mut document,
            &PhotoMetadata {
                fields: MetadataFields {
                    city: Some("Bergen".to_owned()),
                    ..MetadataFields::default()
                },
                ..PhotoMetadata::default()
            },
        );
        let read_back = read_metadata(&document);
        assert_eq!(read_back.fields.city.as_deref(), Some("Bergen"));
        let serialized = serialize_document(&document);
        assert!(!serialized.contains("photoshop:City=\""));
    }

    fn descriptions_packet(descriptions: &[&str]) -> String {
        let descriptions: String = descriptions
            .iter()
            .map(|property| {
                format!(
                    "<rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">{property}</rdf:Description>"
                )
            })
            .collect();
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">{descriptions}</rdf:RDF></x:xmpmeta>"
        )
    }

    fn description_packet(property: &str) -> String {
        descriptions_packet(&[property])
    }

    fn description_attribute_packet(value: &str) -> String {
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" dc:description=\"{value}\"/></rdf:RDF></x:xmpmeta>"
        )
    }

    #[test]
    fn merging_a_language_alternative_keeps_the_entries_it_did_not_edit() {
        let cases = [
            (
                "x-default replaced, other languages kept with attributes and order",
                description_packet(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\" xml:note=\"keep\">Svensk</rdf:li><rdf:li xml:lang=\"x-default\">Gammal</rdf:li><rdf:li xml:lang=\"de-DE\">Deutsch</rdf:li></rdf:Alt></dc:description>",
                ),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\" xml:note=\"keep\">Svensk</rdf:li><rdf:li xml:lang=\"x-default\">Ny</rdf:li><rdf:li xml:lang=\"de-DE\">Deutsch</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "concrete entry repeating the old x-default text is updated",
                description_packet(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Gammal</rdf:li><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"en-US\">Gammal</rdf:li></rdf:Alt></dc:description>",
                ),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Ny</rdf:li><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"en-US\">Ny</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "fallback entry edited when there is no x-default",
                description_packet(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\" xml:note=\"keep\">Gammal</rdf:li></rdf:Alt></dc:description>",
                ),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\" xml:note=\"keep\">Ny</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "no x-default: all languages kept and new x-default added",
                description_packet(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"de-DE\">Deutsch</rdf:li></rdf:Alt></dc:description>",
                ),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"de-DE\">Deutsch</rdf:li><rdf:li xml:lang=\"x-default\">Ny</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "attribute and rdf:Alt collapse to the edited rdf:Alt",
                "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" dc:description=\"Gammal\"><dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Gammal</rdf:li><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li></rdf:Alt></dc:description></rdf:Description></rdf:RDF></x:xmpmeta>".to_owned(),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Ny</rdf:li><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "two descriptions collapse to the edited first rdf:Alt",
                descriptions_packet(&[
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"x-default\">Gammal</rdf:li></rdf:Alt></dc:description>",
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"de-DE\">Deutsch</rdf:li><rdf:li xml:lang=\"x-default\">Gammal</rdf:li></rdf:Alt></dc:description>",
                ]),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"x-default\">Ny</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "clearing removes every language",
                description_packet(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Svensk</rdf:li><rdf:li xml:lang=\"x-default\">Gammal</rdf:li></rdf:Alt></dc:description>",
                ),
                None,
                None,
            ),
            (
                "attribute caption replaced",
                description_attribute_packet("Gammal"),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Ny</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
            (
                "plain text caption replaced",
                description_packet("<dc:description>Gammal</dc:description>"),
                Some("Ny"),
                Some(
                    "<dc:description><rdf:Alt><rdf:li xml:lang=\"x-default\">Ny</rdf:li></rdf:Alt></dc:description>",
                ),
            ),
        ];
        for (name, packet, new_description, expected_property) in cases {
            let mut document = parse_xmp(&packet).unwrap();
            let mut metadata = read_metadata(&document);
            metadata.fields.description = new_description.map(str::to_owned);

            merge_metadata(&mut document, &metadata);

            let serialized = serialize_document(&document);
            assert_eq!(
                serialized.matches("<dc:description").count(),
                usize::from(new_description.is_some()),
                "{name}: {serialized}"
            );
            match expected_property {
                Some(expected) => assert!(serialized.contains(expected), "{name}: {serialized}"),
                None => assert!(
                    !serialized.contains("dc:description"),
                    "{name}: {serialized}"
                ),
            }
            assert_eq!(
                read_metadata(&document).fields.description.as_deref(),
                new_description,
                "{name}"
            );
        }
    }

    #[test]
    fn alt_values_prefer_the_x_default_language() {
        let document = parse_xmp(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">
 <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">
  <rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">
   <dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Beskrivning</rdf:li><rdf:li xml:lang=\"x-default\">Caption</rdf:li></rdf:Alt></dc:description>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>",
        )
        .unwrap();
        let read_back = read_metadata(&document);
        assert_eq!(read_back.fields.description.as_deref(), Some("Caption"));
    }

    const PRESERVATION_PACKET: &str = r###"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/" xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/" xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/">
 <rdf:RDF>
  <rdf:Description rdf:about="">
   <xmp:Rating>7</xmp:Rating>
   <xmp:Label>Select</xmp:Label>
   <photoshop:City>Göteborg</photoshop:City>
   <photoshop:Headline>Keep me</photoshop:Headline>
   <photomechanic:Tagged>True</photomechanic:Tagged>
   <crs:Exposure2012>+0.35</crs:Exposure2012>
   <crs:Presence><crs:Clarity>5</crs:Clarity></crs:Presence>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>
"###;

    fn preservation_document() -> XmlElement {
        parse_xmp(PRESERVATION_PACKET).expect("a parseable packet")
    }

    #[test]
    fn editing_one_field_leaves_every_other_property_untouched() {
        let document = preservation_document();
        let mut edited = read_metadata(&document);
        edited.fields.city = Some("Stockholm".to_owned());
        let mut merged = document.clone();
        merge_metadata(&mut merged, &edited);
        let serialized = serialize_document(&merged);
        assert!(serialized.contains("<xmp:Rating>7</xmp:Rating>"));
        assert!(serialized.contains("<xmp:Label>Select</xmp:Label>"));
        assert!(serialized.contains("<photoshop:Headline>Keep me</photoshop:Headline>"));
        assert!(serialized.contains("<photomechanic:Tagged>True</photomechanic:Tagged>"));
        assert!(serialized.contains("<crs:Exposure2012>+0.35</crs:Exposure2012>"));
        assert!(serialized.contains("<crs:Clarity>5</crs:Clarity>"));
        assert!(serialized.contains("<photoshop:City>Stockholm</photoshop:City>"));
        assert!(!serialized.contains("Göteborg"));
        let read_back = read_metadata(&merged);
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
        assert_eq!(read_back.fields.headline.as_deref(), Some("Keep me"));
        assert_eq!(read_back.raw_rating, Some(7));
        assert_eq!(read_back.raw_label.as_deref(), Some("Select"));
        assert!(read_back.tagged);
    }

    #[test]
    fn merging_metadata_equal_to_the_document_changes_nothing() {
        let document = preservation_document();
        let unchanged = read_metadata(&document);
        let mut merged = document.clone();
        merge_metadata(&mut merged, &unchanged);
        assert_eq!(serialize_document(&merged), serialize_document(&document));
    }

    #[test]
    fn an_out_of_range_rating_and_an_arbitrary_label_are_read_as_written() {
        let document = preservation_document();
        let read_back = read_metadata(&document);
        assert_eq!(read_back.rating, Rating::default());
        assert_eq!(read_back.raw_rating, Some(7));
        assert_eq!(read_back.label, None);
        assert_eq!(read_back.raw_label.as_deref(), Some("Select"));
    }

    #[test]
    fn a_representable_rating_and_label_do_not_report_raw_values() {
        let mut document = new_document();
        merge_metadata(
            &mut document,
            &PhotoMetadata {
                rating: Rating::new(4).unwrap(),
                label: Some(ColorLabel::Green),
                ..PhotoMetadata::default()
            },
        );
        let read_back = read_metadata(&document);
        assert_eq!(read_back.rating, Rating::new(4).unwrap());
        assert_eq!(read_back.raw_rating, None);
        assert_eq!(read_back.label, Some(ColorLabel::Green));
        assert_eq!(read_back.raw_label, None);
    }

    #[test]
    fn clearing_a_field_the_model_holds_removes_the_property() {
        let document = preservation_document();
        let mut cleared = read_metadata(&document);
        cleared.fields.headline = None;
        let mut merged = document.clone();
        merge_metadata(&mut merged, &cleared);
        let serialized = serialize_document(&merged);
        assert!(!serialized.contains("photoshop:Headline"));
        assert!(serialized.contains("<xmp:Rating>7</xmp:Rating>"));
    }

    #[test]
    fn setting_a_rating_over_an_out_of_range_one_replaces_it() {
        let document = preservation_document();
        let mut rerated = read_metadata(&document);
        rerated.rating = Rating::new(3).unwrap();
        let mut merged = document.clone();
        merge_metadata(&mut merged, &rerated);
        let read_back = read_metadata(&merged);
        assert_eq!(read_back.rating, Rating::new(3).unwrap());
        assert_eq!(read_back.raw_rating, None);
        assert_eq!(read_back.raw_label.as_deref(), Some("Select"));
    }

    #[test]
    fn explicitly_clearing_an_unrepresentable_rating_removes_the_property() {
        let document = preservation_document();
        let mut cleared = read_metadata(&document);
        cleared.set_rating(Rating::default());
        let mut merged = document.clone();
        merge_metadata(&mut merged, &cleared);
        let serialized = serialize_document(&merged);
        assert!(!serialized.contains("xmp:Rating"));
        assert!(serialized.contains("<xmp:Label>Select</xmp:Label>"));
    }

    #[test]
    fn explicitly_clearing_an_unrepresentable_label_removes_the_property() {
        let document = preservation_document();
        let mut cleared = read_metadata(&document);
        cleared.set_label(None);
        let mut merged = document.clone();
        merge_metadata(&mut merged, &cleared);
        let serialized = serialize_document(&merged);
        assert!(!serialized.contains("xmp:Label"));
        assert!(serialized.contains("<xmp:Rating>7</xmp:Rating>"));
    }

    #[test]
    fn freshly_constructed_metadata_clears_unrepresentable_values() {
        let document = preservation_document();
        let mut merged = document.clone();
        merge_metadata(&mut merged, &PhotoMetadata::default());
        let serialized = serialize_document(&merged);
        assert!(!serialized.contains("xmp:Rating"));
        assert!(!serialized.contains("xmp:Label"));
    }

    #[test]
    fn setting_a_label_over_an_arbitrary_one_replaces_it() {
        let document = preservation_document();
        let mut relabeled = read_metadata(&document);
        relabeled.set_label(Some(ColorLabel::Blue));
        let mut merged = document.clone();
        merge_metadata(&mut merged, &relabeled);
        let read_back = read_metadata(&merged);
        assert_eq!(read_back.label, Some(ColorLabel::Blue));
        assert_eq!(read_back.raw_label, None);
        assert_eq!(read_back.raw_rating, Some(7));
    }

    #[test]
    fn an_unparseable_known_value_is_left_untouched() {
        let mut handcrafted = preservation_document();
        let rdf = handcrafted
            .content
            .iter_mut()
            .find_map(|item| match item {
                crate::xml::XmlContent::Element(element) => Some(element),
                crate::xml::XmlContent::Text(_) => None,
            })
            .expect("an rdf:RDF element");
        let description = rdf
            .content
            .iter_mut()
            .find_map(|item| match item {
                crate::xml::XmlContent::Element(element) => Some(element),
                crate::xml::XmlContent::Text(_) => None,
            })
            .expect("an rdf:Description element");
        description.content.push(crate::xml::XmlContent::Element(
            XmlElement::qualified("http://ns.adobe.com/photoshop/1.0/", "Urgency", "photoshop")
                .with_text("high"),
        ));
        let mut metadata = read_metadata(&handcrafted);
        metadata.fields.city = Some("Stockholm".to_owned());
        let mut merged = handcrafted.clone();
        merge_metadata(&mut merged, &metadata);
        let serialized = serialize_document(&merged);
        assert!(serialized.contains("<photoshop:Urgency>high</photoshop:Urgency>"));
        let read_back = read_metadata(&merged);
        assert_eq!(read_back.fields.urgency, None);
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
    }

    #[test]
    fn orientation_is_written_as_tiff_orientation_and_read_back() {
        let mut document = new_document();
        let rotated = PhotoMetadata {
            orientation: Some(Orientation::Rotate90),
            ..PhotoMetadata::default()
        };

        merge_metadata(&mut document, &rotated);

        let packet = serialize_packet(&document);
        assert!(packet.contains("<tiff:Orientation>6</tiff:Orientation>"));
        let read_back = read_metadata(&parse_xmp(&packet).unwrap());
        assert_eq!(read_back.orientation, Some(Orientation::Rotate90));
        merge_metadata(&mut document, &PhotoMetadata::default());
        assert!(!serialize_packet(&document).contains("Orientation"));
    }

    #[test]
    fn an_orientation_outside_one_to_eight_is_ignored_and_left_alone() {
        let packet = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:tiff="http://ns.adobe.com/tiff/1.0/"><rdf:RDF><rdf:Description rdf:about=""><tiff:Orientation>9</tiff:Orientation></rdf:Description></rdf:RDF></x:xmpmeta>"#;
        let mut document = parse_xmp(packet).unwrap();

        let read = read_metadata(&document);
        merge_metadata(&mut document, &read);

        assert_eq!(read.orientation, None);
        assert!(serialize_packet(&document).contains("<tiff:Orientation>9</tiff:Orientation>"));
    }

    #[test]
    fn removing_a_contact_member_takes_it_out_of_the_structure() {
        let mut document = new_document();
        let mut metadata = PhotoMetadata::default();
        metadata.fields.creator_city = Some("Exampleton".to_owned());
        metadata.fields.creator_country = Some("Sweden".to_owned());
        merge_metadata(&mut document, &metadata);

        remove_property(&mut document, property_of(FieldName::CreatorCity));

        let read_back = read_metadata(&document).fields;
        assert_eq!(read_back.creator_city, None);
        assert_eq!(read_back.creator_country.as_deref(), Some("Sweden"));
    }
}
