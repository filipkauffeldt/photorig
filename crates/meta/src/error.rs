use crate::dng_crop::DngCropRefusal;

pub type Result<T> = std::result::Result<T, MetaError>;

#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("cannot parse the XMP: {0}")]
    XmpParse(String),
    #[error("cannot parse XMP: nesting exceeds {limit} levels")]
    XmpNestedTooDeeply { limit: usize },
    #[error("not a JPEG: {path}")]
    NotJpeg { path: String },
    #[error("damaged JPEG: {0}")]
    JpegCorrupt(String),
    #[error("XMP metadata is too large for JPEG ({packet_bytes} bytes, max {limit_bytes})")]
    XmpPacketTooLargeForJpeg {
        packet_bytes: usize,
        limit_bytes: usize,
    },
    #[error("JPEG segment {marker:#04x} is too large ({payload_bytes} bytes, max {limit_bytes})")]
    JpegSegmentTooLarge {
        marker: u8,
        payload_bytes: usize,
        limit_bytes: usize,
    },
    #[error("ICC profile is too large for JPEG ({profile_bytes} bytes, max {limit_bytes})")]
    IccProfileTooLargeForJpeg {
        profile_bytes: usize,
        limit_bytes: usize,
    },
    #[error("damaged IPTC-IIM block: {0}")]
    IimCorrupt(String),
    #[error("invalid date created {text:?}: expected an ISO 8601 date or date-time")]
    InvalidDateCreated { text: String },
    #[error("invalid code replacement delimiter {delimiter:?}: must be one character")]
    InvalidDelimiter { delimiter: String },
    #[error("cannot read code replacement file {path}: {message}")]
    CodeReplacementUnreadable { path: String, message: String },
    #[error("invalid code replacement file {path}: {message}")]
    CodeReplacementInvalid { path: String, message: String },
    #[error("invalid template {path}: {message}")]
    TemplateInvalid { path: String, message: String },
    #[error("cannot write template {path}: {message}")]
    TemplateUnwritable { path: String, message: String },
    #[error("the file is read-only")]
    ReadOnly,
    #[error("BigTIFF files are not written to")]
    BigTiff,
    #[error("the file would grow too large to write")]
    TooLargeForTiff,
    #[error("cannot read the Photoshop file")]
    PsdUnreadable,
    #[error("the Photoshop resources would grow too large to write")]
    PsdTooLarge,
    #[error("cannot read the PNG file")]
    PngUnreadable,
    #[error("cannot read the file's tag directory")]
    TiffDirectoryDamaged,
    #[error("the file is incomplete: it ends before its own data does")]
    FileIncomplete,
    #[error("the {block} inside the file cannot be read whole, so it is left as it is")]
    BlockUnreadable { block: &'static str },
    #[error("the file changed while it was being saved")]
    FileChanged,
    #[error("the file kept changing while it was read")]
    FileKeptChanging,
    #[error("the file did not read back as written")]
    WriteUnverified,
    #[error(transparent)]
    DngCropRefused(#[from] DngCropRefusal),
    #[error("unknown metadata field {name}")]
    UnknownField { name: String },
    #[error("metadata file not found: {path}")]
    MetadataMissing { path: String },
}

impl MetaError {
    pub(crate) fn jpeg_corrupt(message: impl Into<String>) -> Self {
        Self::JpegCorrupt(message.into())
    }

    /// The file is as it was and will refuse again, so only something else can take the change.
    pub(crate) fn leaves_the_file_unwritable(&self) -> bool {
        match self {
            Self::ReadOnly
            | Self::BigTiff
            | Self::TooLargeForTiff
            | Self::PsdUnreadable
            | Self::PsdTooLarge
            | Self::PngUnreadable
            | Self::TiffDirectoryDamaged
            | Self::FileIncomplete
            | Self::BlockUnreadable { .. }
            | Self::IimCorrupt(_) => true,
            Self::Io(failure) => failure.kind() == std::io::ErrorKind::StorageFull,
            _ => false,
        }
    }

    pub(crate) fn iim_corrupt(message: impl Into<String>) -> Self {
        Self::IimCorrupt(message.into())
    }
}
