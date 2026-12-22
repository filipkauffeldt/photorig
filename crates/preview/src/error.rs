pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("not a TIFF-based RAW file")]
    NotTiff,
    #[error("damaged file: {0}")]
    Corrupt(&'static str),
    #[error("the CR3 file has no {0} box")]
    MissingBox(&'static str),
    #[error("the CR3 {0} box is cut short")]
    TruncatedBox(&'static str),
    #[error("no embedded preview found")]
    NoPreview,
    #[error("its picture is HEVC (HEIF), which PhotoRig can't open")]
    HevcPicture,
    #[error("JPEG decode failed: {0}")]
    Decode(String),
    #[error("JPEG is too large to decode: {width}x{height} pixels")]
    ImageTooLarge { width: usize, height: usize },
    #[error("JPEG encode failed: {0}")]
    Encode(String),
    #[error("the {0} decoder was not compiled in")]
    BackendUnavailable(&'static str),
}
