mod capture_time;
mod codes;
mod crop;
mod error;
mod expand;
pub mod fields;
mod iim;
mod jpeg;
mod paste;
mod paths;
mod photo;
#[cfg(test)]
mod rating_reading_tests;
mod template;
mod variables;
mod xml;
mod xmp;

pub use capture_time::{
    CaptureTimeShift, StoredCaptureDates, redo_capture_time_shift, shift_capture_time,
    sidecar_capture_time, undo_capture_time_shift,
};

pub use codes::{
    CodeReplacementSet, CodeReplacementTable, ReplacedRange, Replacement, SelectedReplacement,
    decode_code_replacement_file, expand_code_replacements, instant_replacement,
    load_code_replacement_file, map_caret, map_caret_through, parse_code_replacement_file,
    select_replacement,
};
pub use crop::{CAMERA_RAW_NAMESPACE, Crop};
pub use error::{MetaError, Result};
pub use expand::{ExpansionOutcome, expand_codes_then_variables, map_caret_through_expansion};
pub use fields::{FieldName, FieldSelection, FieldValue};
pub use iim::{
    ImageResource, PHOTOSHOP_SIGNATURE, UTF8_MARKER, app13_payload, decode_iim, encode_iim,
    encode_iim_merged, encode_irb, iim_resource, iptc_resources, parse_datasets, parse_irb,
    split_date_created,
};
pub use jpeg::{
    JpegMetadataEmbed, JpegSegment, JpegSegments, XMP_APP1_SIGNATURE, embed_metadata,
    read_jpeg_segments,
};
pub use paste::{PasteOutcome, copy_metadata, paste_metadata};
pub use paths::{
    MetadataTarget, extension_of, is_jpeg_path, is_raw_path, is_xmp_path, metadata_target,
    sidecar_path_for,
};
pub use photo::{
    read_photo_metadata, sidecar_of, write_photo_metadata, write_photo_metadata_with_preserved_xmp,
};
pub use template::{
    FieldMode, MetadataTemplate, TemplateApplication, TemplateEntry, TemplateValue, apply_template,
    import_photomechanic_template, load_template, load_template_file,
};
pub use variables::{ExpansionContext, VariableExpansion, expand_variables};
pub use xml::XmlElement;
pub use xmp::{
    DC_NAMESPACE, IPTC_CORE_NAMESPACE, IPTC_EXT_NAMESPACE, PHOTOMECHANIC_NAMESPACE,
    PHOTOSHOP_NAMESPACE, PhotoMetadata, RDF_NAMESPACE, TIFF_NAMESPACE, XMP_NAMESPACE,
    XMPMETA_NAMESPACE, merge_metadata, new_document, packet_for, parse_xmp, read_metadata,
    serialize_packet,
};
