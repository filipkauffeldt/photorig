use std::fs;
use std::path::{Path, PathBuf};

use photorig_core::{ColorLabel, Orientation, Rating};

use super::*;
use crate::capture_time::Endian;
use crate::capture_time::{
    redo_capture_time_shift, shift_capture_time, undo_capture_time_shift, xmp_capture_time,
};
use crate::crop::Crop;
use crate::dng::tests::{dng, dng_beside, iim_block, packet, short, tiff_holding};
use crate::dng::{IPTC_TAG, ORIENTATION_TAG, XMP_TAG, writable_first_directory};
use crate::photo::{read_photo_metadata, write_metadata_change, write_photo_metadata};
use crate::xmp::RDF_NAMESPACE;

fn without_iim(xmp: &str) -> Vec<u8> {
    tiff_holding(Endian::Little, &[(XMP_TAG, 1, xmp.as_bytes().to_vec())])
}

fn edit(path: &Path, change_it: impl FnOnce(&mut PhotoMetadata)) -> Result<()> {
    let before = read_photo_metadata(path)?;
    let mut after = before.clone();
    change_it(&mut after);
    write_metadata_change(path, &MetadataChange::between(&before, &after))
}

fn sidecar_of_the_dng(folder: &Path) -> PathBuf {
    folder.join("L1000093.xmp")
}

#[test]
fn a_save_goes_into_the_dng_and_the_sidecar_gives_up_only_what_was_written() {
    let inside = packet("<xmp:Rating>1</xmp:Rating>");
    let beside = packet(
        "<xmp:Rating>2</xmp:Rating><photoshop:Headline>Beside</photoshop:Headline><crs:Exposure2012>+0.35</crs:Exposure2012>",
    );
    // (what lies beside the DNG, whether the sidecar still states a rating afterwards)
    let cases = [
        ("no sidecar", None, false, None),
        ("its own sidecar", Some(&beside), false, Some(false)),
        (
            "a sidecar another raw shares",
            Some(&beside),
            true,
            Some(true),
        ),
    ];
    for (name, sidecar, is_shared, still_rated) in cases {
        let (folder, path) = dng_beside(&without_iim(&inside), sidecar.map(String::as_str));
        if is_shared {
            fs::write(folder.path().join("L1000093.CR2"), b"the original").unwrap();
        }

        edit(&path, |metadata| {
            metadata.set_rating(Rating::new(5).unwrap())
        })
        .unwrap();

        assert_eq!(
            read_photo_metadata(&path).unwrap().rating,
            Rating::new(5).unwrap(),
            "{name}"
        );
        let inside_now = read_dng_blocks(&path).unwrap().xmp_document().unwrap();
        assert_eq!(
            read_metadata(&inside_now).rating,
            Rating::new(5).unwrap(),
            "{name}"
        );
        let beside_now = fs::read_to_string(sidecar_of_the_dng(folder.path())).ok();
        let rated = beside_now.as_deref().map(|text| text.contains("Rating"));
        assert_eq!(rated, still_rated, "{name}");
        if let Some(text) = beside_now {
            assert!(
                text.contains("Exposure2012") && text.contains("Beside"),
                "{name}"
            );
            assert_eq!(is_shared, text.contains(">5</xmp:Rating>"), "{name}");
        }
    }
}

fn contact_details(members: &str) -> String {
    packet(&format!(
        r#"<Iptc4xmpCore:CreatorContactInfo xmlns:Iptc4xmpCore="http://iptc.org/std/Iptc4xmpCore/1.0/xmlns/" rdf:parseType="Resource">{members}</Iptc4xmpCore:CreatorContactInfo>"#
    ))
}

