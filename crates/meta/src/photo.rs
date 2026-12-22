use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};

use photorig_core::MetadataFields;

use crate::atomic_replace::{replace_file_with, replace_file_with_bytes};
use crate::change::MetadataChange;
use crate::crop::write_crop;
use crate::dng::{DngBlocks, read_dng_blocks};
use crate::error::{MetaError, Result};
use crate::fields::{self, FieldName};
use crate::iim::{decode_iim, encode_iim, encode_iim_merged, iptc_resources, split_date_created};
use crate::jpeg::{JpegMetadataEmbed, JpegSegments, embed_metadata, read_jpeg_metadata_segments};
use crate::paths::{
    MetadataTarget, existing_sidecar_of, is_dng_path, is_jpeg_path, is_xmp_path, metadata_target,
    sidecar_path_for,
};
use crate::xml::XmlElement;
use crate::xmp::{
    PhotoMetadata, merge_metadata, new_document, overlay_sidecar, parse_xmp, read_metadata,
    serialize_packet,
};

const JPEG_READ_BUFFER_BYTES: usize = 64 * 1024;

pub fn read_photo_metadata(path: &Path) -> Result<PhotoMetadata> {
    if is_jpeg_path(path) {
        return read_jpeg_metadata(path);
    }
    if is_xmp_path(path) {
        return read_xmp_file_metadata(path);
    }
    if is_dng_path(path) {
        return read_dng_metadata(path, &sidecar_path_for(path));
    }
    match existing_sidecar_of(path) {
        Some(sidecar) => read_xmp_file_metadata(&sidecar),
        None => Ok(PhotoMetadata::default()),
    }
}

pub fn write_photo_metadata(path: &Path, metadata: &PhotoMetadata) -> Result<()> {
    match metadata_target(path) {
        MetadataTarget::Embedded if is_jpeg_path(path) => write_jpeg_metadata(path, metadata),
        MetadataTarget::Embedded => write_xmp_file_metadata(path, metadata),
        MetadataTarget::Sidecar(sidecar) => write_xmp_file_metadata(&sidecar, metadata),
    }
}

/// Applies one edit to what the file holds now, leaving everything the edit did not touch.
pub fn write_metadata_change(path: &Path, change: &MetadataChange) -> Result<()> {
    if change.is_empty() {
        return Ok(());
    }
    match metadata_target(path) {
        MetadataTarget::Embedded if is_jpeg_path(path) => change_jpeg_metadata(path, change),
        MetadataTarget::Embedded => change_xmp_file_metadata(path, change),
        MetadataTarget::Sidecar(sidecar) => change_xmp_file_metadata(&sidecar, change),
    }
}

pub fn sidecar_of(path: &Path) -> PathBuf {
    sidecar_path_for(path)
}

fn read_dng_metadata(dng: &Path, sidecar: &Path) -> Result<PhotoMetadata> {
    let mut metadata = metadata_inside(&read_dng_blocks(dng)?);
    overlay_sidecar(&mut metadata, &read_xmp_file_document(sidecar)?);
    Ok(metadata)
}

fn metadata_inside(blocks: &DngBlocks) -> PhotoMetadata {
    let mut metadata = blocks
        .xmp_document()
        .map(|document| read_metadata(&document))
        .unwrap_or_default();
    if let Some(iim_fields) = blocks.iim_fields() {
        fill_fields_missing_in_xmp(&mut metadata.fields, &iim_fields);
    }
    if blocks.previews_are_already_cropped() {
        metadata.crop = None;
    }
    metadata
}

fn read_xmp_file_metadata(path: &Path) -> Result<PhotoMetadata> {
    let packet = fs::read_to_string(path)?;
    let document = parse_xmp(&packet)?;
    Ok(read_metadata(&document))
}

fn write_xmp_file_metadata(path: &Path, metadata: &PhotoMetadata) -> Result<()> {
    let mut merged = read_xmp_file_document(path)?;
    merge_metadata(&mut merged, metadata);
    replace_file_with_bytes(path, serialize_packet(&merged).as_bytes())
}

fn change_xmp_file_metadata(path: &Path, change: &MetadataChange) -> Result<()> {
    let mut document = read_xmp_file_document(path)?;
    merge_change(&mut document, change);
    replace_file_with_bytes(path, serialize_packet(&document).as_bytes())
}

fn read_xmp_file_document(path: &Path) -> Result<XmlElement> {
    match path.exists() {
        true => parse_xmp(&fs::read_to_string(path)?),
        false => Ok(new_document()),
    }
}

// A whole `PhotoMetadata` never writes a crop: a rendered copy, which has it cut into its pixels,
// is written from one.
fn merge_change(document: &mut XmlElement, change: &MetadataChange) {
    let mut changed = read_metadata(document);
    let crop_before = changed.crop;
    change.apply_to(&mut changed);
    merge_metadata(document, &changed);
    if changed.crop != crop_before {
        write_crop(document, changed.crop);
    }
}

