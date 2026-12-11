use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum SavedPath {
    Text(String),
    Bytes { bytes: String },
    Wide { wide: Vec<u16> },
}

pub(crate) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    saved_form_of(path).serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    let saved = SavedPath::deserialize(deserializer)?;
    path_from_saved_form(saved).map_err(de::Error::custom)
}

pub(crate) mod option {
    use std::path::PathBuf;

    use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

    use super::{SavedPath, path_from_saved_form, saved_form_of};

    pub(crate) fn serialize<S: Serializer>(
        path: &Option<PathBuf>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        path.as_deref().map(saved_form_of).serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<PathBuf>, D::Error> {
        Option::<SavedPath>::deserialize(deserializer)?
            .map(path_from_saved_form)
            .transpose()
            .map_err(de::Error::custom)
    }
}

pub(crate) mod list {
    use std::path::PathBuf;

    use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

    use super::{SavedPath, path_from_saved_form, saved_form_of};

    pub(crate) fn serialize<S: Serializer>(
        paths: &[PathBuf],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let saved: Vec<SavedPath> = paths.iter().map(|path| saved_form_of(path)).collect();
        saved.serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<PathBuf>, D::Error> {
        Vec::<SavedPath>::deserialize(deserializer)?
            .into_iter()
            .map(path_from_saved_form)
            .collect::<Result<_, _>>()
            .map_err(de::Error::custom)
    }
}

fn saved_form_of(path: &Path) -> SavedPath {
    match path.to_str() {
        Some(text) => SavedPath::Text(text.to_owned()),
        None => saved_form_of_non_utf8(path),
    }
}

#[cfg(unix)]
fn saved_form_of_non_utf8(path: &Path) -> SavedPath {
    use std::os::unix::ffi::OsStrExt;

    SavedPath::Bytes {
        bytes: hexadecimal_of(path.as_os_str().as_bytes()),
    }
}

#[cfg(windows)]
fn saved_form_of_non_utf8(path: &Path) -> SavedPath {
    use std::os::windows::ffi::OsStrExt;

    SavedPath::Wide {
        wide: path.as_os_str().encode_wide().collect(),
    }
}

#[cfg(not(any(unix, windows)))]
fn saved_form_of_non_utf8(path: &Path) -> SavedPath {
    SavedPath::Text(path.to_string_lossy().into_owned())
}

fn path_from_saved_form(saved: SavedPath) -> Result<PathBuf, String> {
    match saved {
        SavedPath::Text(text) => Ok(PathBuf::from(text)),
        SavedPath::Bytes { bytes } => path_from_bytes(hexadecimal_to_bytes(&bytes)?),
        SavedPath::Wide { wide } => Ok(path_from_wide_units(wide)),
    }
}

#[cfg(unix)]
fn path_from_bytes(bytes: Vec<u8>) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStringExt;

    Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: Vec<u8>) -> Result<PathBuf, String> {
    Ok(PathBuf::from(String::from_utf8_lossy(&bytes).into_owned()))
}

#[cfg(windows)]
fn path_from_wide_units(wide: Vec<u16>) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;

    PathBuf::from(std::ffi::OsString::from_wide(&wide))
}

#[cfg(not(windows))]
fn path_from_wide_units(wide: Vec<u16>) -> PathBuf {
    PathBuf::from(String::from_utf16_lossy(&wide))
}

#[cfg(any(unix, test))]
fn hexadecimal_of(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hexadecimal_to_bytes(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err(format!("{text:?} is not a hexadecimal byte string"));
    }
    (0..text.len())
        .step_by(2)
        .map(|start| u8::from_str_radix(&text[start..start + 2], 16))
        .collect::<Result<_, _>>()
        .map_err(|_| format!("{text:?} is not a hexadecimal byte string"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Holder {
        #[serde(with = "super")]
        one: PathBuf,
        #[serde(
            default,
            with = "super::option",
            skip_serializing_if = "Option::is_none"
        )]
        maybe: Option<PathBuf>,
        #[serde(with = "super::list")]
        many: Vec<PathBuf>,
    }

    #[test]
    fn a_utf8_path_is_written_as_a_plain_string() {
        let holder = Holder {
            one: PathBuf::from("/photos/a.NEF"),
            maybe: Some(PathBuf::from("/photos/b")),
            many: vec![PathBuf::from("/c"), PathBuf::from("/d")],
        };

        let text = toml::to_string(&holder).unwrap();

        assert_eq!(
            text,
            "one = \"/photos/a.NEF\"\nmaybe = \"/photos/b\"\nmany = [\"/c\", \"/d\"]\n"
        );
        assert_eq!(toml::from_str::<Holder>(&text).unwrap(), holder);
    }

    #[test]
    fn a_missing_optional_path_reads_back_as_none() {
        let read: Holder = toml::from_str("one = \"/a\"\nmany = []\n").unwrap();

        assert_eq!(read.maybe, None);
    }

    #[test]
    fn a_malformed_byte_string_is_rejected() {
        let failure = toml::from_str::<Holder>("one = { bytes = \"zz\" }\nmany = []\n");

        assert!(failure.is_err());
    }

    #[test]
    fn hexadecimal_round_trips_every_byte_value() {
        let every_byte: Vec<u8> = (0..=255).collect();

        let text = hexadecimal_of(&every_byte);

        assert_eq!(hexadecimal_to_bytes(&text).unwrap(), every_byte);
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_path_reads_back_with_the_same_bytes() {
        use std::os::unix::ffi::OsStringExt;

        let awkward = PathBuf::from(std::ffi::OsString::from_vec(
            b"/photos/caf\xe9/\xff".to_vec(),
        ));
        let holder = Holder {
            one: awkward.clone(),
            maybe: Some(awkward.clone()),
            many: vec![PathBuf::from("/plain"), awkward],
        };

        let text = toml::to_string(&holder).unwrap();

        assert_eq!(toml::from_str::<Holder>(&text).unwrap(), holder);
    }
}