#[test]
fn contact_details_inside_and_beside_a_dng_are_read_and_saved_member_by_member() {
    let inside = contact_details(
        "<Iptc4xmpCore:CiAdrCity>Inside</Iptc4xmpCore:CiAdrCity><Iptc4xmpCore:CiEmailWork>inside@example.com</Iptc4xmpCore:CiEmailWork><Iptc4xmpCore:CiTelPager>inside pager</Iptc4xmpCore:CiTelPager>",
    );
    let beside = contact_details(
        "<Iptc4xmpCore:CiAdrCity>Beside</Iptc4xmpCore:CiAdrCity><Iptc4xmpCore:CiTelPager>beside pager</Iptc4xmpCore:CiTelPager>",
    );
    let (folder, path) = dng_beside(&without_iim(&inside), Some(&beside));
    let read = || read_photo_metadata(&path).unwrap();
    let sidecar = || fs::read_to_string(sidecar_of_the_dng(folder.path())).unwrap();
    let inside_now = || {
        let document = read_dng_blocks(&path).unwrap().xmp_document().unwrap();
        read_metadata(&document)
    };
    assert_eq!(read().fields.creator_city.as_deref(), Some("Beside"));
    assert_eq!(
        read().fields.creator_email.as_deref(),
        Some("inside@example.com")
    );
    assert!(
        read()
            .unshown_contact_info
            .unwrap()
            .contains("beside pager")
    );

    edit(&path, |metadata| {
        metadata.fields.creator_city = Some("Written".into())
    })
    .unwrap();

    assert_eq!(read().fields.creator_city.as_deref(), Some("Written"));
    assert_eq!(inside_now().fields.creator_city.as_deref(), Some("Written"));
    assert!(
        inside_now()
            .unshown_contact_info
            .unwrap()
            .contains("inside pager")
    );
    assert!(!sidecar().contains("CiAdrCity") && sidecar().contains("beside pager"));

    edit(&path, |metadata| metadata.unshown_contact_info = None).unwrap();

    assert_eq!(read().unshown_contact_info, None);
    assert_eq!(read().fields.creator_city.as_deref(), Some("Written"));
    assert!(!sidecar().contains("pager"));
}

#[test]
fn no_crop_is_written_into_a_dng_or_the_sidecar_beside_it() {
    let beside = packet("<crs:HasCrop>False</crs:HasCrop>");
    for sidecar in [None, Some(beside.as_str())] {
        let file = without_iim(&packet(""));
        let (folder, path) = dng_beside(&file, sidecar);
        let cropped = |metadata: &mut PhotoMetadata| {
            metadata.crop = Some(Crop {
                left: 0.1,
                top: 0.2,
                right: 0.9,
                bottom: 0.8,
                angle_degrees: 1.0,
            });
        };
        let sidecar_now = || fs::read_to_string(sidecar_of_the_dng(folder.path())).ok();

        edit(&path, cropped).unwrap();
        let mut whole = read_photo_metadata(&path).unwrap();
        cropped(&mut whole);
        write_photo_metadata(&path, &whole).unwrap();

        assert_eq!(fs::read(&path).unwrap(), file, "{sidecar:?}");
        assert_eq!(sidecar_now().as_deref(), sidecar);

        edit(&path, |metadata| {
            cropped(metadata);
            metadata.tagged = true;
        })
        .unwrap();

        assert!(read_photo_metadata(&path).unwrap().tagged, "{sidecar:?}");
        assert_eq!(read_photo_metadata(&path).unwrap().crop, None);
        assert_eq!(sidecar_now().as_deref(), sidecar);
    }
}