fn read_jpeg_metadata(path: &Path) -> Result<PhotoMetadata> {
    let file = open_buffered(path).map_err(|_| MetaError::MetadataMissing {
        path: path.display().to_string(),
    })?;
    let segments = read_jpeg_metadata_segments(file)?;
    let mut metadata = match segments.xmp_packet() {
        Some(packet) => {
            let packet = String::from_utf8_lossy(packet).into_owned();
            read_metadata(&parse_xmp(&packet)?)
        }
        None => PhotoMetadata::default(),
    };
    let iim_blocks = concatenated_iim_blocks(&segments)?;
    if !iim_blocks.is_empty() {
        let iim_fields = decode_iim(&iim_blocks)?;
        fill_fields_missing_in_xmp(&mut metadata.fields, &iim_fields);
    }
    Ok(metadata)
}

fn open_buffered(path: &Path) -> std::io::Result<BufReader<fs::File>> {
    let file = fs::File::open(path)?;
    Ok(BufReader::with_capacity(JPEG_READ_BUFFER_BYTES, file))
}

fn fill_fields_missing_in_xmp(xmp_fields: &mut MetadataFields, iim_fields: &MetadataFields) {
    for field in FieldName::ALL {
        if fields::value(xmp_fields, field).is_some() {
            continue;
        }
        let value = fields::value(iim_fields, field);
        if value.is_some() {
            fields::set(xmp_fields, field, value);
        }
    }
}

fn write_jpeg_metadata(path: &Path, metadata: &PhotoMetadata) -> Result<()> {
    let existing_segments = read_existing_jpeg_segments(path)?;
    let mut document = existing_packet_document(&existing_segments);
    let existing_date = read_metadata(&document).fields.date_created;
    reject_a_new_unparseable_date(&metadata.fields, existing_date.as_deref())?;
    merge_metadata(&mut document, metadata);
    let existing_iim = concatenated_iim_blocks(&existing_segments)?;
    let embed = JpegMetadataEmbed {
        xmp_packet: serialize_packet(&document).into_bytes(),
        iim_block: encode_iim_merged(&metadata.fields, &existing_iim)?,
    };
    replace_jpeg_metadata(path, &embed)
}

fn change_jpeg_metadata(path: &Path, change: &MetadataChange) -> Result<()> {
    let existing_segments = read_existing_jpeg_segments(path)?;
    let mut document = match existing_segments.xmp_packet() {
        Some(packet) => parse_xmp(&String::from_utf8_lossy(packet))?,
        None => new_document(),
    };
    let existing_date = read_metadata(&document).fields.date_created;
    merge_change(&mut document, change);
    let changed_xmp = read_metadata(&document);
    reject_a_new_unparseable_date(&changed_xmp.fields, existing_date.as_deref())?;
    let existing_iim = concatenated_iim_blocks(&existing_segments)?;
    let embed = JpegMetadataEmbed {
        iim_block: changed_iim_block(change, &changed_xmp, existing_iim)?,
        xmp_packet: serialize_packet(&document).into_bytes(),
    };
    replace_jpeg_metadata(path, &embed)
}

fn changed_iim_block(
    change: &MetadataChange,
    changed_xmp: &PhotoMetadata,
    existing_iim: Vec<u8>,
) -> Result<Vec<u8>> {
    if existing_iim.is_empty() {
        return Ok(encode_iim(&changed_xmp.fields));
    }
    if !change.changes_fields() {
        return Ok(existing_iim);
    }
    let mut changed_iim = PhotoMetadata {
        fields: decode_iim(&existing_iim)?,
        ..PhotoMetadata::default()
    };
    change.apply_to(&mut changed_iim);
    encode_iim_merged(&changed_iim.fields, &existing_iim)
}

fn read_existing_jpeg_segments(path: &Path) -> Result<JpegSegments> {
    if !path.exists() {
        return Err(MetaError::MetadataMissing {
            path: path.display().to_string(),
        });
    }
    read_jpeg_metadata_segments(open_buffered(path)?)
}

fn replace_jpeg_metadata(path: &Path, embed: &JpegMetadataEmbed) -> Result<()> {
    replace_file_with(path, |part_file| {
        let source = open_buffered(path)?;
        embed_metadata(source, part_file, embed)?;
        Ok(())
    })
}

fn reject_a_new_unparseable_date(
    fields: &MetadataFields,
    existing_date: Option<&str>,
) -> Result<()> {
    let Some(date_created) = fields.date_created.as_deref() else {
        return Ok(());
    };
    if existing_date == Some(date_created) {
        return Ok(());
    }
    if split_date_created(date_created).is_ok() || is_partial_xmp_date(date_created) {
        return Ok(());
    }
    Err(MetaError::InvalidDateCreated {
        text: date_created.to_owned(),
    })
}

