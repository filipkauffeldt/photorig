use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use photorig_core::{ColorLabel, MetadataFields, Rating};
use photorig_meta::{PhotoMetadata, read_photo_metadata, write_photo_metadata};

fn exiftool_is_installed() -> bool {
    Command::new("exiftool")
        .arg("-ver")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

fn sample_nef_directory() -> Option<PathBuf> {
    std::env::var_os("PHOTORIG_SAMPLES").map(PathBuf::from)
}

fn first_sample_nef(directory: &Path) -> Option<PathBuf> {
    let sample = std::fs::read_dir(directory)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("nef"))
        })?;
    Some(sample)
}

fn exiftool_value(file: &Path, tag: &str) -> Option<String> {
    let output = Command::new("exiftool")
        .args(["-s3", "-charset", "UTF8", "-sep", ", "])
        .arg(tag)
        .arg(file)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if value.is_empty() { None } else { Some(value) }
}

fn sample_metadata() -> PhotoMetadata {
    PhotoMetadata {
        fields: MetadataFields {
            headline: Some("FCB 2-1 Sevilla".to_owned()),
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
            date_created: None,
            sublocation: Some("Spotify Camp Nou".to_owned()),
            city: Some("Göteborg".to_owned()),
            province_state: Some("Catalonia".to_owned()),
            country: Some("Spain".to_owned()),
            country_code: Some("ES".to_owned()),
            category: Some("SPO".to_owned()),
            supplemental_categories: vec!["soccer".to_owned()],
            urgency: Some(3),
            event: Some("La Liga".to_owned()),
            persons_shown: vec!["Lewandowski".to_owned()],
            usage_terms: Some("Editorial use only".to_owned()),
            web_statement: Some("https://example.com/rights".to_owned()),
            digital_source_type: Some(
                "http://cv.iptc.org/newscodes/digitalsourcetype/digitalCapture".to_owned(),
            ),
            creator_address: Some("Example Street 1".to_owned()),
            creator_city: Some("Exampleton".to_owned()),
            creator_region: Some("Example County".to_owned()),
            creator_postal_code: Some("123 45".to_owned()),
            creator_country: Some("Sweden".to_owned()),
            creator_email: Some("desk@example.com".to_owned()),
            creator_phone: Some("+46 70 000 00 00".to_owned()),
            creator_website: Some("https://example.com".to_owned()),
            alt_text: Some("A goalkeeper dives".to_owned()),
            extended_description: Some("A goalkeeper dives to the left".to_owned()),
        },
        rating: Rating::new(4).unwrap(),
        label: Some(ColorLabel::Green),
        tagged: true,
        orientation: None,
        unshown_contact_info: None,
        crop: Default::default(),
        raw_rating: None,
        raw_label: None,
    }
}