#[test]
fn keeps_what_it_does_not_know_in_the_packet() {
    let unknown = r#"<crs:ToneCurve><rdf:Seq><rdf:li>0, 0</rdf:li><rdf:li>255, 255</rdf:li></rdf:Seq></crs:ToneCurve><own:Note xmlns:own="urn:own" own:lines="one&#xA;two" own:quoted="&quot;x&quot;">  spaced &amp; kept  </own:Note>"#;
    let (_folder, path) = dng_beside(&without_iim(&packet(unknown)), None);
    let held = read_dng_blocks(&path).unwrap().xmp_document().unwrap();

    edit(&path, |metadata| metadata.tagged = true).unwrap();
    edit(&path, |metadata| metadata.tagged = false).unwrap();

    let properties = |document: &XmlElement| {
        let rdf = document.find(RDF_NAMESPACE, "RDF").unwrap();
        let description = rdf.find(RDF_NAMESPACE, "Description").unwrap();
        description.content.clone()
    };
    let kept = read_dng_blocks(&path).unwrap().xmp_document().unwrap();
    assert_eq!(properties(&kept), properties(&held));
    let packet = read_dng_blocks(&path).unwrap().xmp_packet.unwrap();
    assert!(String::from_utf8(packet).unwrap().contains("one&#xA;two"));
}

#[test]
fn writes_the_iptc_block_too_but_only_where_there_is_one() {
    let inside = packet("<photoshop:Headline>Old</photoshop:Headline>");
    for (name, file, has_iim) in [
        (
            "with a block",
            dng(Endian::Big, &inside, &iim_block()),
            true,
        ),
        ("without one", without_iim(&inside), false),
    ] {
        let (_folder, path) = dng_beside(&file, None);

        edit(&path, |metadata| {
            metadata.fields.headline = Some("Nytt mål".into())
        })
        .unwrap();
        edit(&path, |metadata| metadata.fields.city = None).unwrap();

        let blocks = read_dng_blocks(&path).unwrap();
        let iim = blocks.iim_fields().unwrap_or_default();
        assert_eq!(blocks.iim_block.is_some(), has_iim, "{name}");
        assert_eq!(
            iim.headline.as_deref(),
            has_iim.then_some("Nytt mål"),
            "{name}"
        );
        assert_eq!(
            read_photo_metadata(&path).unwrap().fields.city,
            None,
            "{name}"
        );
        let written = fs::read(&path).unwrap();
        let mut reader = std::io::Cursor::new(&written);
        let directory = writable_first_directory(&mut reader).unwrap();
        assert_eq!(directory.entry(IPTC_TAG).is_some(), has_iim, "{name}");
        // The removed city does not travel on in the file.
        assert!(
            !written.windows(8).any(|window| window == b"IIM city"),
            "{name}"
        );
    }
}

// No 1:90 dataset says which character set the city is in.
fn latin1_iim_block() -> Vec<u8> {
    b"\x1c\x02\x5a\x00\x05Malm\xf6".to_vec()
}

#[test]
fn a_dng_whose_iptc_declares_no_charset_is_saved_the_way_a_jpeg_is() {
    let file = dng(Endian::Little, &packet(""), &latin1_iim_block());
    let (_folder, path) = dng_beside(&file, None);
    let held = read_dng_blocks(&path).unwrap().iim_block;

    edit(&path, |metadata| {
        metadata.set_rating(Rating::new(4).unwrap());
        metadata.set_label(Some(ColorLabel::Green));
    })
    .unwrap();

    assert_eq!(read_dng_blocks(&path).unwrap().iim_block, held);

    edit(&path, |metadata| {
        metadata.fields.headline = Some("Nytt mål".into())
    })
    .unwrap();

    let iim = read_dng_blocks(&path).unwrap().iim_fields().unwrap();
    assert_eq!(iim.city.as_deref(), Some("Malm\u{f6}"));
    assert_eq!(iim.headline.as_deref(), Some("Nytt mål"));
}

