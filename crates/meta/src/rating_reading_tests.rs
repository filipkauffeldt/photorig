use std::fs;
use std::path::{Path, PathBuf};

use photorig_core::Rating;

use crate::jpeg::tests_support::sample_jpeg_with_xmp_packet;
use crate::photo::{read_photo_metadata, write_photo_metadata};

const NEF_BYTES_WITH_EMBEDDED_RATING: &[u8] =
    b"II*\0 <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><xmp:Rating>5</xmp:Rating></x:xmpmeta>";

fn packet_with_description(description_body: &str) -> String {
    format!(
        r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:xmp="http://ns.adobe.com/xap/1.0/" xmlns:MicrosoftPhoto="http://ns.microsoft.com/photo/1.0/" xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/">
 <rdf:RDF>
  <rdf:Description rdf:about="" {description_body}
 </rdf:RDF>
</x:xmpmeta>"#
    )
}

fn element_rating(text: &str) -> String {
    packet_with_description(&format!(
        "><xmp:Rating>{text}</xmp:Rating></rdf:Description>"
    ))
}

fn attribute_rating(text: &str) -> String {
    packet_with_description(&format!("xmp:Rating=\"{text}\"/>"))
}

fn raw_photo_with_sidecar(folder: &Path, sidecar_packet: Option<&str>) -> PathBuf {
    let raw = folder.join("ND5_0829.NEF");
    fs::write(&raw, NEF_BYTES_WITH_EMBEDDED_RATING).unwrap();
    if let Some(packet) = sidecar_packet {
        fs::write(folder.join("ND5_0829.xmp"), packet).unwrap();
    }
    raw
}

fn rating_of_sidecar(packet: &str) -> (Rating, Option<i32>) {
    let folder = tempfile::tempdir().unwrap();
    let raw = raw_photo_with_sidecar(folder.path(), Some(packet));
    let metadata = read_photo_metadata(&raw).unwrap();
    (metadata.rating, metadata.raw_rating)
}

#[test]
fn a_raw_file_without_a_sidecar_has_no_rating() {
    let folder = tempfile::tempdir().unwrap();
    let raw = raw_photo_with_sidecar(folder.path(), None);

    let metadata = read_photo_metadata(&raw).unwrap();

    assert_eq!(metadata.rating, Rating::default());
    assert_eq!(metadata.raw_rating, None);
}

#[test]
fn a_rating_inside_the_raw_file_is_ignored_and_only_the_sidecar_counts() {
    let folder = tempfile::tempdir().unwrap();
    let raw = raw_photo_with_sidecar(folder.path(), None);

    assert_eq!(read_photo_metadata(&raw).unwrap().rating, Rating::default());
}

#[test]
fn a_sidecar_without_a_rating_reads_as_no_rating() {
    let packet = packet_with_description("/>");

    assert_eq!(rating_of_sidecar(&packet), (Rating::default(), None));
}

#[test]
fn the_sidecar_wins_over_a_rating_embedded_in_the_raw_file() {
    assert_eq!(
        rating_of_sidecar(&element_rating("2")),
        (Rating::new(2).unwrap(), None)
    );
}

#[test]
fn reads_xmp_rating_written_as_an_element_or_as_an_attribute() {
    for stars in 0..=5u8 {
        let as_element = rating_of_sidecar(&element_rating(&stars.to_string()));
        let as_attribute = rating_of_sidecar(&attribute_rating(&stars.to_string()));

        assert_eq!(
            as_element,
            (Rating::new(stars).unwrap(), None),
            "element {stars}"
        );
        assert_eq!(
            as_attribute,
            (Rating::new(stars).unwrap(), None),
            "attribute {stars}"
        );
    }
}

#[test]
fn surrounding_whitespace_in_the_rating_is_ignored() {
    assert_eq!(
        rating_of_sidecar(&element_rating(" 3\n")),
        (Rating::new(3).unwrap(), None)
    );
}

#[test]
fn an_out_of_range_rating_reads_as_no_stars_never_five() {
    assert_eq!(
        rating_of_sidecar(&element_rating("-2")),
        (Rating::default(), Some(-2))
    );
    assert_eq!(
        rating_of_sidecar(&element_rating("6")),
        (Rating::default(), Some(6))
    );
    assert_eq!(
        rating_of_sidecar(&element_rating("99")),
        (Rating::default(), Some(99))
    );
    assert_eq!(
        rating_of_sidecar(&element_rating("five")),
        (Rating::default(), None)
    );
    assert_eq!(
        rating_of_sidecar(&element_rating("")),
        (Rating::default(), None)
    );
}

#[test]
fn ratings_in_other_namespaces_are_not_the_xmp_rating() {
    let packet = packet_with_description(
        "MicrosoftPhoto:Rating=\"99\" photomechanic:Rating=\"5\" photomechanic:RatingEval=\"5\"/>",
    );

    assert_eq!(rating_of_sidecar(&packet), (Rating::default(), None));
}

#[test]
fn a_jpeg_reads_the_rating_embedded_in_its_xmp_and_none_when_it_has_none() {
    let folder = tempfile::tempdir().unwrap();
    for (name, packet, expected) in [
        ("rated.jpg", element_rating("4"), Rating::new(4).unwrap()),
        (
            "unrated.jpg",
            packet_with_description("/>"),
            Rating::default(),
        ),
    ] {
        let path = folder.path().join(name);
        fs::write(&path, sample_jpeg_with_xmp_packet(packet.as_bytes())).unwrap();

        assert_eq!(
            read_photo_metadata(&path).unwrap().rating,
            expected,
            "{name}"
        );
    }
}

#[test]
fn a_rejection_written_by_hand_as_lightroom_does_survives_a_later_save() {
    let folder = tempfile::tempdir().unwrap();
    for (form, packet) in [
        ("element", element_rating("-1")),
        ("attribute", attribute_rating("-1")),
    ] {
        let raw = raw_photo_with_sidecar(folder.path(), Some(&packet));
        let jpeg = folder.path().join("rejected.jpg");
        fs::write(&jpeg, sample_jpeg_with_xmp_packet(packet.as_bytes())).unwrap();

        for photo in [raw, jpeg] {
            let mut metadata = read_photo_metadata(&photo).unwrap();
            assert_eq!(metadata.rating, Rating::REJECTED, "{form}");
            metadata.fields.city = Some("Stockholm".to_owned());
            write_photo_metadata(&photo, &metadata).unwrap();

            let saved = read_photo_metadata(&photo).unwrap();
            assert_eq!(saved.rating, Rating::REJECTED, "{form}");
        }
    }
}

#[test]
fn rejecting_writes_minus_one_to_a_sidecar_and_into_a_jpeg() {
    let folder = tempfile::tempdir().unwrap();
    let raw = raw_photo_with_sidecar(folder.path(), None);
    let jpeg = folder.path().join("plain.jpg");
    fs::write(
        &jpeg,
        sample_jpeg_with_xmp_packet(element_rating("3").as_bytes()),
    )
    .unwrap();

    for photo in [&raw, &jpeg] {
        let mut metadata = read_photo_metadata(photo).unwrap();
        metadata.set_rating(Rating::REJECTED);
        write_photo_metadata(photo, &metadata).unwrap();
    }

    for written in [folder.path().join("ND5_0829.xmp"), jpeg] {
        let bytes = fs::read(&written).unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains(">-1</xmp:Rating>"), "{}", written.display());
    }
}
