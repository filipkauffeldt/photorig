use std::collections::BTreeMap;

use crate::crop::CAMERA_RAW_NAMESPACE;
use crate::xml::{XmlAttribute, XmlContent, XmlElement};
use crate::xmp::{
    DC_NAMESPACE, EXIF_NAMESPACE, IPTC_CORE_NAMESPACE, IPTC_EXT_NAMESPACE, PHOTOMECHANIC_NAMESPACE,
    PHOTOSHOP_NAMESPACE, RDF_NAMESPACE, TIFF_NAMESPACE, XMP_NAMESPACE, XMP_RIGHTS_NAMESPACE,
    is_description,
};

const USUAL_PREFIXES: [(&str, &str); 11] = [
    ("rdf", RDF_NAMESPACE),
    ("dc", DC_NAMESPACE),
    ("photoshop", PHOTOSHOP_NAMESPACE),
    ("xmp", XMP_NAMESPACE),
    ("xmpRights", XMP_RIGHTS_NAMESPACE),
    ("Iptc4xmpCore", IPTC_CORE_NAMESPACE),
    ("Iptc4xmpExt", IPTC_EXT_NAMESPACE),
    ("photomechanic", PHOTOMECHANIC_NAMESPACE),
    ("tiff", TIFF_NAMESPACE),
    ("exif", EXIF_NAMESPACE),
    ("crs", CAMERA_RAW_NAMESPACE),
];

// A document may bind another prefix to a namespace we write (`xap` for XMP), or our prefix to
// another namespace. A declaration goes on the description only where it cannot rebind anything.
pub(crate) fn declare_namespaces_of(
    element: &mut XmlElement,
    description: &mut XmlElement,
    enclosing_attributes: &[XmlAttribute],
) {
    for (prefix, namespace) in prefixes_to_declare_around(element) {
        let declaration = declaration_of(&prefix, &namespace);
        let bound_namespace = description
            .attributes
            .iter()
            .chain(enclosing_attributes)
            .find(|attribute| attribute.name == declaration.name)
            .map(|attribute| attribute.value.clone());
        match bound_namespace {
            Some(bound) if bound == namespace => {}
            None if !prefix.is_empty() => description.attributes.push(declaration),
            _ => element.attributes.push(declaration),
        }
    }
}

// PhotoRig used to write its usual prefix, undeclared, into a document that bound another prefix
// to that namespace, and then appended one more value on every later save.
pub(crate) fn repair_undeclared_prefixes(element: &mut XmlElement) {
    let mut repaired_children = Vec::new();
    for child in element.child_elements_mut() {
        if declare_usual_prefix(child) {
            repaired_children.push((child.namespace.clone(), child.local.clone()));
        }
        repair_undeclared_prefixes(child);
    }
    // Only a description's children are properties; repeated `rdf:li` items are all values.
    if is_description(element) {
        for (namespace, local) in repaired_children {
            keep_only_last_child(element, &namespace, &local);
        }
    }
}

// Element names only: an attribute that was built rather than parsed, such as `xml:lang`, has its
// prefix for a namespace.
fn prefixes_to_declare_around(element: &XmlElement) -> BTreeMap<String, String> {
    let mut prefixes: BTreeMap<String, String> = element
        .child_elements()
        .flat_map(prefixes_to_declare_around)
        .collect();
    if !element.namespace.is_empty() {
        prefixes.insert(
            prefix_of(&element.name).to_owned(),
            element.namespace.clone(),
        );
    }
    prefixes.retain(|prefix, namespace| {
        element
            .attribute(&declaration_of(prefix, namespace).name)
            .is_none()
    });
    prefixes
}

fn declare_usual_prefix(element: &mut XmlElement) -> bool {
    if !element.namespace.is_empty() {
        return false;
    }
    let prefix = prefix_of(&element.name);
    let Some(&(prefix, namespace)) = USUAL_PREFIXES.iter().find(|(usual, _)| *usual == prefix)
    else {
        return false;
    };
    element.namespace = namespace.to_owned();
    element.attributes.push(declaration_of(prefix, namespace));
    true
}

fn keep_only_last_child(description: &mut XmlElement, namespace: &str, local: &str) {
    let is_same_property = |item: &XmlContent| {
        matches!(item, XmlContent::Element(child)
            if child.namespace == namespace && child.local == local)
    };
    let Some(newest) = description.content.iter().rposition(is_same_property) else {
        return;
    };
    let newest_and_what_follows = description.content.split_off(newest);
    description.content.retain(|item| !is_same_property(item));
    description.content.extend(newest_and_what_follows);
}