fn is_partial_xmp_date(text: &str) -> bool {
    const YEAR_LENGTH: usize = 4;
    const MONTH_LENGTH: usize = 2;
    let Some((year, rest)) = text.split_at_checked(YEAR_LENGTH) else {
        return false;
    };
    if !year.bytes().all(|byte| byte.is_ascii_digit()) {
        return false;
    }
    let Some(month) = rest.strip_prefix('-') else {
        return rest.is_empty();
    };
    month.len() == MONTH_LENGTH
        && month.bytes().all(|byte| byte.is_ascii_digit())
        && month
            .parse::<u8>()
            .is_ok_and(|month| (1..=12).contains(&month))
}

fn existing_packet_document(segments: &JpegSegments) -> XmlElement {
    let parseable_packet = segments
        .xmp_packet()
        .and_then(|packet| parse_xmp(&String::from_utf8_lossy(packet)).ok());
    parseable_packet.unwrap_or_else(new_document)
}

fn concatenated_iim_blocks(segments: &JpegSegments) -> Result<Vec<u8>> {
    let mut iim_blocks = Vec::new();
    for resource_data in iptc_resources(&segments.photoshop_resources()?) {
        iim_blocks.extend(resource_data.iter().copied());
    }
    Ok(iim_blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use photorig_core::{ColorLabel, Orientation, Rating};

    fn sample_metadata() -> PhotoMetadata {
        PhotoMetadata {
            fields: MetadataFields {
                headline: Some("FCB 2–1 Sevilla".to_owned()),
                description: Some("Lewandowski scores".to_owned()),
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
                event: Some("La Liga".to_owned()),
                persons_shown: vec!["Lewandowski".to_owned()],
                ..MetadataFields::default()
            },
            rating: Rating::new(4).unwrap(),
            label: Some(ColorLabel::Green),
            tagged: true,
            orientation: Some(Orientation::Rotate270),
            unshown_contact_info: None,
            crop: None,
            raw_rating: None,
            raw_label: None,
        }
    }

    fn copy_sample_nef(target: &Path) -> Option<()> {
        let sample_directory = std::env::var_os("PHOTORIG_SAMPLES")?;
        let sample = std::fs::read_dir(sample_directory)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("nef"))
            })?;
        let bytes = fs::read(sample).ok()?;
        fs::write(target, bytes).ok()
    }

    #[test]
    fn a_sidecar_for_a_raw_round_trips_and_merges_into_existing_properties() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        if copy_sample_nef(&raw_path).is_none() {
            eprintln!("no sample NEFs; skipping");
            return;
        }
        let sidecar = directory.path().join("sample.xmp");
        assert_eq!(sidecar_of(&raw_path), sidecar);

        assert_eq!(
            read_photo_metadata(&raw_path).unwrap(),
            PhotoMetadata::default()
        );

        write_photo_metadata(&raw_path, &sample_metadata()).unwrap();
        assert_eq!(read_photo_metadata(&raw_path).unwrap(), sample_metadata());

        fs::write(
            &sidecar,
            fs::read_to_string(&sidecar).unwrap().replace(
                "</x:xmpmeta>",
                "<crs:Exposure2012>+0.35</crs:Exposure2012></x:xmpmeta>",
            ),
        )
        .unwrap();
        write_photo_metadata(&raw_path, &PhotoMetadata::default()).unwrap();
        let packet = fs::read_to_string(&sidecar).unwrap();
        assert!(packet.contains("crs:Exposure2012"));
        assert_eq!(
            read_photo_metadata(&raw_path).unwrap(),
            PhotoMetadata::default()
        );
    }

    #[test]
    fn a_jpeg_round_trips_every_field_through_xmp_and_iim() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("sample.jpg");
        let sample_jpeg = crate::jpeg::tests_support::sample_jpeg_bytes();
        fs::write(&jpeg_path, sample_jpeg).unwrap();

        write_photo_metadata(&jpeg_path, &sample_metadata()).unwrap();
        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.fields, sample_metadata().fields);
        assert_eq!(read_back.rating, sample_metadata().rating);
        assert_eq!(read_back.label, sample_metadata().label);
        assert!(read_back.tagged);
    }

    #[test]
    fn an_iim_only_jpeg_reads_its_fields() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("iimonly.jpg");
        let sample_jpeg = crate::jpeg::tests_support::sample_jpeg_bytes();
        fs::write(&jpeg_path, sample_jpeg).unwrap();
        let mut metadata = PhotoMetadata::default();
        metadata.fields.city = Some("Malmö".to_owned());
        write_photo_metadata(&jpeg_path, &metadata).unwrap();
        let with_iim_only =
            crate::jpeg::tests_support::without_xmp_app1(&fs::read(&jpeg_path).unwrap());
        fs::write(&jpeg_path, with_iim_only).unwrap();
        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.fields.city.as_deref(), Some("Malmö"));
    }

    #[test]
    fn a_jpeg_with_a_corrupted_iptc_time_created_still_reads_its_date() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("corrupted-time.jpg");
        let mut iim = iim_dataset(2, 55, b"20261027");
        iim.extend_from_slice(&iim_dataset(2, 60, b"20150\x80+0100"));
        let mut jpeg = vec![0xff, 0xd8];
        crate::jpeg::tests_support::push_segment(
            &mut jpeg,
            0xed,
            &crate::jpeg::tests_support::build_app13(&[crate::iim::iim_resource(&iim)]),
        );
        crate::jpeg::tests_support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        fs::write(&jpeg_path, jpeg).unwrap();

        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.fields.date_created.as_deref(), Some("2026-10-27"));
    }

    #[test]
    fn a_deeply_nested_sidecar_is_an_error_instead_of_a_crash() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("nested.NEF");
        fs::write(&raw_path, b"not really a nef").unwrap();
        let levels = 50_000;
        let packet = format!("{}{}", "<a>".repeat(levels), "</a>".repeat(levels));
        fs::write(directory.path().join("nested.xmp"), packet).unwrap();
        assert!(matches!(
            read_photo_metadata(&raw_path).unwrap_err(),
            MetaError::XmpNestedTooDeeply { .. }
        ));
    }

    fn jpeg_with_latin1_iim() -> (tempfile::TempDir, std::path::PathBuf, Vec<u8>) {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("latin1.jpg");
        let mut iim = iim_dataset(2, 90, b"Malm\xf6");
        iim.extend_from_slice(&iim_dataset(2, 120, b"Away fans"));
        let mut jpeg = vec![0xff, 0xd8];
        crate::jpeg::tests_support::push_segment(
            &mut jpeg,
            0xed,
            &crate::jpeg::tests_support::build_app13(&[crate::iim::iim_resource(&iim)]),
        );
        crate::jpeg::tests_support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        fs::write(&jpeg_path, jpeg).unwrap();
        (directory, jpeg_path, iim)
    }

    fn change_from_the_file(path: &Path, edit: impl FnOnce(&mut PhotoMetadata)) -> MetadataChange {
        let before = read_photo_metadata(path).unwrap();
        let mut after = before.clone();
        edit(&mut after);
        MetadataChange::between(&before, &after)
    }

    fn iim_of(path: &Path) -> Vec<u8> {
        let segments = read_existing_jpeg_segments(path).unwrap();
        concatenated_iim_blocks(&segments).unwrap()
    }

    #[test]
    fn a_rating_change_leaves_the_iim_block_byte_for_byte() {
        let (_directory, jpeg_path, iim) = jpeg_with_latin1_iim();
        let change = change_from_the_file(&jpeg_path, |metadata| {
            metadata.set_rating(Rating::new(2).unwrap())
        });

        write_metadata_change(&jpeg_path, &change).unwrap();

        assert_eq!(iim_of(&jpeg_path), iim);
        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.rating, Rating::new(2).unwrap());
        assert_eq!(read_back.fields.city.as_deref(), Some("Malm\u{f6}"));
    }

    #[test]
    fn a_change_to_a_jpeg_whose_xmp_cannot_be_read_fails_and_leaves_the_file_alone() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("broken.jpg");
        let jpeg = crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(b"<x:xmpmeta");
        fs::write(&jpeg_path, &jpeg).unwrap();
        let change = MetadataChange::of_rating(Rating::new(2).unwrap());

        let failure = write_metadata_change(&jpeg_path, &change);

        assert!(failure.is_err());
        assert_eq!(fs::read(&jpeg_path).unwrap(), jpeg);
    }

    fn packet_dated(date_created: &str) -> String {
        let mut original = PhotoMetadata::default();
        original.fields.date_created = Some(date_created.to_owned());
        crate::xmp::packet_for(&original)
    }

    #[test]
    fn a_jpeg_with_a_partial_date_takes_edits_and_keeps_the_date() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("partial.jpg");
        let jpeg = crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(
            packet_dated("2026").as_bytes(),
        );
        fs::write(&jpeg_path, jpeg).unwrap();

        write_metadata_change(
            &jpeg_path,
            &MetadataChange::of_rating(Rating::new(2).unwrap()),
        )
        .unwrap();
        let change = change_from_the_file(&jpeg_path, |metadata| {
            metadata.fields.city = Some("Kiel".to_owned());
        });
        write_metadata_change(&jpeg_path, &change).unwrap();

        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.rating, Rating::new(2).unwrap());
        assert_eq!(read_back.fields.city.as_deref(), Some("Kiel"));
        assert_eq!(read_back.fields.date_created.as_deref(), Some("2026"));
    }

    #[test]
    fn a_change_to_a_new_unparseable_date_is_refused_and_leaves_the_jpeg_alone() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("typed.jpg");
        let jpeg = crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(
            packet_dated("2026-12-01").as_bytes(),
        );
        fs::write(&jpeg_path, &jpeg).unwrap();
        let change = change_from_the_file(&jpeg_path, |metadata| {
            metadata.fields.date_created = Some("last tuesday".to_owned());
        });

        let failure = write_metadata_change(&jpeg_path, &change);

        assert!(matches!(failure, Err(MetaError::InvalidDateCreated { .. })));
        assert_eq!(fs::read(&jpeg_path).unwrap(), jpeg);
    }

    #[test]
    fn an_empty_change_creates_no_sidecar() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        fs::write(&raw_path, b"a raw file").unwrap();

        write_metadata_change(&raw_path, &MetadataChange::default()).unwrap();

        assert!(!directory.path().join("sample.xmp").exists());
    }

    #[test]
    fn a_missing_jpeg_is_reported_and_never_created() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("missing.jpg");
        let failure = write_photo_metadata(&jpeg_path, &PhotoMetadata::default());
        assert!(matches!(
            failure.unwrap_err(),
            MetaError::MetadataMissing { .. }
        ));
        assert!(!jpeg_path.exists());
    }

    #[test]
    fn a_broken_sidecar_is_an_error() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("broken.NEF");
        fs::write(&raw_path, b"not really a nef").unwrap();
        fs::write(directory.path().join("broken.xmp"), b"<x:xmpmeta").unwrap();
        assert!(read_photo_metadata(&raw_path).is_err());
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

    fn iim_dataset(record: u8, dataset: u8, data: &[u8]) -> Vec<u8> {
        let mut block = vec![0x1c, record, dataset];
        block.extend_from_slice(&(data.len() as u16).to_be_bytes());
        block.extend_from_slice(data);
        block
    }

    #[test]
    fn editing_one_field_of_a_sidecar_preserves_every_other_property() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        fs::write(&raw_path, b"a raw file").unwrap();
        fs::write(directory.path().join("sample.xmp"), PRESERVATION_PACKET).unwrap();

        let mut metadata = read_photo_metadata(&raw_path).unwrap();
        assert_eq!(metadata.rating, Rating::default());
        assert_eq!(metadata.raw_rating, Some(7));
        assert_eq!(metadata.raw_label.as_deref(), Some("Select"));
        assert!(metadata.tagged);
        metadata.fields.city = Some("Stockholm".to_owned());
        write_photo_metadata(&raw_path, &metadata).unwrap();

        let sidecar = fs::read_to_string(directory.path().join("sample.xmp")).unwrap();
        assert!(sidecar.contains("<xmp:Rating>7</xmp:Rating>"));
        assert!(sidecar.contains("<xmp:Label>Select</xmp:Label>"));
        assert!(sidecar.contains("<photoshop:Headline>Keep me</photoshop:Headline>"));
        assert!(sidecar.contains("<photomechanic:Tagged>True</photomechanic:Tagged>"));
        assert!(sidecar.contains("<crs:Exposure2012>+0.35</crs:Exposure2012>"));
        assert!(sidecar.contains("<photoshop:City>Stockholm</photoshop:City>"));
        assert!(!sidecar.contains("G\u{f6}teborg"));

        let read_back = read_photo_metadata(&raw_path).unwrap();
        assert_eq!(read_back.raw_rating, Some(7));
        assert_eq!(read_back.raw_label.as_deref(), Some("Select"));
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
        assert!(read_back.tagged);
    }

    #[test]
    fn editing_a_caption_in_a_sidecar_keeps_the_other_languages_and_undo_restores_it() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        fs::write(&raw_path, b"a raw file").unwrap();
        let sidecar = directory.path().join("sample.xmp");
        let packet = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:description><rdf:Alt><rdf:li xml:lang=\"sv-SE\">Gammal bildtext</rdf:li><rdf:li xml:lang=\"x-default\">Old caption</rdf:li><rdf:li xml:lang=\"de-DE\">Alte Bildunterschrift</rdf:li></rdf:Alt></dc:description></rdf:Description></rdf:RDF></x:xmpmeta>";
        fs::write(&sidecar, packet).unwrap();
        let before = read_photo_metadata(&raw_path).unwrap();
        assert_eq!(before.fields.description.as_deref(), Some("Old caption"));
        let mut after = before.clone();
        after.fields.description = Some("New caption".to_owned());
        let change = MetadataChange::between(&before, &after);

        write_metadata_change(&raw_path, &change).unwrap();

        let written = fs::read_to_string(&sidecar).unwrap();
        assert!(written.contains("<rdf:li xml:lang=\"sv-SE\">Gammal bildtext</rdf:li>"));
        assert!(written.contains("<rdf:li xml:lang=\"x-default\">New caption</rdf:li>"));
        assert!(written.contains("<rdf:li xml:lang=\"de-DE\">Alte Bildunterschrift</rdf:li>"));
        assert_eq!(
            read_photo_metadata(&raw_path)
                .unwrap()
                .fields
                .description
                .as_deref(),
            Some("New caption")
        );

        let undo = MetadataChange::between(&after, &before);
        write_metadata_change(&raw_path, &undo).unwrap();

        let undone = fs::read_to_string(&sidecar).unwrap();
        assert_eq!(
            undone,
            written.replace(
                "<rdf:li xml:lang=\"x-default\">New caption</rdf:li>",
                "<rdf:li xml:lang=\"x-default\">Old caption</rdf:li>",
            )
        );
        assert_eq!(
            read_photo_metadata(&raw_path)
                .unwrap()
                .fields
                .description
                .as_deref(),
            Some("Old caption")
        );
    }

    #[test]
    fn editing_one_field_of_a_jpeg_keeps_an_unparseable_existing_date_out_of_iim() {
        for existing_date in ["2026-10-27T12:\u{20ac}", "2026", "2026-10"] {
            let directory = tempfile::tempdir().unwrap();
            let jpeg_path = directory.path().join("sample.jpg");
            let mut original = PhotoMetadata::default();
            original.fields.date_created = Some(existing_date.to_owned());
            original.fields.city = Some("G\u{f6}teborg".to_owned());
            let jpeg = crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(
                crate::xmp::packet_for(&original).as_bytes(),
            );
            fs::write(&jpeg_path, jpeg).unwrap();

            let mut metadata = read_photo_metadata(&jpeg_path).unwrap();
            metadata.fields.city = Some("Stockholm".to_owned());
            write_photo_metadata(&jpeg_path, &metadata).unwrap();

            let read_back = read_photo_metadata(&jpeg_path).unwrap();
            assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
            assert_eq!(
                read_back.fields.date_created.as_deref(),
                Some(existing_date),
                "{existing_date:?}"
            );
            let segments =
                crate::jpeg::read_jpeg_segments(fs::File::open(&jpeg_path).unwrap()).unwrap();
            let resources = segments.photoshop_resources().unwrap();
            let mut iim = Vec::new();
            for resource_data in crate::iim::iptc_resources(&resources) {
                iim.extend_from_slice(resource_data);
            }
            let datasets = crate::iim::parse_datasets(&iim).unwrap();
            assert!(
                !datasets
                    .iter()
                    .any(|(record, dataset, _)| { *record == 2 && matches!(*dataset, 55 | 60) }),
                "{existing_date:?}"
            );
        }
    }

    #[test]
    fn a_newly_typed_unparseable_date_still_fails_the_save() {
        for (stored_date, typed_date) in [
            (None, "2026-10-27T12:\u{20ac}"),
            (None, "2026-13"),
            (None, "2026-00"),
            (None, "2026-1"),
            (Some("2026-10-27T20:15:04"), "2026-10-27T12:\u{20ac}"),
            (Some("2026-10-27T12:\u{20ac}"), "last tuesday"),
            (Some("2026"), "2026-13"),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let jpeg_path = directory.path().join("typed.jpg");
            let mut original = PhotoMetadata::default();
            original.fields.date_created = stored_date.map(str::to_owned);
            let jpeg = crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(
                crate::xmp::packet_for(&original).as_bytes(),
            );
            fs::write(&jpeg_path, &jpeg).unwrap();

            let mut metadata = read_photo_metadata(&jpeg_path).unwrap();
            metadata.fields.date_created = Some(typed_date.to_owned());
            let failure = write_photo_metadata(&jpeg_path, &metadata).unwrap_err();

            assert!(
                matches!(failure, MetaError::InvalidDateCreated { .. }),
                "{stored_date:?} -> {typed_date:?}"
            );
            assert_eq!(fs::read(&jpeg_path).unwrap(), jpeg);
        }
    }

    #[test]
    fn undoing_a_date_edit_restores_a_partial_date_and_leaves_it_out_of_iim() {
        for partial_date in ["2026", "2026-10"] {
            let directory = tempfile::tempdir().unwrap();
            let jpeg_path = directory.path().join("partial.jpg");
            let mut original = PhotoMetadata::default();
            original.fields.date_created = Some(partial_date.to_owned());
            let jpeg = crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(
                crate::xmp::packet_for(&original).as_bytes(),
            );
            fs::write(&jpeg_path, jpeg).unwrap();
            let before = read_photo_metadata(&jpeg_path).unwrap();
            let mut edited = before.clone();
            edited.fields.date_created = Some("2026-12-01T10:00:00".to_owned());
            let edit = MetadataChange::between(&before, &edited);

            write_metadata_change(&jpeg_path, &edit).unwrap();

            assert_eq!(
                read_photo_metadata(&jpeg_path)
                    .unwrap()
                    .fields
                    .date_created
                    .as_deref(),
                Some("2026-12-01T10:00:00")
            );

            let undo = MetadataChange::between(&edited, &before);
            write_metadata_change(&jpeg_path, &undo).unwrap();

            let read_back = read_photo_metadata(&jpeg_path).unwrap();
            assert_eq!(
                read_back.fields.date_created.as_deref(),
                Some(partial_date),
                "{partial_date}"
            );
            let segments =
                crate::jpeg::read_jpeg_segments(fs::File::open(&jpeg_path).unwrap()).unwrap();
            let resources = segments.photoshop_resources().unwrap();
            let mut iim = Vec::new();
            for resource_data in crate::iim::iptc_resources(&resources) {
                iim.extend_from_slice(resource_data);
            }
            let datasets = crate::iim::parse_datasets(&iim).unwrap();
            assert!(
                !datasets
                    .iter()
                    .any(|(record, dataset, _)| *record == 2 && matches!(*dataset, 55 | 60)),
                "{partial_date}"
            );
        }
    }

    #[test]
    fn an_iim_only_jpeg_with_an_odd_time_and_zone_accepts_an_unrelated_edit() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("iim-only.jpg");
        let mut iim = iim_dataset(2, 55, b"20261027");
        iim.extend_from_slice(&iim_dataset(2, 60, b"1234567-0512extra"));
        let mut jpeg = vec![0xff, 0xd8];
        crate::jpeg::tests_support::push_segment(
            &mut jpeg,
            0xed,
            &crate::jpeg::tests_support::build_app13(&[crate::iim::iim_resource(&iim)]),
        );
        crate::jpeg::tests_support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        fs::write(&jpeg_path, jpeg).unwrap();

        let mut metadata = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(
            metadata.fields.date_created.as_deref(),
            Some("2026-10-27T12:34:56-05:12")
        );
        metadata.fields.city = Some("Stockholm".to_owned());
        write_photo_metadata(&jpeg_path, &metadata).unwrap();

        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
        assert_eq!(
            read_back.fields.date_created.as_deref(),
            Some("2026-10-27T12:34:56-05:12")
        );
    }

    #[test]
    fn editing_one_field_of_a_jpeg_preserves_every_other_property() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("sample.jpg");
        let jpeg =
            crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(PRESERVATION_PACKET.as_bytes());
        fs::write(&jpeg_path, jpeg).unwrap();

        let mut metadata = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(metadata.raw_rating, Some(7));
        assert_eq!(metadata.raw_label.as_deref(), Some("Select"));
        metadata.fields.city = Some("Stockholm".to_owned());
        write_photo_metadata(&jpeg_path, &metadata).unwrap();

        let segments =
            crate::jpeg::read_jpeg_segments(fs::File::open(&jpeg_path).unwrap()).unwrap();
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        assert!(packet.contains("<xmp:Rating>7</xmp:Rating>"));
        assert!(packet.contains("<xmp:Label>Select</xmp:Label>"));
        assert!(packet.contains("<photoshop:Headline>Keep me</photoshop:Headline>"));
        assert!(packet.contains("<crs:Exposure2012>+0.35</crs:Exposure2012>"));
        assert!(packet.contains("<photoshop:City>Stockholm</photoshop:City>"));
        assert!(!packet.contains("G\u{f6}teborg"));

        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.raw_rating, Some(7));
        assert_eq!(read_back.raw_label.as_deref(), Some("Select"));
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
    }

    #[test]
    fn editing_one_field_of_a_jpeg_keeps_unknown_iim_datasets_and_the_digest_is_dropped() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("sample.jpg");
        let mut iim = iim_dataset(1, 90, crate::iim::UTF8_MARKER);
        iim.extend_from_slice(&iim_dataset(2, 0, &[0x00, 0x04]));
        iim.extend_from_slice(&iim_dataset(2, 25, b"football"));
        iim.extend_from_slice(&iim_dataset(2, 22, b"FIXTURE"));
        iim.extend_from_slice(&iim_dataset(2, 90, "Malm\u{f6}".as_bytes()));
        let digest = crate::iim::ImageResource {
            id: 0x0425,
            name: Vec::new(),
            data: vec![0xaa, 0xbb, 0xcc, 0xdd],
        };
        let mut jpeg = vec![0xff, 0xd8];
        crate::jpeg::tests_support::push_segment(&mut jpeg, 0xe0, b"JFIF\x00");
        crate::jpeg::tests_support::push_segment(
            &mut jpeg,
            0xed,
            &crate::jpeg::tests_support::build_app13(&[digest, crate::iim::iim_resource(&iim)]),
        );
        crate::jpeg::tests_support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
        jpeg.extend_from_slice(&[0xff, 0xd9]);
        fs::write(&jpeg_path, jpeg).unwrap();

        let mut metadata = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(metadata.fields.city.as_deref(), Some("Malm\u{f6}"));
        assert_eq!(metadata.fields.keywords, ["football"]);
        metadata.fields.city = Some("Stockholm".to_owned());
        write_photo_metadata(&jpeg_path, &metadata).unwrap();

        let segments =
            crate::jpeg::read_jpeg_segments(fs::File::open(&jpeg_path).unwrap()).unwrap();
        let resources = segments.photoshop_resources().unwrap();
        assert!(!resources.iter().any(|resource| resource.id == 0x0425));
        let mut merged_iim = Vec::new();
        for resource_data in crate::iim::iptc_resources(&resources) {
            merged_iim.extend(resource_data.iter().copied());
        }
        let datasets = crate::iim::parse_datasets(&merged_iim).unwrap();
        let fixture = datasets
            .iter()
            .find(|(record, dataset, _)| (*record, *dataset) == (2, 22))
            .expect("the unknown dataset kept as is");
        assert_eq!(fixture.2, b"FIXTURE".to_vec());
        let keywords = datasets
            .iter()
            .find(|(record, dataset, _)| (*record, *dataset) == (2, 25))
            .expect("the untouched keywords dataset");
        assert_eq!(keywords.2, b"football".to_vec());
        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.fields.city.as_deref(), Some("Stockholm"));
        assert_eq!(read_back.fields.keywords, ["football"]);
    }

    #[test]
    fn clearing_a_field_removes_it_from_the_sidecar() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        fs::write(&raw_path, b"a raw file").unwrap();
        fs::write(directory.path().join("sample.xmp"), PRESERVATION_PACKET).unwrap();

        let mut metadata = read_photo_metadata(&raw_path).unwrap();
        metadata.fields.headline = None;
        write_photo_metadata(&raw_path, &metadata).unwrap();

        let sidecar = fs::read_to_string(directory.path().join("sample.xmp")).unwrap();
        assert!(!sidecar.contains("photoshop:Headline"));
        assert!(sidecar.contains("<xmp:Rating>7</xmp:Rating>"));
        assert!(sidecar.contains("<xmp:Label>Select</xmp:Label>"));
    }

    #[test]
    fn explicitly_clearing_an_unrepresentable_rating_and_label_removes_them() {
        let directory = tempfile::tempdir().unwrap();
        let raw_path = directory.path().join("sample.NEF");
        fs::write(&raw_path, b"a raw file").unwrap();
        fs::write(directory.path().join("sample.xmp"), PRESERVATION_PACKET).unwrap();

        let mut metadata = read_photo_metadata(&raw_path).unwrap();
        assert_eq!(metadata.raw_rating, Some(7));
        assert_eq!(metadata.raw_label.as_deref(), Some("Select"));
        metadata.set_rating(Rating::default());
        metadata.set_label(None);
        write_photo_metadata(&raw_path, &metadata).unwrap();

        let sidecar = fs::read_to_string(directory.path().join("sample.xmp")).unwrap();
        assert!(!sidecar.contains("xmp:Rating"));
        assert!(!sidecar.contains("xmp:Label"));
        assert!(sidecar.contains("<photoshop:Headline>Keep me</photoshop:Headline>"));
        assert!(sidecar.contains("<crs:Exposure2012>+0.35</crs:Exposure2012>"));

        let read_back = read_photo_metadata(&raw_path).unwrap();
        assert_eq!(read_back.rating, Rating::default());
        assert_eq!(read_back.raw_rating, None);
        assert_eq!(read_back.label, None);
        assert_eq!(read_back.raw_label, None);
    }

    #[test]
    fn explicitly_clearing_an_unrepresentable_rating_and_label_removes_them_from_a_jpeg() {
        let directory = tempfile::tempdir().unwrap();
        let jpeg_path = directory.path().join("sample.jpg");
        let jpeg =
            crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(PRESERVATION_PACKET.as_bytes());
        fs::write(&jpeg_path, jpeg).unwrap();

        let mut metadata = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(metadata.raw_rating, Some(7));
        assert_eq!(metadata.raw_label.as_deref(), Some("Select"));
        metadata.set_rating(Rating::default());
        metadata.set_label(None);
        write_photo_metadata(&jpeg_path, &metadata).unwrap();

        let segments =
            crate::jpeg::read_jpeg_segments(fs::File::open(&jpeg_path).unwrap()).unwrap();
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        assert!(!packet.contains("xmp:Rating"));
        assert!(!packet.contains("xmp:Label"));
        assert!(packet.contains("<photoshop:Headline>Keep me</photoshop:Headline>"));

        let read_back = read_photo_metadata(&jpeg_path).unwrap();
        assert_eq!(read_back.rating, Rating::default());
        assert_eq!(read_back.raw_rating, None);
        assert_eq!(read_back.label, None);
        assert_eq!(read_back.raw_label, None);
    }
}
