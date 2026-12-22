use super::canon_cr3::{SyntheticCr3, with_xmp_box};
use super::formats::camera_tags;
use super::fujifilm::{raf_with_maker_note_rating, raf_with_xmp_segment};
use super::*;

#[test]
fn reads_three_stars_from_wherever_each_container_keeps_them() {
    let packet = camera_xmp_packet("element:3");
    let cr3 = SyntheticCr3::default().build();
    for (name, file_bytes, expected) in [
        (
            "the XMP tag of a TIFF-based raw",
            tiff_raw_holding(TagValue::Undefined(packet.clone().into_bytes())),
            Some(Rating::new(3).unwrap()),
        ),
        (
            "an XMP tag that points past the end",
            tiff_raw_holding(TagValue::Stored {
                value_type: UNDEFINED_VALUE,
                count: 64,
                offset: u32::MAX,
            }),
            None,
        ),
        (
            "the XMP box of a CR3",
            with_xmp_box(cr3.clone(), &packet),
            Some(Rating::new(3).unwrap()),
        ),
        ("a CR3 without that box", cr3, None),
        (
            "the XMP segment in the JPEG of a RAF",
            raf_with_xmp_segment(&packet),
            Some(Rating::new(3).unwrap()),
        ),
        (
            "the Fujifilm maker note of an older RAF",
            raf_with_maker_note_rating(3),
            Some(Rating::new(3).unwrap()),
        ),
        ("an unrated older RAF", raf_with_maker_note_rating(0), None),
    ] {
        let info = RawInfo::from_bytes(&file_bytes).unwrap();

        assert_eq!(info.in_camera_rating, expected, "{name}");
    }
}

#[test]
fn tells_no_stars_from_no_rating_and_from_a_file_it_cannot_read() {
    let jpeg = |payload: &[u8]| with_app1_segment(&solid_jpeg(64, 48), payload);
    let xmp_jpeg = |rating: &str| {
        let packet = camera_xmp_packet(rating);
        jpeg(
            &[
                b"http://ns.adobe.com/xap/1.0/\0".as_slice(),
                packet.as_bytes(),
            ]
            .concat(),
        )
    };
    for (name, file_bytes, expected) in [
        (
            "a rated JPEG",
            xmp_jpeg("element:4"),
            Some(CameraRating::Marked(Rating::new(4).unwrap())),
        ),
        (
            "an unrated JPEG",
            xmp_jpeg("element:0"),
            Some(CameraRating::Unrated),
        ),
        (
            "a rejected JPEG",
            xmp_jpeg("attribute:-1"),
            Some(CameraRating::Marked(Rating::REJECTED)),
        ),
        (
            "a JPEG with a junk rating",
            xmp_jpeg("element:five"),
            Some(CameraRating::NotStated),
        ),
        (
            "a JPEG whose packet names no rating",
            xmp_jpeg(""),
            Some(CameraRating::Unrated),
        ),
        (
            "a JPEG whose packet is cut short",
            jpeg(b"http://ns.adobe.com/xap/1.0/\0<x:xmpmeta><rdf:RDF>"),
            Some(CameraRating::NotStated),
        ),
        (
            "a bare JPEG",
            solid_jpeg(64, 48),
            Some(CameraRating::NotStated),
        ),
        (
            "an unrated older RAF",
            raf_with_maker_note_rating(0),
            Some(CameraRating::Unrated),
        ),
        ("a cut off header", b"II*\0\x08\0\0\0".to_vec(), None),
        ("something else", b"not a photo".to_vec(), None),
    ] {
        let rating = read_camera_rating(&mut Cursor::new(&file_bytes)).ok();

        assert_eq!(rating, expected, "{name}");
    }
}

fn tiff_raw_holding(xmp_packet: TagValue) -> Vec<u8> {
    let mut writer = TiffWriter::new(Little);
    let mut main_tags = camera_tags("SONY", "ILCE-7M4");
    main_tags.push((tag::XMP_PACKET, xmp_packet));
    let main_ifd = writer.append_ifd(main_tags, 0);
    writer.finish(main_ifd)
}

