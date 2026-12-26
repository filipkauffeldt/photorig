use std::path::Path;

use crate::metadata::metadata_after_template;
use chrono::NaiveDateTime;
use photorig_core::{ImageRecord, Rating};
use photorig_ingest::{FileForMetadata, MetadataOutput};
use photorig_meta::fields::{self, FieldName};
use photorig_meta::{
    CodeReplacementSet, CopyWithMetadata, ExpansionContext, JpegMetadataEmbed, JpegSegments,
    MetaError, MetadataTemplate, PhotoMetadata, TemplateApplication, XmlElement, apply_template,
    copy_with_metadata_inside, decode_iim, embed_metadata, encode_iim_merged, iptc_resources,
    is_dng_path, is_jpeg_path, is_written_into, merge_metadata, new_document, parse_xmp,
    read_jpeg_segments, read_metadata, serialize_packet, sidecar_beside_large_file,
};

pub(crate) fn apply_template_to_file(
    file: FileForMetadata,
    template: &MetadataTemplate,
    codes: &CodeReplacementSet,
) -> Result<MetadataOutput, MetaError> {
    let application = Application {
        file,
        template,
        codes,
    };
    match (
        is_jpeg_path(file.destination),
        is_written_into(file.destination),
    ) {
        (true, _) => application
            .rewrite_jpeg()
            .map(MetadataOutput::RewrittenFile),
        (_, true) => application.rewrite_inside(),
        _ => application.write_sidecar().map(MetadataOutput::Sidecar),
    }
}

pub(crate) fn write_in_camera_rating_to_file(
    file: FileForMetadata,
) -> Result<MetadataOutput, MetaError> {
    let in_camera_rating = file.record.rating;
    if is_jpeg_path(file.destination) || in_camera_rating == Rating::default() {
        return Ok(MetadataOutput::Unchanged);
    }
    if is_written_into(file.destination) {
        return with_metadata_in_the_file(&file, |mut shown| {
            if let Some(rating) = rating_after_precedence(&shown, None, in_camera_rating) {
                shown.set_rating(rating);
            }
            shown
        });
    }
    let mut document = document_of_card_sidecar(file.card_sidecar)?;
    let mut metadata = read_metadata(&document);
    let Some(rating) = rating_after_precedence(&metadata, None, in_camera_rating) else {
        return Ok(MetadataOutput::Unchanged);
    };
    metadata.set_rating(rating);
    merge_metadata(&mut document, &metadata);
    Ok(MetadataOutput::Sidecar(
        serialize_packet(&document).into_bytes(),
    ))
}

fn with_metadata_in_the_file(
    file: &FileForMetadata,
    desired: impl FnOnce(PhotoMetadata) -> PhotoMetadata,
) -> Result<MetadataOutput, MetaError> {
    // why: a picture too large to hold is copied first and handed over without its bytes
    if file.bytes.is_empty() && !is_dng_path(file.destination) {
        let sidecar = sidecar_beside_large_file(file.destination, file.card_sidecar, desired)?;
        return Ok(sidecar.map_or(MetadataOutput::Unchanged, MetadataOutput::Sidecar));
    }
    copy_with_metadata_inside(file.destination, file.bytes, file.card_sidecar, desired)
        .map(output_of)
}

fn output_of(copy: CopyWithMetadata) -> MetadataOutput {
    match (copy.file, copy.card_sidecar) {
        (Some(file), Some(card_sidecar)) => {
            MetadataOutput::RewrittenFileAndCardSidecar { file, card_sidecar }
        }
        (Some(file), None) => MetadataOutput::RewrittenFile(file),
        (None, Some(card_sidecar)) => MetadataOutput::Sidecar(card_sidecar),
        (None, None) => MetadataOutput::Unchanged,
    }
}

fn document_of_card_sidecar(card_sidecar: Option<&[u8]>) -> Result<XmlElement, MetaError> {
    match card_sidecar {
        Some(packet) => parse_xmp(&String::from_utf8_lossy(packet)),
        None => Ok(new_document()),
    }
}

struct Application<'a> {
    file: FileForMetadata<'a>,
    template: &'a MetadataTemplate,
    codes: &'a CodeReplacementSet,
}