#[test]
fn damaged_iptc_stops_only_the_edits_that_would_rewrite_it() {
    let file = dng(Endian::Little, &packet(""), b"not IIM");
    let (_folder, path) = dng_beside(&file, None);

    edit(&path, |metadata| {
        metadata.set_rating(Rating::new(4).unwrap())
    })
    .unwrap();
    let rated = fs::read(&path).unwrap();
    let refused = edit(&path, |metadata| {
        metadata.fields.headline = Some("New".into())
    });

    assert!(
        matches!(refused, Err(MetaError::IimCorrupt(_))),
        "{refused:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), rated);
}

#[test]
fn turning_a_dng_sets_its_orientation_tag_and_turning_it_back_restores_it() {
    let file = tiff_holding(Endian::Big, &[(ORIENTATION_TAG, 3, short(Endian::Big, 6))]);
    let (_folder, path) = dng_beside(&file, None);
    let shot = read_photo_metadata(&path).unwrap();
    assert_eq!(shot.orientation, Some(Orientation::Rotate90));
    let turned = PhotoMetadata {
        orientation: Some(Orientation::Rotate180),
        ..shot.clone()
    };

    for (before, after, tag) in [(&shot, &turned, 3), (&turned, &shot, 6)] {
        write_metadata_change(&path, &MetadataChange::between(before, after)).unwrap();

        assert_eq!(read_dng_blocks(&path).unwrap().orientation, Some(tag));
        assert_eq!(
            read_photo_metadata(&path).unwrap().orientation,
            after.orientation
        );
    }
}

#[test]
fn the_first_directory_states_the_orientation_over_the_xmp_inside_and_a_sidecar_over_both() {
    let stated = |orientation: u16| {
        packet(&format!(
            r#"<tiff:Orientation xmlns:tiff="http://ns.adobe.com/tiff/1.0/">{orientation}</tiff:Orientation>"#
        ))
    };
    let directory = [
        (ORIENTATION_TAG, 3, short(Endian::Little, 6)),
        (XMP_TAG, 1, stated(1).into_bytes()),
    ];
    let both = tiff_holding(Endian::Little, &directory);
    let beside = stated(3);
    let cases = [
        ("both inside", &both, None, Orientation::Rotate90),
        (
            "with a sidecar",
            &both,
            Some(beside.as_str()),
            Orientation::Rotate180,
        ),
        (
            "only the XMP",
            &without_iim(&stated(8)),
            None,
            Orientation::Rotate270,
        ),
    ];

    for (name, file, sidecar, shown) in cases {
        let (_folder, path) = dng_beside(file, sidecar);

        let read = read_photo_metadata(&path).unwrap();

        assert_eq!(read.orientation, Some(shown), "{name}");
    }
}

#[test]
fn a_cleared_or_rejected_rating_is_stated_in_the_dng() {
    for (name, rating) in [
        ("cleared", Rating::default()),
        ("rejected", Rating::REJECTED),
    ] {
        let (_folder, path) = dng_beside(&without_iim(&packet("")), None);
        assert!(!dng_states_a_rating(&path), "{name}");

        edit(&path, |metadata| {
            metadata.set_rating(Rating::new(3).unwrap())
        })
        .unwrap();
        edit(&path, |metadata| metadata.set_rating(rating)).unwrap();

        assert!(dng_states_a_rating(&path), "{name}");
        assert_eq!(read_photo_metadata(&path).unwrap().rating, rating, "{name}");
    }
}

#[test]
fn a_value_the_dng_already_holds_writes_nothing() {
    let file = without_iim(&packet("<xmp:Rating>3</xmp:Rating>"));
    let (_folder, path) = dng_beside(&file, None);

    write_metadata_change(&path, &MetadataChange::of_rating(Rating::new(3).unwrap())).unwrap();
    write_photo_metadata(&path, &read_photo_metadata(&path).unwrap()).unwrap();

    assert_eq!(fs::read(&path).unwrap(), file);
}

#[test]
fn a_damaged_sidecar_stops_the_save_before_the_dng_changes() {
    let file = without_iim(&packet(""));
    let (_folder, path) = dng_beside(&file, Some("<x:xmpmeta"));

    let saved = write_metadata_change(&path, &MetadataChange::of_rating(Rating::new(3).unwrap()));

    assert!(saved.is_err());
    assert_eq!(fs::read(&path).unwrap(), file);
}

// A folder that takes no new files stops the sidecar's replacement, but not writing in the DNG.
#[cfg(unix)]
#[test]
fn a_save_fails_when_the_sidecar_cannot_give_up_its_value() {
    use std::os::unix::fs::PermissionsExt;
    let beside = packet("<xmp:Rating>1</xmp:Rating>");
    let (folder, path) = dng_beside(&without_iim(&packet("")), Some(&beside));
    let set_mode = |mode| fs::set_permissions(folder.path(), fs::Permissions::from_mode(mode));
    set_mode(0o555).unwrap();
    let is_enforced = fs::write(folder.path().join("probe"), b"").is_err();

    let saved = write_metadata_change(&path, &MetadataChange::of_rating(Rating::new(3).unwrap()));

    set_mode(0o755).unwrap();
    if is_enforced {
        assert!(saved.is_err());
        assert_eq!(
            read_photo_metadata(&path).unwrap().rating,
            Rating::new(1).unwrap()
        );
    }
}

#[test]
fn a_copy_of_a_card_dng_holds_the_metadata_and_its_sidecar_gives_it_up() {
    let card = without_iim(&packet("<photoshop:Headline>Shot</photoshop:Headline>"));
    let card_sidecar = packet("<xmp:Rating>2</xmp:Rating><xmp:Label>Red</xmp:Label>");

    let copy = dng_copy_with_metadata(&card, Some(card_sidecar.as_bytes()), |mut shown| {
        assert_eq!(shown.rating, Rating::new(2).unwrap());
        shown.fields.city = Some("Lund".into());
        shown.set_rating(Rating::new(4).unwrap());
        shown
    })
    .unwrap();

    let (folder, path) = dng_beside(&copy.file.unwrap(), None);
    let stripped = copy.card_sidecar.unwrap();
    fs::write(sidecar_of_the_dng(folder.path()), &stripped).unwrap();
    let read = read_photo_metadata(&path).unwrap();
    assert_eq!(read.fields.headline.as_deref(), Some("Shot"));
    assert_eq!(read.fields.city.as_deref(), Some("Lund"));
    assert_eq!(read.rating, Rating::new(4).unwrap());
    let stripped = String::from_utf8(stripped).unwrap();
    assert!(stripped.contains("Red") && !stripped.contains("Rating"));
    assert_eq!(
        dng_copy_with_metadata(b"not a raw", None, |shown| shown).unwrap(),
        DngCopy::default()
    );
}

#[test]
fn a_capture_time_shift_moves_the_dates_into_the_dng_and_undoes_from_both() {
    let inside = packet("<photoshop:DateCreated>2021-05-01T10:00:00</photoshop:DateCreated>");
    let beside = packet("<xmp:CreateDate>2021-05-01T12:00:00</xmp:CreateDate>");
    for sidecar in [None, Some(&beside)] {
        let (folder, path) = dng_beside(&without_iim(&inside), sidecar.map(String::as_str));
        let shown_before = xmp_capture_time(&path).unwrap();
        let modified = fs::metadata(&path).unwrap().modified().unwrap();

        let mut shift = shift_capture_time(&path, shown_before, 3600)
            .unwrap()
            .unwrap();
        shift
            .rate_the_new_sidecar(&path, Rating::new(3).unwrap())
            .unwrap();

        assert_eq!(xmp_capture_time(&path).unwrap(), shift.after);
        assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
        assert_eq!(
            sidecar_of_the_dng(folder.path()).exists(),
            sidecar.is_some()
        );

        undo_capture_time_shift(&path, &shift).unwrap();

        assert_eq!(xmp_capture_time(&path).unwrap(), shown_before);
        let inside_now = read_dng_blocks(&path).unwrap().xmp_document().unwrap();
        assert_eq!(
            read_metadata(&inside_now).fields.date_created.as_deref(),
            Some("2021-05-01T10:00:00")
        );

        redo_capture_time_shift(&path, &shift).unwrap();

        assert_eq!(xmp_capture_time(&path).unwrap(), shift.after);
        assert_eq!(
            sidecar_of_the_dng(folder.path()).exists(),
            sidecar.is_some()
        );
    }
}
