use std::path::Path;

use photorig_meta::{
    FieldName, FieldValue, PhotoMetadata, fields, photomechanic_template_from_packet,
    photomechanic_template_packet, read_photo_metadata, write_photo_metadata,
};

const AGENCY_FIELDS: [(FieldName, &str); 13] = [
    (FieldName::UsageTerms, "Editorial use only"),
    (FieldName::WebStatement, "https://example.com/rights"),
    (
        FieldName::DigitalSourceType,
        "http://example.com/a-term-nobody-lists",
    ),
    (FieldName::CreatorAddress, "Example Street 1\nSecond floor"),
    (FieldName::CreatorCity, "Exampleton"),
    (FieldName::CreatorRegion, "Example County"),
    (FieldName::CreatorPostalCode, "123 45"),
    (FieldName::CreatorCountry, "Sweden"),
    (FieldName::CreatorEmail, "desk@example.com"),
    (FieldName::CreatorPhone, "+46 70 000 00 00"),
    (FieldName::CreatorWebsite, "https://example.com"),
    (FieldName::AltText, "A goalkeeper dives"),
    (
        FieldName::ExtendedDescription,
        "A goalkeeper dives to the left",
    ),
];

const UNKNOWN_DATA: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:other="http://example.com/other/"><rdf:Description rdf:about="" xmlns:xmpRights="http://ns.adobe.com/xap/1.0/rights/" xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/"><xmpRights:UsageTerms><rdf:Alt><rdf:li xml:lang="x-default">Old terms</rdf:li><rdf:li xml:lang="sv-SE">Villkor</rdf:li></rdf:Alt></xmpRights:UsageTerms><Iptc4xmpCore:AltTextAccessibility><rdf:Alt><rdf:li xml:lang="x-default">Old</rdf:li><rdf:li xml:lang="sv-SE">Alttext</rdf:li></rdf:Alt></Iptc4xmpCore:AltTextAccessibility><Iptc4xmpCore:ExtDescrAccessibility><rdf:Alt><rdf:li xml:lang="x-default">Old</rdf:li><rdf:li xml:lang="sv-SE">Beskrivning</rdf:li></rdf:Alt></Iptc4xmpCore:ExtDescrAccessibility><Iptc4xmpCore:CreatorContactInfo rdf:parseType="Resource"><other:Desk>Night desk</other:Desk></Iptc4xmpCore:CreatorContactInfo></rdf:Description></rdf:RDF></x:xmpmeta>"#;

fn jpeg_holding(packet: &str) -> Vec<u8> {
    let payload = [b"http://ns.adobe.com/xap/1.0/\0", packet.as_bytes()].concat();
    let length = u16::try_from(payload.len() + 2).unwrap().to_be_bytes();
    [
        &[0xff, 0xd8, 0xff, 0xe1],
        &length[..],
        &payload,
        &[0xff, 0xd9],
    ]
    .concat()
}

fn filled(mut metadata: PhotoMetadata) -> PhotoMetadata {
    for (field, text) in AGENCY_FIELDS {
        fields::set(
            &mut metadata.fields,
            field,
            Some(FieldValue::Text(text.into())),
        );
    }
    metadata
}

#[test]
fn agency_fields_are_written_and_read_back_beside_the_data_already_there() {
    let folder = tempfile::tempdir().unwrap();
    let photo_and_packet_file = [("a.jpg", "a.jpg"), ("b.NEF", "b.xmp")];

    for (photo, packet_file) in photo_and_packet_file {
        let existing = match photo.ends_with("jpg") {
            true => jpeg_holding(UNKNOWN_DATA),
            false => UNKNOWN_DATA.as_bytes().to_vec(),
        };
        std::fs::write(folder.path().join(packet_file), existing).unwrap();
        let photo = folder.path().join(photo);
        let metadata = filled(read_photo_metadata(&photo).unwrap());

        write_photo_metadata(&photo, &metadata).unwrap();

        assert_eq!(read_photo_metadata(&photo).unwrap(), metadata, "{photo:?}");
        let written = std::fs::read(folder.path().join(packet_file)).unwrap();
        let written = String::from_utf8_lossy(&written);
        for kept in ["Villkor", "Alttext", "Beskrivning", "Night desk"] {
            assert_eq!(written.matches(kept).count(), 1, "{kept}: {written}");
        }
        assert!(written.contains("xmlns:other=\"http://example.com/other/\""));
    }
}

