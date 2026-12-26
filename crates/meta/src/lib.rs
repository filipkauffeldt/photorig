mod atomic_replace;
mod camera_crop;
mod capture_time;
mod change;
mod codes;
mod contact;
mod crop;
mod digital_source;
mod dng_crop;
mod embedded_metadata;
mod error;
mod exif;
#[cfg(test)]
mod exif_tests;
mod expand;
pub mod fields;
mod hot_codes;
mod icc;
mod icc_profile;
mod iim;
mod jpeg;
#[cfg(test)]
mod jpeg_file_write_tests;
mod namespaces;
mod paste;
mod paths;
mod photo;
mod photomechanic;
#[cfg(test)]
mod photomechanic_tests;
mod png;
mod psd;
mod psir;
#[cfg(test)]
mod rating_reading_tests;
mod template;
mod template_save;
mod tiff;
mod tiff_complete;
mod tiff_rewrite;
mod variables;
mod xml;
mod xmp;

pub use capture_time::{
    CaptureTimeShift, StoredCaptureDates, redo_capture_time_shift, shift_capture_time,
    undo_capture_time_shift, xmp_capture_time,
};

pub use camera_crop::camera_crop;
pub use change::{MetadataChange, MetadataPart};
pub use codes::{
    CodeReplacementSet, CodeReplacementTable, ReplacedRange, Replacement, SelectedReplacement,
    decode_code_replacement_file, expand_code_replacements, instant_replacement,
    load_code_replacement_file, map_caret, map_caret_through, parse_code_replacement_file,
    select_replacement,
};
pub use crop::{CAMERA_RAW_NAMESPACE, Crop, CropStatement};
pub use digital_source::{DIGITAL_SOURCE_TYPES, digital_source_type_name};
pub use dng_crop::DngCropRefusal;
pub use embedded_metadata::{
    CopyWithMetadata, copy_with_metadata_inside, crop_kept_off_the_dng_preview, dng_crop_refusal,
    dng_states_a_rating, is_written_into, sidecar_beside_large_file, takes_metadata_inside,
    write_metadata_inside,
};
pub use error::{MetaError, Result};
pub use exif::{ExifByteOrder, ExifColorSpace, ExifFacts, encode_exif_tiff};
pub use expand::{
    ExpansionOutcome, expand_codes_then_variables, expand_hot_codes_then_variables,
    map_caret_through_expansion, token_ranges,
};
pub use fields::{FieldName, FieldSelection, FieldValue};
pub use icc_profile::{adobe_rgb_1998_compatible_profile, srgb_compatible_profile};
pub use iim::{
    ImageResource, PHOTOSHOP_SIGNATURE, UTF8_MARKER, app13_payload, decode_iim, encode_iim,
    encode_iim_merged, encode_irb, iim_resource, iptc_resources, parse_datasets, parse_irb,
    split_date_created,
};
pub use jpeg::{
    JpegCameraEmbed, JpegMetadataEmbed, JpegSegment, JpegSegments, XMP_APP1_SIGNATURE,
    embed_metadata, embed_metadata_with_camera_parts, read_jpeg_segments,
};
pub use paste::{PasteOutcome, copy_metadata, paste_metadata};
pub use paths::{
    MetadataTarget, existing_sidecar_of, extension_of, is_dng_path, is_jpeg_path, is_raw_path,
    is_xmp_path, listing_each_folder_once, may_yield_the_shared_sidecar, metadata_target,
    sidecar_path_for, sidecar_path_to_give_back,
};
pub use photo::{read_photo_metadata, sidecar_of, write_metadata_change, write_photo_metadata};
pub use photomechanic::{
    import_photomechanic_template, photomechanic_template_from_packet,
    photomechanic_template_packet,
};
pub use template::{
    FieldMode, MetadataTemplate, TemplateApplication, TemplateEntry, TemplateLabel, TemplateValue,
    apply_template, load_template, load_template_file,
};
pub use template_save::{save_template, template_save_path};
pub use variables::{ExpansionContext, VariableExpansion, expand_variables};
pub use xml::XmlElement;
pub use xmp::{
    DC_NAMESPACE, IPTC_CORE_NAMESPACE, IPTC_EXT_NAMESPACE, PHOTOMECHANIC_NAMESPACE,
    PHOTOSHOP_NAMESPACE, PhotoMetadata, RDF_NAMESPACE, TIFF_NAMESPACE, XMP_NAMESPACE,
    XMP_RIGHTS_NAMESPACE, XMPMETA_NAMESPACE, merge_metadata, new_document, packet_for, parse_xmp,
    read_metadata, serialize_packet,
};