impl Application<'_> {
    fn write_sidecar(&self) -> Result<Vec<u8>, MetaError> {
        let mut document = document_of_card_sidecar(self.file.card_sidecar)?;
        let metadata = self.with_template_applied(read_metadata(&document));
        merge_metadata(&mut document, &metadata);
        Ok(serialize_packet(&document).into_bytes())
    }

    fn rewrite_inside(&self) -> Result<MetadataOutput, MetaError> {
        with_metadata_in_the_file(&self.file, |shown| self.with_template_applied(shown))
    }

    fn rewrite_jpeg(&self) -> Result<Vec<u8>, MetaError> {
        let segments = read_jpeg_segments(self.file.bytes)?;
        let mut document = match segments.xmp_packet() {
            Some(packet) => parse_xmp(&String::from_utf8_lossy(packet))?,
            None => new_document(),
        };
        let existing_iim = concatenated_iim_blocks(&segments)?;
        let mut existing = read_metadata(&document);
        fill_from_iim(&mut existing, &existing_iim)?;
        let metadata = self.with_template_applied(existing);
        merge_metadata(&mut document, &metadata);
        let embed = JpegMetadataEmbed {
            xmp_packet: serialize_packet(&document).into_bytes(),
            iim_block: encode_iim_merged(&metadata.fields, &existing_iim)?,
        };
        let mut rewritten = Vec::with_capacity(self.file.bytes.len() + embed.xmp_packet.len());
        embed_metadata(self.file.bytes, &mut rewritten, &embed)?;
        Ok(rewritten)
    }

    fn with_template_applied(&self, existing: PhotoMetadata) -> PhotoMetadata {
        let context = expansion_context_at_ingest(
            self.file.record,
            self.file.destination,
            self.file.sequence_number,
        );
        let applied = apply_template(
            self.template,
            &existing.fields,
            &ExpansionContext {
                fields: Some(existing.fields.clone()),
                ..context
            },
            Some(self.codes),
        );
        let rating = rating_after_precedence(&existing, applied.rating, self.file.record.rating);
        let unrated = TemplateApplication {
            rating: None,
            ..applied
        };
        let mut metadata = metadata_after_template(existing, unrated);
        if let Some(rating) = rating {
            metadata.set_rating(rating);
        }
        metadata
    }
}

fn rating_after_precedence(
    existing: &PhotoMetadata,
    template_rating: Option<u8>,
    in_camera_rating: Rating,
) -> Option<Rating> {
    let sidecar_states_a_rating =
        existing.rating != Rating::default() || existing.raw_rating.is_some();
    match (sidecar_states_a_rating, template_rating) {
        (true, _) => None,
        (false, Some(template_rating)) => Rating::new(template_rating),
        (false, None) => Some(in_camera_rating).filter(|&rating| rating != Rating::default()),
    }
}

fn concatenated_iim_blocks(segments: &JpegSegments) -> Result<Vec<u8>, MetaError> {
    let resources = segments.photoshop_resources()?;
    Ok(iptc_resources(&resources)
        .flat_map(|block| block.iter().copied())
        .collect())
}

fn fill_from_iim(metadata: &mut PhotoMetadata, iim: &[u8]) -> Result<(), MetaError> {
    if iim.is_empty() {
        return Ok(());
    }
    let from_iim = decode_iim(iim)?;
    for field in FieldName::ALL {
        if fields::value(&metadata.fields, field).is_none()
            && let Some(value) = fields::value(&from_iim, field)
        {
            fields::set(&mut metadata.fields, field, Some(value));
        }
    }
    Ok(())
}

