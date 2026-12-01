use cull_core::{ColorLabel, MetadataFields, Rating};
use serde::{Deserialize, Serialize};

use crate::fields::{self, FieldName, FieldValue};
use crate::xml::{XmlAttribute, XmlContent, XmlElement, parse_document, serialize_document};

pub const RDF_NAMESPACE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
pub const XMPMETA_NAMESPACE: &str = "adobe:ns:meta/";
pub const DC_NAMESPACE: &str = "http://purl.org/dc/elements/1.1/";
pub const PHOTOSHOP_NAMESPACE: &str = "http://ns.adobe.com/photoshop/1.0/";
pub const IPTC_CORE_NAMESPACE: &str = "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/";
pub const IPTC_EXT_NAMESPACE: &str = "http://iptc.org/std/Iptc4xmpExt/2008-02-29/";
pub const XMP_NAMESPACE: &str = "http://ns.adobe.com/xap/1.0/";
pub const PHOTOMECHANIC_NAMESPACE: &str = "http://ns.camerabits.com/photomechanic/1.0/";

const XPACKET_HEADER: &str = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n";
const XPACKET_FOOTER: &str = "<?xpacket end=\"w\"?>\n";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhotoMetadata {
    pub fields: MetadataFields,
    pub rating: Rating,
    pub label: Option<ColorLabel>,
    pub tagged: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Container {
    Simple,
    Bag,
    Seq,
    Alt,
}

#[derive(Debug, Clone, Copy)]
struct PropertySpec {
    namespace: &'static str,
    prefix: &'static str,
    local: &'static str,
    container: Container,
}

#[derive(Debug, Clone, Copy)]
struct FieldProperty {
    field: FieldName,
    spec: PropertySpec,
}

const fn simple(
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

const FIELD_PROPERTIES: [FieldProperty; 23] = [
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
];

const RATING_PROPERTY: PropertySpec = simple(XMP_NAMESPACE, "xmp", "Rating");
const LABEL_PROPERTY: PropertySpec = simple(XMP_NAMESPACE, "xmp", "Label");
const TAGGED_PROPERTY: PropertySpec = simple(PHOTOMECHANIC_NAMESPACE, "photomechanic", "Tagged");

pub fn parse_xmp(packet: &str) -> crate::error::Result<XmlElement> {
    parse_document(packet)
}

pub fn serialize_packet(document: &XmlElement) -> String {
    format!(
        "{XPACKET_HEADER}{}{XPACKET_FOOTER}",
        serialize_document(document)
    )
}

pub fn new_document() -> XmlElement {
    let description = XmlElement::qualified(RDF_NAMESPACE, "Description", "rdf")
        .with_attribute("rdf:about", "")
        .with_attribute("xmlns:rdf", RDF_NAMESPACE)
        .with_attribute("xmlns:dc", DC_NAMESPACE)
        .with_attribute("xmlns:photoshop", PHOTOSHOP_NAMESPACE)
        .with_attribute("xmlns:xmp", XMP_NAMESPACE)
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
    for property in FIELD_PROPERTIES {
        let texts = property_texts(document, property.spec);
        assign_field(&mut fields, property.field, texts);
    }
    PhotoMetadata {
        fields,
        rating: rating_of(document),
        label: label_of(document),
        tagged: tagged_of(document),
    }
}

pub fn merge_metadata(document: &mut XmlElement, metadata: &PhotoMetadata) {
    remove_known_properties(document);
    for property in FIELD_PROPERTIES {
        let texts = field_texts(&metadata.fields, property.field);
        if !texts.is_empty() {
            append_property(document, property.spec, texts);
        }
    }
    let rating = metadata.rating.0;
    if rating > 0 {
        append_property(document, RATING_PROPERTY, vec![rating.to_string()]);
    }
    if let Some(label) = metadata.label {
        append_property(
            document,
            LABEL_PROPERTY,
            vec![color_label_name(label).to_owned()],
        );
    }
    if metadata.tagged {
        append_property(document, TAGGED_PROPERTY, vec!["True".to_owned()]);
    }
}

fn field_texts(fields: &MetadataFields, field: FieldName) -> Vec<String> {
    match fields::value(fields, field) {
        Some(FieldValue::Text(text)) => vec![text],
        Some(FieldValue::Number(number)) => vec![number.to_string()],
        Some(FieldValue::List(items)) => items,
        None => Vec::new(),
    }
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

fn rating_of(document: &XmlElement) -> Rating {
    property_texts(document, RATING_PROPERTY)
        .first()
        .and_then(|text| text.trim().parse::<u8>().ok())
        .filter(|rating| *rating <= 5)
        .map(Rating)
        .unwrap_or_default()
}

fn label_of(document: &XmlElement) -> Option<ColorLabel> {
    property_texts(document, LABEL_PROPERTY)
        .first()
        .and_then(|text| color_label_of(text.trim()))
}

fn tagged_of(document: &XmlElement) -> bool {
    property_texts(document, TAGGED_PROPERTY)
        .first()
        .map(|text| matches!(text.trim().to_lowercase().as_str(), "true" | "yes" | "1"))
        .unwrap_or(false)
}

fn append_property(document: &mut XmlElement, spec: PropertySpec, texts: Vec<String>) {
    let element = property_element(spec, &texts);
    let rdf = ensure_rdf_container(document);
    let target_index = description_index_for(rdf, spec.namespace);
    if let XmlContent::Element(target) = &mut rdf.content[target_index] {
        ensure_namespace(target, spec.namespace, spec.prefix);
        target.content.push(XmlContent::Element(element));
    }
}

fn property_element(spec: PropertySpec, texts: &[String]) -> XmlElement {
    let element = XmlElement::qualified(spec.namespace, spec.local, spec.prefix);
    match spec.container {
        Container::Simple => {
            let text = texts.first().cloned().unwrap_or_default();
            element.with_text(&text)
        }
        Container::Bag => element.with_child(rdf_container_element("Bag", texts, None)),
        Container::Seq => element.with_child(rdf_container_element("Seq", texts, None)),
        Container::Alt => {
            element.with_child(rdf_container_element("Alt", texts, Some("x-default")))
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
    if document.namespace == RDF_NAMESPACE && document.local == "RDF" {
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
    matches!(item, XmlContent::Element(element)
        if element.namespace == RDF_NAMESPACE && element.local == "RDF")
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
    matches!(item, XmlContent::Element(element)
        if element.namespace == RDF_NAMESPACE && element.local == "Description")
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

fn ensure_namespace(description: &mut XmlElement, namespace: &str, prefix: &str) {
    if description_declares(description, namespace) {
        return;
    }
    description.attributes.push(XmlAttribute {
        name: format!("xmlns:{prefix}"),
        namespace: String::new(),
        local: format!("xmlns:{prefix}"),
        value: namespace.to_owned(),
    });
}

fn remove_known_properties(document: &mut XmlElement) {
    for property in FIELD_PROPERTIES {
        remove_property(document, property.spec);
    }
    remove_property(document, RATING_PROPERTY);
    remove_property(document, LABEL_PROPERTY);
    remove_property(document, TAGGED_PROPERTY);
}

fn remove_property(element: &mut XmlElement, spec: PropertySpec) {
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
        || attribute.name == canonical_name
}

fn property_texts(document: &XmlElement, spec: PropertySpec) -> Vec<String> {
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

fn element_value_texts(element: &XmlElement) -> Vec<String> {
    let container = element.child_elements().find(|child| {
        child.namespace == RDF_NAMESPACE && matches!(child.local.as_str(), "Bag" | "Seq" | "Alt")
    });
    let Some(container) = container else {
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
            .filter(|item| item.attribute("xml:lang") == Some("x-default"))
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

fn color_label_name(label: ColorLabel) -> &'static str {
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
            },
            rating: Rating(4),
            label: Some(ColorLabel::Green),
            tagged: true,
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
            rating: Rating(0),
            label: None,
            tagged: false,
        };
        merge_metadata(&mut document, &second);
        let read_back = read_metadata(&document);
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
        assert_eq!(read_back.fields.headline, None);
        assert!(read_back.fields.keywords.is_empty());
        assert_eq!(read_back.rating, Rating(0));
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
}