fn contact_packet(structure: &str) -> String {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/">{structure}</rdf:Description></rdf:RDF></x:xmpmeta>"#
    )
}

fn read_text(path: &Path, field: FieldName) -> Option<String> {
    let metadata = read_photo_metadata(path).unwrap();
    fields::value(&metadata.fields, field).map(|value| value.as_text())
}

#[test]
fn contact_info_is_read_edited_and_removed_in_each_of_its_spellings() {
    let spellings = [
        r#"<Iptc4xmpCore:CreatorContactInfo Iptc4xmpCore:CiAdrCity="Exampleton" Iptc4xmpCore:CiFuture="kept"/>"#,
        r#"<Iptc4xmpCore:CreatorContactInfo><rdf:Description Iptc4xmpCore:CiAdrCity="Exampleton"><Iptc4xmpCore:CiFuture>kept</Iptc4xmpCore:CiFuture></rdf:Description></Iptc4xmpCore:CreatorContactInfo>"#,
        r#"<Iptc4xmpCore:CreatorContactInfo rdf:parseType="Resource"><Iptc4xmpCore:CiAdrCity>Exampleton</Iptc4xmpCore:CiAdrCity><Iptc4xmpCore:CiFuture>kept</Iptc4xmpCore:CiFuture></Iptc4xmpCore:CreatorContactInfo>"#,
    ];
    let folder = tempfile::tempdir().unwrap();
    let raw = folder.path().join("a.NEF");
    let sidecar = folder.path().join("a.xmp");

    for spelling in spellings {
        std::fs::write(&sidecar, contact_packet(spelling)).unwrap();
        let mut metadata = read_photo_metadata(&raw).unwrap();
        assert_eq!(metadata.fields.creator_city.as_deref(), Some("Exampleton"));

        metadata.fields.creator_email = Some("desk@example.com".into());
        write_photo_metadata(&raw, &metadata).unwrap();

        let written = std::fs::read_to_string(&sidecar).unwrap();
        assert_eq!(
            written.matches("<Iptc4xmpCore:CreatorContactInfo").count(),
            1
        );
        assert_eq!(written.matches("kept").count(), 1, "{written}");
        assert_eq!(
            read_text(&raw, FieldName::CreatorCity).as_deref(),
            Some("Exampleton")
        );
        assert_eq!(
            read_text(&raw, FieldName::CreatorEmail).as_deref(),
            Some("desk@example.com")
        );

        let mut metadata = read_photo_metadata(&raw).unwrap();
        metadata.fields.creator_city = None;
        metadata.fields.creator_email = None;
        metadata.unshown_contact_info = None;
        write_photo_metadata(&raw, &metadata).unwrap();
        let emptied = std::fs::read_to_string(&sidecar).unwrap();
        assert!(!emptied.contains("CreatorContactInfo"), "{emptied}");
    }
}

#[test]
fn a_photo_mechanic_templates_contact_info_arrives_whole_and_survives_saving() {
    let packet = contact_packet(
        r#"<Iptc4xmpCore:CreatorContactInfo Iptc4xmpCore:CiEmailWork="desk@example.com" Iptc4xmpCore:CiFuture="kept"/>"#,
    );
    let template =
        photomechanic_template_from_packet(&packet, photorig_meta::FieldMode::Replace).unwrap();

    let saved = photomechanic_template_packet(&template, Some(&packet)).unwrap();

    assert_eq!(template.entries.len(), 1);
    assert!(template.preserved_xmp.as_deref().unwrap().contains("kept"));
    assert_eq!(
        photomechanic_template_from_packet(&saved, photorig_meta::FieldMode::Replace).unwrap(),
        template
    );
    let old_toml = format!(
        "preserved_xmp = '''{}'''",
        &packet[packet.find("<Iptc4xmpCore:Creator").unwrap()
            ..packet.find("</rdf:Description>").unwrap()]
    )
    .replace(
        "<Iptc4xmpCore:CreatorContactInfo ",
        r#"<Iptc4xmpCore:CreatorContactInfo xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" "#,
    );
    let loaded = photorig_meta::MetadataTemplate::from_toml(&old_toml).unwrap();
    assert_eq!(loaded.entries, template.entries);
    assert_eq!(loaded.preserved_xmp, template.preserved_xmp);
}