fn expansion_context_at_ingest(
    record: &ImageRecord,
    destination: &Path,
    sequence_number: u32,
) -> ExpansionContext {
    let text =
        |part: Option<&std::ffi::OsStr>| part.map(|part| part.to_string_lossy().into_owned());
    // The clock would make a re-run write different bytes, so "now" is the capture time too.
    let captured: NaiveDateTime = record.capture_time.unwrap_or_default();
    ExpansionContext {
        file_path: Some(destination.display().to_string()),
        photo_folder: destination
            .parent()
            .and_then(|folder| text(folder.file_name())),
        file_name: text(destination.file_name()),
        file_name_base: text(destination.file_stem()),
        path_on_card: (record.source.as_ref())
            .map(|source| source.original_path.display().to_string()),
        capture_time: record
            .capture_time
            .map(|taken| taken.format("%Y-%m-%dT%H:%M:%S%.f").to_string()),
        file_modified_time: None,
        now: Some(captured),
        camera_make: None,
        camera_model: record.camera.model.clone(),
        camera_serial: record.camera.serial.clone(),
        shooting: record.shooting.clone(),
        fields: None,
        sequence: Some(u64::from(sequence_number)),
    }
}

#[cfg(test)]
mod tests {
    use photorig_core::{MetadataFields, Rating};
    use photorig_meta::FieldMode;

    use super::*;
    use crate::facts::tests::{dng_stating_only_its_orientation, jpeg_taken_with};
    use crate::picture_file::tests::grey_psd_of;
    use crate::state::tests::record_named;

