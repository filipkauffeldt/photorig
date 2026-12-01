use std::path::Path;

use chrono::NaiveDateTime;
use cull_core::ImageRecord;
use cull_ingest::{FileForMetadata, MetadataOutput};
use cull_meta::fields::{self, FieldName};
use cull_meta::{
    CodeReplacementSet, ExpansionContext, JpegMetadataEmbed, JpegSegments, MetaError,
    MetadataTemplate, PhotoMetadata, apply_template, decode_iim, embed_metadata, encode_iim_merged,
    iptc_resources, is_jpeg_path, merge_metadata, new_document, parse_xmp, read_jpeg_segments,
    read_metadata, serialize_packet,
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
    match is_jpeg_path(file.destination) {
        true => application
            .rewrite_jpeg()
            .map(MetadataOutput::RewrittenFile),
        false => application.write_sidecar().map(MetadataOutput::Sidecar),
    }
}

struct Application<'a> {
    file: FileForMetadata<'a>,
    template: &'a MetadataTemplate,
    codes: &'a CodeReplacementSet,
}

impl Application<'_> {
    fn write_sidecar(&self) -> Result<Vec<u8>, MetaError> {
        let mut document = match self.file.card_sidecar {
            Some(packet) => parse_xmp(&String::from_utf8_lossy(packet))?,
            None => new_document(),
        };
        let metadata = self.with_template_applied(read_metadata(&document));
        merge_metadata(&mut document, &metadata);
        Ok(serialize_packet(&document).into_bytes())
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
        PhotoMetadata {
            fields: applied.fields,
            ..existing
        }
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
        capture_time: record
            .capture_time
            .map(|taken| taken.format("%Y-%m-%dT%H:%M:%S%.f").to_string()),
        file_modified_time: None,
        now: Some(captured),
        camera_make: None,
        camera_model: record.camera.model.clone(),
        camera_serial: record.camera.serial.clone(),
        fields: None,
        sequence: Some(u64::from(sequence_number)),
    }
}

#[cfg(test)]
mod tests {
    use cull_core::MetadataFields;
    use cull_meta::FieldMode;

    use super::*;
    use crate::facts::tests::jpeg_taken_with;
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
        let mut record = record_named(destination);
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
        apply_template_to_file(
            file,
            &captioned_template(),
            &CodeReplacementSet::empty(None),
        )
        .unwrap()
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
    fn the_template_is_merged_into_the_sidecar_from_the_card() {
        let from_card = cull_meta::packet_for(&PhotoMetadata {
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
}