fn assert_exiftool_reads_the_xmp(sidecar: &Path) {
    let fields = &sample_metadata().fields;
    let expected = [
        ("-XMP-photoshop:Headline", fields.headline.clone()),
        ("-XMP-dc:Description", fields.description.clone()),
        (
            "-XMP-photoshop:CaptionWriter",
            fields.description_writer.clone(),
        ),
        ("-XMP-dc:Title", fields.title.clone()),
        ("-XMP-dc:Creator", fields.creator.clone()),
        (
            "-XMP-photoshop:AuthorsPosition",
            fields.creator_job_title.clone(),
        ),
        ("-XMP-photoshop:Credit", fields.credit_line.clone()),
        ("-XMP-photoshop:Source", fields.source.clone()),
        ("-XMP-dc:Rights", fields.copyright_notice.clone()),
        ("-XMP-photoshop:Instructions", fields.instructions.clone()),
        (
            "-XMP-photoshop:TransmissionReference",
            fields.job_id.clone(),
        ),
        ("-XMP-iptcCore:Location", fields.sublocation.clone()),
        ("-XMP-photoshop:City", fields.city.clone()),
        ("-XMP-photoshop:State", fields.province_state.clone()),
        ("-XMP-photoshop:Country", fields.country.clone()),
        ("-XMP-iptcCore:CountryCode", fields.country_code.clone()),
        ("-XMP-photoshop:Category", fields.category.clone()),
        (
            "-XMP-photoshop:Urgency",
            fields.urgency.map(|urgency| urgency.to_string()),
        ),
        ("-XMP-iptcExt:Event", fields.event.clone()),
        ("-XMP-xmpRights:UsageTerms", fields.usage_terms.clone()),
        ("-XMP-xmpRights:WebStatement", fields.web_statement.clone()),
        (
            "-XMP-iptcExt:DigitalSourceType#",
            fields.digital_source_type.clone(),
        ),
        (
            "-XMP-iptcCore:CreatorAddress",
            fields.creator_address.clone(),
        ),
        ("-XMP-iptcCore:CreatorCity", fields.creator_city.clone()),
        ("-XMP-iptcCore:CreatorRegion", fields.creator_region.clone()),
        (
            "-XMP-iptcCore:CreatorPostalCode",
            fields.creator_postal_code.clone(),
        ),
        (
            "-XMP-iptcCore:CreatorCountry",
            fields.creator_country.clone(),
        ),
        (
            "-XMP-iptcCore:CreatorWorkEmail",
            fields.creator_email.clone(),
        ),
        (
            "-XMP-iptcCore:CreatorWorkTelephone",
            fields.creator_phone.clone(),
        ),
        (
            "-XMP-iptcCore:CreatorWorkURL",
            fields.creator_website.clone(),
        ),
        (
            "-XMP-iptcCore:AltTextAccessibility",
            fields.alt_text.clone(),
        ),
        (
            "-XMP-iptcCore:ExtDescrAccessibility",
            fields.extended_description.clone(),
        ),
        ("-XMP-dc:Subject", Some(fields.keywords.join(", "))),
        (
            "-XMP-photoshop:SupplementalCategories",
            Some(fields.supplemental_categories.join(", ")),
        ),
        (
            "-XMP-iptcExt:PersonInImage",
            Some(fields.persons_shown.join(", ")),
        ),
    ];
    for (tag, wanted) in expected {
        let Some(wanted) = wanted else {
            continue;
        };
        let found = exiftool_value(sidecar, tag).unwrap_or_default();
        assert_eq!(found, wanted, "{tag}");
    }
    assert_eq!(
        exiftool_value(sidecar, "-XMP-xmp:Rating").unwrap_or_default(),
        "4"
    );
    assert_eq!(
        exiftool_value(sidecar, "-XMP-xmp:Label").unwrap_or_default(),
        "Green"
    );
    assert!(
        exiftool_value(sidecar, "-XMP-photomech:Tagged")
            .unwrap_or_default()
            .to_lowercase()
            .contains("true")
    );
}

#[test]
fn exiftool_reads_a_sidecar_we_wrote() {
    if !exiftool_is_installed() {
        eprintln!("exiftool is not installed; skipping");
        return;
    }
    let Some(samples) = sample_nef_directory().and_then(|directory| first_sample_nef(&directory))
    else {
        eprintln!("no sample NEFs; skipping");
        return;
    };
    let directory = tempfile::tempdir().unwrap();
    let raw_path = directory.path().join("oracle.NEF");
    std::fs::copy(&samples, &raw_path).unwrap();
    write_photo_metadata(&raw_path, &sample_metadata()).unwrap();
    let sidecar = directory.path().join("oracle.xmp");
    assert_exiftool_reads_the_xmp(&sidecar);
}

#[test]
fn exiftool_reads_xmp_and_iim_we_embedded_in_a_jpeg() {
    if !exiftool_is_installed() {
        eprintln!("exiftool is not installed; skipping");
        return;
    }
    let Some(samples) = sample_nef_directory().and_then(|directory| first_sample_nef(&directory))
    else {
        eprintln!("no sample NEFs; skipping");
        return;
    };
    let extracted = Command::new("exiftool")
        .args(["-b", "-JpgFromRaw"])
        .arg(&samples)
        .output()
        .unwrap();
    assert!(
        extracted.status.success() && !extracted.stdout.is_empty(),
        "exiftool could not extract a JPEG from {}",
        samples.display()
    );
    let directory = tempfile::tempdir().unwrap();
    let jpeg_path = directory.path().join("oracle.jpg");
    std::fs::write(&jpeg_path, &extracted.stdout).unwrap();

    write_photo_metadata(&jpeg_path, &sample_metadata()).unwrap();
    assert_eq!(
        exiftool_value(&jpeg_path, "-FileType").unwrap_or_default(),
        "JPEG"
    );
    assert_exiftool_reads_the_xmp(&jpeg_path);
    assert_eq!(
        exiftool_value(&jpeg_path, "-IPTC:City").unwrap_or_default(),
        "Göteborg"
    );
    assert_eq!(
        exiftool_value(&jpeg_path, "-IPTC:Headline").unwrap_or_default(),
        "FCB 2–1 Sevilla"
    );
    assert_eq!(
        exiftool_value(&jpeg_path, "-IPTC:CodedCharacterSet").unwrap_or_default(),
        "UTF8"
    );
    let keywords = exiftool_value(&jpeg_path, "-IPTC:Keywords").unwrap_or_default();
    assert!(
        keywords.contains("football") && keywords.contains("la liga"),
        "{keywords}"
    );

    let read_back = read_photo_metadata(&jpeg_path).unwrap();
    assert_eq!(read_back.fields, sample_metadata().fields);
}