fn declaration_of(prefix: &str, namespace: &str) -> XmlAttribute {
    let name = match prefix {
        "" => "xmlns".to_owned(),
        _ => format!("xmlns:{prefix}"),
    };
    XmlAttribute {
        local: name.clone(),
        name,
        namespace: String::new(),
        value: namespace.to_owned(),
    }
}

fn prefix_of(name: &str) -> &str {
    name.split_once(':').map_or("", |(prefix, _)| prefix)
}

#[cfg(test)]
mod tests {
    use photorig_core::{ColorLabel, MetadataFields, Orientation, Rating};

    use crate::xml::{XmlElement, parse_document, serialize_document};
    use crate::xmp::{PhotoMetadata, merge_metadata, parse_xmp, read_metadata};

    const DC: &str = "http://purl.org/dc/elements/1.1/";
    const XMP: &str = "http://ns.adobe.com/xap/1.0/";
    const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
    const EVERY_WRITTEN_NAMESPACE: [&str; 8] = [
        DC,
        XMP,
        "http://ns.adobe.com/photoshop/1.0/",
        "http://ns.adobe.com/xap/1.0/rights/",
        "http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/",
        "http://iptc.org/std/Iptc4xmpExt/2008-02-29/",
        "http://ns.camerabits.com/photomechanic/1.0/",
        "http://ns.adobe.com/tiff/1.0/",
    ];

    fn packet(description_attributes: &str, properties: &str) -> String {
        format!(
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"{RDF}\"><rdf:Description rdf:about=\"\" {description_attributes}>{properties}</rdf:Description></rdf:RDF></x:xmpmeta>"
        )
    }

    fn metadata_in_every_namespace() -> PhotoMetadata {
        PhotoMetadata {
            fields: MetadataFields {
                keywords: vec!["football".to_owned()],
                description: Some("The winner".to_owned()),
                city: Some("Barcelona".to_owned()),
                copyright_notice: Some("© Ada Lind".to_owned()),
                usage_terms: Some("Editorial use".to_owned()),
                sublocation: Some("Camp Nou".to_owned()),
                event: Some("Matchday 8".to_owned()),
                creator_email: Some("ada@example.com".to_owned()),
                ..MetadataFields::default()
            },
            rating: rated(4),
            label: Some(ColorLabel::Green),
            tagged: true,
            orientation: Some(Orientation::Rotate90),
            ..PhotoMetadata::default()
        }
    }

    fn rated(stars: i8) -> Rating {
        Rating::try_from(stars).unwrap()
    }

    fn saved(packet: &str, edit: impl FnOnce(&mut PhotoMetadata)) -> String {
        let mut document = parse_xmp(packet).unwrap();
        let mut metadata = read_metadata(&document);
        edit(&mut metadata);
        merge_metadata(&mut document, &metadata);
        serialize_document(&document)
    }

    fn reread(packet: &str) -> PhotoMetadata {
        read_metadata(&parse_xmp(packet).unwrap())
    }

    // `parse_document` leaves a name whose prefix nothing declares without a namespace.
    fn assert_every_prefix_is_declared(packet: &str) {
        assert_declared(&parse_document(packet).unwrap());
    }

    fn assert_declared(element: &XmlElement) {
        assert!(
            !element.namespace.is_empty(),
            "{} is undeclared",
            element.name
        );
        for child in element.child_elements() {
            assert_declared(child);
        }
    }

    fn times_written(packet: &str, local: &str) -> usize {
        count_named(&parse_document(packet).unwrap(), local)
    }

    fn count_named(element: &XmlElement, local: &str) -> usize {
        let attributes = element.attributes.iter().filter(|each| each.local == local);
        let children = element
            .child_elements()
            .map(|child| count_named(child, local));
        usize::from(element.local == local) + attributes.count() + children.sum::<usize>()
    }

    #[test]
    fn replaces_a_rating_and_label_written_under_another_prefix() {
        let cases = [
            packet(
                &format!("xmlns:xap=\"{XMP}\""),
                "<xap:Rating>2</xap:Rating><xap:Label>Red</xap:Label>",
            ),
            packet(
                &format!("xmlns:xap=\"{XMP}\" xap:Rating=\"2\" xap:Label=\"Red\""),
                "",
            ),
            packet(
                &format!("xmlns=\"{XMP}\""),
                "<Rating>2</Rating><Label>Red</Label>",
            ),
        ];
        for original in cases {
            let written = saved(&original, |metadata| {
                metadata.set_rating(rated(4));
                metadata.set_label(Some(ColorLabel::Green));
            });

            assert_every_prefix_is_declared(&written);
            assert_eq!(reread(&written).rating, rated(4), "{written}");
            assert_eq!(reread(&written).label, Some(ColorLabel::Green));
            assert_eq!(times_written(&written, "Rating"), 1, "{written}");
            assert_eq!(times_written(&written, "Label"), 1, "{written}");
        }
    }

