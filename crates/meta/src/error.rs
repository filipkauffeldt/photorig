pub type Result<T> = std::result::Result<T, MetaError>;

#[derive(Debug, thiserror::Error)]
pub enum MetaError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("cannot parse the XMP: {0}")]
    XmpParse(String),
    #[error("cannot parse the XMP: elements are nested deeper than {limit} levels")]
    XmpNestedTooDeeply { limit: usize },
    #[error("not a JPEG: {path}")]
    NotJpeg { path: String },
    #[error("damaged JPEG: {0}")]
    JpegCorrupt(String),
    #[error(
        "the XMP packet is {packet_bytes} bytes, more than the {limit_bytes} bytes a JPEG can hold in one standard XMP segment"
    )]
    XmpPacketTooLargeForJpeg {
        packet_bytes: usize,
        limit_bytes: usize,
    },
    #[error(
        "a JPEG segment ({marker:#04x}) of {payload_bytes} bytes is more than the {limit_bytes} bytes the format allows"
    )]
    JpegSegmentTooLarge {
        marker: u8,
        payload_bytes: usize,
        limit_bytes: usize,
    },
    #[error(
        "the ICC profile is {profile_bytes} bytes, more than the {limit_bytes} bytes a JPEG can hold"
    )]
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
    #[error("unknown metadata field {name}")]
    UnknownField { name: String },
    #[error("metadata file not found: {path}")]
    MetadataMissing { path: String },
}

impl MetaError {
    pub(crate) fn jpeg_corrupt(message: impl Into<String>) -> Self {
        Self::JpegCorrupt(message.into())
    }

    pub(crate) fn iim_corrupt(message: impl Into<String>) -> Self {
        Self::IimCorrupt(message.into())
    }
}
