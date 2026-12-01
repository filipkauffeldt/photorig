use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use cull_core::MetadataFields;

use crate::error::{MetaError, Result};
use crate::fields::{self, FieldName};
use crate::iim::{decode_iim, encode_iim, iptc_resources};
use crate::jpeg::{JpegMetadataEmbed, embed_metadata, read_jpeg_segments};
use crate::paths::{MetadataTarget, is_jpeg_path, metadata_target, sidecar_path_for};
use crate::xmp::{
    PhotoMetadata, merge_metadata, new_document, packet_for, parse_xmp, read_metadata,
    serialize_packet,
};

pub fn read_photo_metadata(path: &Path) -> Result<PhotoMetadata> {
    match metadata_target(path) {
        MetadataTarget::Embedded if is_jpeg_path(path) => read_jpeg_metadata(path),
        MetadataTarget::Embedded => read_xmp_file_metadata(path),
        MetadataTarget::Sidecar(sidecar) => read_sidecar_metadata(&sidecar),
    }
}

pub fn write_photo_metadata(path: &Path, metadata: &PhotoMetadata) -> Result<()> {
    match metadata_target(path) {
        MetadataTarget::Embedded if is_jpeg_path(path) => write_jpeg_metadata(path, metadata),
        MetadataTarget::Embedded => write_xmp_file_metadata(path, metadata),
        MetadataTarget::Sidecar(sidecar) => write_sidecar_metadata(&sidecar, metadata),
    }
}

pub fn sidecar_of(path: &Path) -> PathBuf {
    sidecar_path_for(path)
}

fn read_sidecar_metadata(sidecar: &Path) -> Result<PhotoMetadata> {
    if !sidecar.exists() {
        return Ok(PhotoMetadata::default());
    }
    read_xmp_file_metadata(sidecar)
}

fn read_xmp_file_metadata(path: &Path) -> Result<PhotoMetadata> {
    let packet = fs::read_to_string(path)?;
    let document = parse_xmp(&packet)?;
    Ok(read_metadata(&document))
}

fn write_xmp_file_metadata(path: &Path, metadata: &PhotoMetadata) -> Result<()> {
    let document = match path.exists() {
        true => {
            let packet = fs::read_to_string(path)?;
            parse_xmp(&packet)?
        }
        false => new_document(),
    };
    let mut merged = document;
    merge_metadata(&mut merged, metadata);
    write_bytes_atomically(path, serialize_packet(&merged).as_bytes())
}

fn write_sidecar_metadata(sidecar: &Path, metadata: &PhotoMetadata) -> Result<()> {
    write_xmp_file_metadata(sidecar, metadata)
}

fn read_jpeg_metadata(path: &Path) -> Result<PhotoMetadata> {
    let file = fs::File::open(path).map_err(|_| MetaError::MetadataMissing {
        path: path.display().to_string(),
    })?;
    let segments = read_jpeg_segments(file)?;
    let mut metadata = match segments.xmp_packet() {
        Some(packet) => {
            let packet = String::from_utf8_lossy(packet).into_owned();
            read_metadata(&parse_xmp(&packet)?)
        }
        None => PhotoMetadata::default(),
    };
    let resources = segments.photoshop_resources()?;
    let mut iim_blocks = Vec::new();
    for resource_data in iptc_resources(&resources) {
        iim_blocks.extend(resource_data.iter().copied());
    }
    if !iim_blocks.is_empty() {
        let iim_fields = decode_iim(&iim_blocks)?;
        fill_fields_missing_in_xmp(&mut metadata.fields, &iim_fields);
    }
    Ok(metadata)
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
    if !path.exists() {
        return Err(MetaError::MetadataMissing {
            path: path.display().to_string(),
        });
    }
    let embed = JpegMetadataEmbed {
        xmp_packet: packet_for(metadata).into_bytes(),
        iim_block: encode_iim(&metadata.fields)?,
    };
    let part_path = part_path_for(path);
    {
        let source = fs::File::open(path)?;
        let mut sink = fs::File::create(&part_path)?;
        embed_metadata(source, &mut sink, &embed)?;
        sink.flush()?;
    }
    fs::rename(&part_path, path)?;
    Ok(())
}

fn write_bytes_atomically(path: &Path, bytes: &[u8]) -> Result<()> {
    let part_path = part_path_for(path);
    {
        let mut sink = fs::File::create(&part_path)?;
        sink.write_all(bytes)?;
        sink.flush()?;
    }
    fs::rename(&part_path, path)?;
    Ok(())
}

fn part_path_for(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}.part",
        path.file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cull_core::{ColorLabel, Rating};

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
            },
            rating: Rating(4),
            label: Some(ColorLabel::Green),
            tagged: true,
        }
    }

    fn copy_sample_nef(target: &Path) -> Option<()> {
        let sample_directory = std::env::var_os("CULL_SAMPLES")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| {
                    std::path::PathBuf::from(home)
                        .join("ee-samples")
                        .join("nef")
                })
            })?;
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
}
