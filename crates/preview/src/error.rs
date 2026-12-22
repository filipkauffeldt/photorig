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
    #[error("picture decode failed: {0}")]
    Decode(String),
    #[error("picture is too large to decode: {width}x{height} pixels")]
    ImageTooLarge { width: usize, height: usize },
    #[error("picture is too large to decode: its {width}x{height} pixels are stored in one piece")]
    PictureInOnePiece { width: usize, height: usize },
    #[error("it is not a TIFF, PNG or Photoshop file")]
    UnknownPicture,
    #[error("{0}, which PhotoRig can't open")]
    Unsupported(&'static str),
    #[error("it has no merged picture; save it with Maximize Compatibility on")]
    NoMergedPicture,
    #[error("JPEG encode failed: {0}")]
    Encode(String),
    #[error("the {0} decoder was not compiled in")]
    BackendUnavailable(&'static str),
}