    fn captioned_template() -> MetadataTemplate {
        MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some("{camera} {seq:3} {filenamebase} {now}".into()),
                city: Some("Leipzig".into()),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        )
    }

    fn written(destination: &str, bytes: &[u8], card_sidecar: Option<&[u8]>) -> MetadataOutput {
        written_with(&captioned_template(), destination, bytes, card_sidecar)
    }

    fn written_with(
        template: &MetadataTemplate,
        destination: &str,
        bytes: &[u8],
        card_sidecar: Option<&[u8]>,
    ) -> MetadataOutput {
        written_for_camera_rating(
            template,
            destination,
            bytes,
            card_sidecar,
            Rating::default(),
        )
    }

    fn written_for_camera_rating(
        template: &MetadataTemplate,
        destination: &str,
        bytes: &[u8],
        card_sidecar: Option<&[u8]>,
        in_camera_rating: Rating,
    ) -> MetadataOutput {
        let mut record = record_named(destination);
        record.rating = in_camera_rating;
        record.camera.model = Some("NIKON D5".into());
        record.capture_time =
            NaiveDateTime::parse_from_str("2026-12-01 17:42:08", "%Y-%m-%d %H:%M:%S").ok();
        let file = FileForMetadata {
            record: &record,
            destination: Path::new(destination),
            sequence_number: 7,
            bytes,
            card_sidecar,
        };
        apply_template_to_file(file, template, &CodeReplacementSet::empty(None)).unwrap()
    }

    #[test]
    fn a_dng_takes_the_metadata_inside_and_its_card_sidecar_gives_it_up() {
        let card_sidecar = br#"<x:xmpmeta xmlns:x="adobe:ns:meta/" xmlns:photoshop="http://ns.adobe.com/photoshop/1.0/"><photoshop:City>Lund</photoshop:City></x:xmpmeta>"#;
        let dng = dng_stating_only_its_orientation(1);

        let templated = written("shot.DNG", &dng, Some(card_sidecar));
        let rated = written_for_camera_rating(
            &MetadataTemplate::default(),
            "shot.DNG",
            &dng,
            None,
            Rating::new(3).unwrap(),
        );

        let MetadataOutput::RewrittenFileAndCardSidecar { file, card_sidecar } = templated else {
            panic!("expected the file and its sidecar, got {templated:?}");
        };
        assert!(String::from_utf8_lossy(&file).contains("Leipzig"));
        assert!(!String::from_utf8_lossy(&card_sidecar).contains("Lund"));
        let MetadataOutput::RewrittenFile(rated) = rated else {
            panic!("expected only the file, got {rated:?}");
        };
        assert!(String::from_utf8_lossy(&rated).contains("Rating>3<"));
    }

    #[test]
    fn a_tiff_or_psd_takes_the_metadata_inside_and_one_too_large_to_hold_gets_it_beside() {
        takes_it_inside_or_beside("shot.tif", &dng_stating_only_its_orientation(1));
        takes_it_inside_or_beside("shot.psd", &grey_psd_of(4, 4, 0, None));
    }

    fn takes_it_inside_or_beside(name: &str, picture: &[u8]) {
        let folder = tempfile::tempdir().unwrap();
        let copied = folder.path().join(name);
        std::fs::write(&copied, picture).unwrap();
        let mut held = PhotoMetadata::default();
        held.fields.keywords = vec!["scan".into()];
        photorig_meta::write_photo_metadata(&copied, &held).unwrap();
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                keywords: vec!["agency".into()],
                ..MetadataFields::default()
            },
            FieldMode::Append,
        );
        let destination = copied.to_str().unwrap();

        let in_memory = written_with(
            &template,
            destination,
            &std::fs::read(&copied).unwrap(),
            None,
        );
        let beside = written_with(&template, destination, b"", None);

        let MetadataOutput::RewrittenFile(file) = in_memory else {
            panic!("expected the file, got {in_memory:?}");
        };
        assert!(String::from_utf8_lossy(&file).contains("agency"));
        assert_eq!(read_sidecar(&beside).fields.keywords, ["scan", "agency"]);
    }

    fn photo_mechanic_template(marks_allowed: bool) -> MetadataTemplate {
        let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../meta/tests/fixtures/pm-template-sanitized.xmp");
        let packet = std::fs::read_to_string(fixture).unwrap();
        let packet = match marks_allowed {
            true => packet
                .replace(
                    "xmlns:photomechanic=",
                    "xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmlns:photomechanic=",
                )
                .replace(
                    "photomechanic:RatingApply=\"False\"",
                    "photomechanic:RatingApply=\"True\" xmp:Rating=\"4\"",
                )
                .replace(
                    "photomechanic:ColorClassApply=\"False\"",
                    "photomechanic:ColorClassApply=\"True\" xmp:Label=\"Red\"",
                )
                .replace(
                    "photomechanic:TagApply=\"False\"",
                    "photomechanic:TagApply=\"True\" photomechanic:Tagged=\"True\"",
                ),
            false => packet,
        };
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("agency.xmp");
        std::fs::write(&path, packet).unwrap();
        photorig_meta::load_template(&path).unwrap()
    }

    fn read_sidecar(output: &MetadataOutput) -> PhotoMetadata {
        let MetadataOutput::Sidecar(packet) = output else {
            panic!("not a sidecar: {output:?}");
        };
        read_metadata(&parse_xmp(&String::from_utf8_lossy(packet)).unwrap())
    }

    #[test]
    fn a_raw_gets_a_sidecar_with_the_variables_of_its_record() {
        let output = written("/photos/ABC_1.NEF", b"raw", None);

        let fields = read_sidecar(&output).fields;

        assert_eq!(
            fields.description.as_deref(),
            Some("NIKON D5 007 ABC_1 2026-12-01 17:42:08")
        );
        assert_eq!(fields.city.as_deref(), Some("Leipzig"));
    }

    #[test]
    fn the_exposure_variables_of_a_template_come_from_the_shot() {
        let template = MetadataTemplate::from_fields(
            &MetadataFields {
                description: Some(
                    "{shutter} {aperture} ISO {iso} {exposurecomp} {focallength}mm {lenstype}"
                        .into(),
                ),
                ..MetadataFields::default()
            },
            FieldMode::Replace,
        );
        let mut record = record_named("/photos/ABC_1.NEF");
        record.shooting = photorig_core::ShootingData {
            shutter_seconds: Some(1.0 / 500.0),
            f_number: Some(4.0),
            iso: Some(1600),
            exposure_compensation_stops: Some(-0.7),
            focal_length_millimetres: Some(35.0),
            lens: Some("NIKKOR Z 24-70mm f/2.8 S".into()),
        };
        let file = FileForMetadata {
            record: &record,
            destination: Path::new("/photos/ABC_1.NEF"),
            sequence_number: 1,
            bytes: b"raw",
            card_sidecar: None,
        };

        let output =
            apply_template_to_file(file, &template, &CodeReplacementSet::empty(None)).unwrap();

        assert_eq!(
            read_sidecar(&output).fields.description.as_deref(),
            Some("1/500 f/4 ISO 1600 -0.7 35mm NIKKOR Z 24-70mm f/2.8 S")
        );
    }

    #[test]
    fn the_template_is_merged_into_the_sidecar_from_the_card() {
        let from_card = photorig_meta::packet_for(&PhotoMetadata {
            fields: MetadataFields {
                headline: Some("Kept".into()),
                ..MetadataFields::default()
            },
            tagged: true,
            ..PhotoMetadata::default()
        });

        let output = written("/photos/a.NEF", b"raw", Some(from_card.as_bytes()));

        let metadata = read_sidecar(&output);
        assert_eq!(metadata.fields.headline.as_deref(), Some("Kept"));
        assert_eq!(metadata.fields.city.as_deref(), Some("Leipzig"));
        assert!(metadata.tagged);
    }

    #[test]
    fn a_jpeg_is_rewritten_the_same_way_every_time() {
        let jpeg = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);

        let first = written("/photos/a.jpg", &jpeg, None);
        let second = written("/photos/a.jpg", &jpeg, None);

        assert_eq!(first, second);
        let MetadataOutput::RewrittenFile(rewritten) = first else {
            panic!("a JPEG is rewritten");
        };
        let segments = read_jpeg_segments(rewritten.as_slice()).unwrap();
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        assert!(packet.contains("Leipzig"));
    }

    #[test]
    fn a_photo_mechanic_template_writes_its_contact_info_into_a_sidecar_and_a_jpeg() {
        let template = photo_mechanic_template(false);

        let sidecar = written_with(&template, "/photos/a.NEF", b"raw", None);
        let jpeg_bytes = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);
        let jpeg = written_with(&template, "/photos/a.jpg", &jpeg_bytes, None);

        let in_sidecar = read_sidecar(&sidecar);
        assert_eq!(in_sidecar.fields.city.as_deref(), Some("Degerfors"));
        assert_eq!(
            in_sidecar.fields.creator_email.as_deref(),
            Some("kontakt@example.com")
        );
        let MetadataOutput::RewrittenFile(rewritten) = jpeg else {
            panic!("a JPEG is rewritten");
        };
        let segments = read_jpeg_segments(rewritten.as_slice()).unwrap();
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        assert_eq!(
            packet.matches("<Iptc4xmpCore:CreatorContactInfo").count(),
            1
        );
        assert!(packet.contains("kontakt@example.com"));
    }

    #[test]
    fn the_marks_a_photo_mechanic_template_allows_are_written_and_the_others_left_alone() {
        let allowed = photo_mechanic_template(true);
        let withheld = photo_mechanic_template(false);

        let marked = read_sidecar(&written_with(&allowed, "/photos/a.NEF", b"raw", None));
        let unmarked = read_sidecar(&written_with(&withheld, "/photos/a.NEF", b"raw", None));

        assert_eq!(marked.rating, Rating::new(4).unwrap());
        assert_eq!(marked.label, Some(photorig_core::ColorLabel::Red));
        assert!(marked.tagged);
        assert_eq!(unmarked.rating, Rating::default());
        assert_eq!(unmarked.label, None);
        assert!(!unmarked.tagged);
    }

    #[test]
    fn a_re_run_writes_the_same_bytes_and_one_contact_info_block() {
        let template = photo_mechanic_template(true);

        let first = written_with(&template, "/photos/a.NEF", b"raw", None);
        let from_first = match &first {
            MetadataOutput::Sidecar(packet) => Some(packet.as_slice()),
            _ => None,
        };
        let second = written_with(&template, "/photos/a.NEF", b"raw", from_first);

        assert_eq!(first, second);
        let MetadataOutput::Sidecar(packet) = second else {
            panic!("a raw gets a sidecar");
        };
        let packet = String::from_utf8_lossy(&packet).into_owned();
        assert_eq!(
            packet.matches("<Iptc4xmpCore:CreatorContactInfo").count(),
            1
        );
    }

    #[test]
    fn marks_from_the_card_stay_when_the_template_sets_none() {
        let from_card = photorig_meta::packet_for(&PhotoMetadata {
            rating: Rating::new(3).unwrap(),
            tagged: true,
            ..PhotoMetadata::default()
        });

        let output = written_with(
            &photo_mechanic_template(false),
            "/photos/a.NEF",
            b"raw",
            Some(from_card.as_bytes()),
        );

        let metadata = read_sidecar(&output);
        assert_eq!(metadata.rating, Rating::new(3).unwrap());
        assert!(metadata.tagged);
    }

    fn unrated_template() -> MetadataTemplate {
        photo_mechanic_template(false)
    }

    fn sidecar_rated(stars: u8) -> String {
        photorig_meta::packet_for(&PhotoMetadata {
            rating: Rating::new(stars).unwrap(),
            ..PhotoMetadata::default()
        })
    }

    #[test]
    fn the_rating_set_in_the_camera_is_written_to_the_new_sidecar() {
        let output = written_for_camera_rating(
            &unrated_template(),
            "/photos/a.NEF",
            b"raw",
            None,
            Rating::new(3).unwrap(),
        );

        assert_eq!(read_sidecar(&output).rating, Rating::new(3).unwrap());
    }

    #[test]
    fn a_photo_rated_zero_in_the_camera_gets_no_rating() {
        let output = written_for_camera_rating(
            &unrated_template(),
            "/photos/a.NEF",
            b"raw",
            None,
            Rating::default(),
        );

        let MetadataOutput::Sidecar(packet) = &output else {
            panic!("a raw gets a sidecar");
        };
        assert_eq!(read_sidecar(&output).rating, Rating::default());
        assert!(!String::from_utf8_lossy(packet).contains("xmp:Rating"));
    }

    #[test]
    fn a_rating_already_in_the_sidecar_from_the_card_beats_the_camera_and_the_template() {
        let from_card = sidecar_rated(2);

        for template in [unrated_template(), photo_mechanic_template(true)] {
            let output = written_for_camera_rating(
                &template,
                "/photos/a.NEF",
                b"raw",
                Some(from_card.as_bytes()),
                Rating::new(5).unwrap(),
            );

            assert_eq!(read_sidecar(&output).rating, Rating::new(2).unwrap());
        }
    }

    #[test]
    fn a_rejected_rating_in_the_sidecar_from_the_card_is_kept_over_the_camera() {
        let from_card = "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description rdf:about=\"\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\"><xmp:Rating>-1</xmp:Rating></rdf:Description></rdf:RDF></x:xmpmeta>";

        let output = written_for_camera_rating(
            &unrated_template(),
            "/photos/a.NEF",
            b"raw",
            Some(from_card.as_bytes()),
            Rating::new(5).unwrap(),
        );

        assert_eq!(read_sidecar(&output).rating, Rating::REJECTED);
    }

    #[test]
    fn a_photo_rejected_in_the_camera_stays_rejected_through_the_ingest_template() {
        let output = written_for_camera_rating(
            &unrated_template(),
            "/photos/a.NEF",
            b"raw",
            None,
            Rating::REJECTED,
        );

        assert_eq!(read_sidecar(&output).rating, Rating::REJECTED);
    }

    #[test]
    fn a_template_rating_beats_the_camera_when_the_sidecar_has_none() {
        let output = written_for_camera_rating(
            &photo_mechanic_template(true),
            "/photos/a.NEF",
            b"raw",
            None,
            Rating::new(2).unwrap(),
        );

        assert_eq!(read_sidecar(&output).rating, Rating::new(4).unwrap());
    }

    #[test]
    fn the_camera_rating_fills_a_card_sidecar_that_has_none_and_keeps_its_other_marks() {
        let from_card = photorig_meta::packet_for(&PhotoMetadata {
            tagged: true,
            label: Some(photorig_core::ColorLabel::Blue),
            ..PhotoMetadata::default()
        });

        let output = written_for_camera_rating(
            &unrated_template(),
            "/photos/a.NEF",
            b"raw",
            Some(from_card.as_bytes()),
            Rating::new(3).unwrap(),
        );

        let metadata = read_sidecar(&output);
        assert_eq!(metadata.rating, Rating::new(3).unwrap());
        assert_eq!(metadata.label, Some(photorig_core::ColorLabel::Blue));
        assert!(metadata.tagged);
    }

    #[test]
    fn a_re_run_with_a_camera_rating_writes_the_same_bytes() {
        let first = written_for_camera_rating(
            &photo_mechanic_template(false),
            "/photos/a.NEF",
            b"raw",
            None,
            Rating::new(3).unwrap(),
        );
        let MetadataOutput::Sidecar(first_packet) = &first else {
            panic!("a raw gets a sidecar");
        };

        let again_from_scratch = written_for_camera_rating(
            &photo_mechanic_template(false),
            "/photos/a.NEF",
            b"raw",
            None,
            Rating::new(3).unwrap(),
        );
        let again_over_its_own_sidecar = written_for_camera_rating(
            &photo_mechanic_template(false),
            "/photos/a.NEF",
            b"raw",
            Some(first_packet),
            Rating::new(3).unwrap(),
        );

        assert_eq!(first, again_from_scratch);
        assert_eq!(first, again_over_its_own_sidecar);
        assert_eq!(
            String::from_utf8_lossy(first_packet)
                .matches("xmp:Rating")
                .count(),
            2
        );
    }

    fn jpeg_rated_in_its_own_xmp(stars: u8) -> Vec<u8> {
        let plain = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);
        let embed = JpegMetadataEmbed {
            xmp_packet: sidecar_rated(stars).into_bytes(),
            iim_block: Vec::new(),
        };
        let mut rated = Vec::new();
        embed_metadata(plain.as_slice(), &mut rated, &embed).unwrap();
        rated
    }

    fn rating_inside(jpeg_output: &MetadataOutput) -> Rating {
        let MetadataOutput::RewrittenFile(bytes) = jpeg_output else {
            panic!("a JPEG is rewritten");
        };
        let segments = read_jpeg_segments(bytes.as_slice()).unwrap();
        let packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
        read_metadata(&parse_xmp(&packet).unwrap()).rating
    }

    #[test]
    fn a_jpeg_keeps_the_rating_in_its_own_xmp_over_the_template() {
        let jpeg = jpeg_rated_in_its_own_xmp(2);

        let kept = written_with(&photo_mechanic_template(true), "/photos/a.jpg", &jpeg, None);
        let rewritten_again = written_with(&unrated_template(), "/photos/a.jpg", &jpeg, None);

        assert_eq!(rating_inside(&kept), Rating::new(2).unwrap());
        assert_eq!(rating_inside(&rewritten_again), Rating::new(2).unwrap());
    }

    fn written_without_a_template(
        destination: &str,
        bytes: &[u8],
        card_sidecar: Option<&[u8]>,
        in_camera_rating: Rating,
    ) -> MetadataOutput {
        let mut record = record_named(destination);
        record.rating = in_camera_rating;
        let file = FileForMetadata {
            record: &record,
            destination: Path::new(destination),
            sequence_number: 1,
            bytes,
            card_sidecar,
        };
        write_in_camera_rating_to_file(file).unwrap()
    }

    #[test]
    fn without_a_template_the_camera_rating_still_gets_a_sidecar() {
        let output =
            written_without_a_template("/photos/a.NEF", b"raw", None, Rating::new(3).unwrap());

        assert_eq!(read_sidecar(&output).rating, Rating::new(3).unwrap());
        assert_eq!(
            output,
            written_without_a_template("/photos/a.NEF", b"raw", None, Rating::new(3).unwrap())
        );
    }

    #[test]
    fn without_a_template_photos_with_nothing_to_write_are_left_alone() {
        let jpeg = jpeg_taken_with("NIKON D5", "2026:12:01 17:42:08", 1);
        let from_card = sidecar_rated(2);

        let unrated = written_without_a_template("/photos/a.NEF", b"raw", None, Rating::default());
        let jpeg_output =
            written_without_a_template("/photos/a.jpg", &jpeg, None, Rating::new(3).unwrap());
        let rated_on_the_card = written_without_a_template(
            "/photos/a.NEF",
            b"raw",
            Some(from_card.as_bytes()),
            Rating::new(3).unwrap(),
        );

        assert_eq!(unrated, MetadataOutput::Unchanged);
        assert_eq!(jpeg_output, MetadataOutput::Unchanged);
        assert_eq!(rated_on_the_card, MetadataOutput::Unchanged);
    }
}