    #[test]
    fn writes_readable_properties_when_every_namespace_has_another_prefix() {
        let declarations: String = EVERY_WRITTEN_NAMESPACE
            .iter()
            .enumerate()
            .map(|(index, namespace)| format!("xmlns:other{index}=\"{namespace}\" "))
            .collect();

        let written = saved(&packet(&declarations, ""), |metadata| {
            *metadata = metadata_in_every_namespace();
        });

        assert_every_prefix_is_declared(&written);
        let read_back = reread(&written);
        let expected = metadata_in_every_namespace();
        assert_eq!(read_back.fields, expected.fields, "{written}");
        assert_eq!(read_back.rating, expected.rating);
        assert_eq!(read_back.label, expected.label);
        assert_eq!(read_back.tagged, expected.tagged);
        assert_eq!(read_back.orientation, expected.orientation);
    }

    #[test]
    fn declares_a_prefix_that_only_an_inner_element_declared() {
        let original = packet(
            &format!("xmlns:xap=\"{XMP}\""),
            &format!("<xmp:CreatorTool xmlns:xmp=\"{XMP}\">Camera</xmp:CreatorTool>"),
        );

        let written = saved(&original, |metadata| metadata.set_rating(rated(4)));

        assert_every_prefix_is_declared(&written);
        assert_eq!(reread(&written).rating, rated(4), "{written}");
    }

    #[test]
    fn leaves_a_property_alone_that_binds_our_prefix_to_another_namespace() {
        let cases = [
            packet("xmlns:xmp=\"urn:other\"", "<xmp:Rating>9</xmp:Rating>"),
            packet("xmlns:xmp=\"urn:other\" xmp:Rating=\"9\"", ""),
        ];
        for original in cases {
            assert_eq!(reread(&original).raw_rating, None);

            let written = saved(&original, |metadata| metadata.set_rating(rated(4)));

            assert_every_prefix_is_declared(&written);
            assert_eq!(reread(&written).rating, rated(4), "{written}");
            assert_eq!(times_written(&written, "Rating"), 2, "{written}");
        }
    }

    #[test]
    fn declares_the_rdf_prefix_when_the_document_uses_another_one() {
        let original =
            format!("<r:RDF xmlns:r=\"{RDF}\"><r:Description xmlns:dc=\"{DC}\"/></r:RDF>");

        let written = saved(&original, |metadata| {
            metadata.fields.keywords = vec!["football".to_owned()];
        });

        assert_every_prefix_is_declared(&written);
        assert_eq!(reread(&written).fields.keywords, ["football"], "{written}");
    }

    #[test]
    fn reads_the_newest_value_of_a_property_written_without_its_declaration() {
        let broken = packet(
            &format!("xmlns:xap=\"{XMP}\""),
            "<xmp:Rating>3</xmp:Rating><xmp:Label>Red</xmp:Label><xmp:Rating>5</xmp:Rating><xmp:Label>Red</xmp:Label>",
        );

        assert_eq!(reread(&broken).rating, rated(5));
        assert_eq!(reread(&broken).label, Some(ColorLabel::Red));

        let written = saved(&broken, |metadata| metadata.tagged = true);

        assert_every_prefix_is_declared(&written);
        assert_eq!(reread(&written).rating, rated(5), "{written}");
        assert_eq!(times_written(&written, "Rating"), 1, "{written}");
        assert_eq!(times_written(&written, "Label"), 1, "{written}");
    }

    #[test]
    fn keeps_every_item_of_a_list_written_without_its_rdf_declaration() {
        let broken = format!(
            "<r:RDF xmlns:r=\"{RDF}\"><r:Description xmlns:dc=\"{DC}\"><dc:subject><rdf:Bag><rdf:li>goal</rdf:li><rdf:li>derby</rdf:li></rdf:Bag></dc:subject></r:Description></r:RDF>"
        );

        assert_eq!(reread(&broken).fields.keywords, ["goal", "derby"]);
    }
}