const UNDEFINED_VALUE: u16 = 7;

fn camera_xmp_packet(rating_property: &str) -> String {
    format!(
        concat!(
            r#"<?xpacket begin="" id="W5M0MpCehiHzreSzNTczkc9d"?>"#,
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">"#,
            r#"<rdf:Description rdf:about="" xmlns:xmp="http://ns.adobe.com/xap/1.0/" {attribute}>"#,
            r#"<xmp:CreatorTool>NIKON Z 6 Ver.03.40</xmp:CreatorTool>{element}</rdf:Description>"#,
            r#"<rdf:Description rdf:about="" xmlns:crd="http://ns.adobe.com/camera-raw-defaults/1.0/">"#,
            r#"<crd:Exposure2012>0.00</crd:Exposure2012></rdf:Description></rdf:RDF></x:xmpmeta>"#,
        ),
        attribute = rating_property
            .strip_prefix("attribute:")
            .map(|value| format!(r#"xmp:Rating="{value}""#))
            .unwrap_or_default(),
        element = rating_property
            .strip_prefix("element:")
            .map(|value| format!("<xmp:Rating>{value}</xmp:Rating> "))
            .unwrap_or_default(),
    )
}

fn in_camera_rating_of(packet: Option<String>, outer_byte_order: ByteOrder) -> Option<Rating> {
    let file_bytes = SyntheticNef {
        outer_byte_order,
        xmp_packet: packet,
        ..Default::default()
    }
    .build();
    RawInfo::from_bytes(&file_bytes).unwrap().in_camera_rating
}

#[test]
fn reads_the_rating_the_camera_wrote_into_the_embedded_xmp_packet() {
    for byte_order in [Little, Big] {
        for stars in 1..=5u8 {
            let as_element = camera_xmp_packet(&format!("element:{stars}"));
            let as_attribute = camera_xmp_packet(&format!("attribute:{stars}"));

            assert_eq!(
                in_camera_rating_of(Some(as_element), byte_order),
                Some(Rating::new(stars).unwrap())
            );
            assert_eq!(
                in_camera_rating_of(Some(as_attribute), byte_order),
                Some(Rating::new(stars).unwrap())
            );
        }
    }
}

#[test]
fn the_zero_every_nikon_writes_by_default_is_no_rating() {
    let packet = camera_xmp_packet("element:0");

    assert_eq!(in_camera_rating_of(Some(packet), Little), None);
}

#[test]
fn out_of_range_ratings_are_no_rating() {
    for text in ["-2", "6", "99", "five", ""] {
        let packet = camera_xmp_packet(&format!("element:{text}"));

        assert_eq!(in_camera_rating_of(Some(packet), Little), None, "{text:?}");
    }
}

#[test]
fn a_camera_rating_of_minus_one_is_a_rejection() {
    let packet = camera_xmp_packet("element:-1");

    assert_eq!(
        in_camera_rating_of(Some(packet), Little),
        Some(Rating::REJECTED)
    );
}

#[test]
fn a_packet_without_a_rating_or_a_file_without_a_packet_has_no_rating() {
    assert_eq!(
        in_camera_rating_of(Some(camera_xmp_packet("")), Little),
        None
    );
    assert_eq!(in_camera_rating_of(None, Little), None);
}

#[test]
fn the_in_camera_rating_lands_on_the_record_and_no_rating_leaves_it_alone() {
    let rated = RawInfo {
        in_camera_rating: Some(Rating::new(4).unwrap()),
        ..RawInfo::default()
    };
    let mut record = ImageRecord {
        id: ImageId(1),
        path: PathBuf::from("DSC_0001.NEF"),
        companion: None,
        voice_memo: None,
        source: None,
        capture_time: None,
        camera: CameraInfo::default(),
        orientation: Orientation::Normal,
        file_size: 5,
        tagged: false,
        rating: Rating::default(),
        label: None,
        shooting: Default::default(),
    };

    RawInfo::default().apply_to(&mut record);
    assert_eq!(record.rating, Rating::default());
    rated.apply_to(&mut record);
    assert_eq!(record.rating, Rating::new(4).unwrap());
}
