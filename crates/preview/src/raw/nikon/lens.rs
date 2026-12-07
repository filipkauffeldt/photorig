use super::decryption::{DecryptionKey, decrypt_after_the_version, serial_number_key};
use super::lens_table::{F_MOUNT_LENSES, Z_MOUNT_LENSES};
use crate::Result;
use crate::raw::{MakerNote, tag};
use crate::tiff::{Ifd, Source, Tiff};

const LONGEST_LENS_DATA: u64 = 1024;
const VERSION_LENGTH: usize = 4;
const F_MOUNT_KEY_FIELDS: usize = 7;
const Z_ADAPTED_F_LENS_FIRST_FIELD: usize = 0x0D;
const Z_ADAPTED_F_LENS_BYTES: std::ops::Range<usize> = 0x04..0x14;
const Z_LENS_BYTES: std::ops::Range<usize> = 0x30..0x40;
const Z_LENS_ID_POSITION: usize = 0x30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LensDataLayout {
    FMount { first_field: usize },
    ZMount,
}

pub(in crate::raw) fn read_lens(
    source: &mut impl Source,
    tiff: Tiff,
    exif_ifd: Option<&Ifd>,
    maker_note: Option<&MakerNote>,
    camera_model: Option<&str>,
) -> Result<Option<String>> {
    let exif_lens_model = match exif_ifd {
        Some(exif_ifd) => tiff.read_text(source, exif_ifd, tag::LENS_MODEL)?,
        None => None,
    };
    if exif_lens_model.is_some() {
        return Ok(exif_lens_model);
    }
    let Some(note) = maker_note else {
        return Ok(None);
    };
    match read_lens_named_by_lens_data(source, note, camera_model)? {
        Some(lens_name) => Ok(Some(lens_name)),
        None => read_lens_range(source, note),
    }
}

fn read_lens_named_by_lens_data(
    source: &mut impl Source,
    note: &MakerNote,
    camera_model: Option<&str>,
) -> Result<Option<String>> {
    let Some(stored) =
        note.tiff
            .read_bytes(source, &note.ifd, tag::NIKON_LENS_DATA, LONGEST_LENS_DATA)?
    else {
        return Ok(None);
    };
    let lens_type = note
        .tiff
        .first_unsigned_value(source, &note.ifd, tag::NIKON_LENS_TYPE)?
        .and_then(|lens_type| u8::try_from(lens_type).ok());
    let lens_data = match is_encrypted(&stored) {
        false => stored,
        true => match read_decryption_key(source, note, camera_model)? {
            Some(key) => decrypt_after_the_version(&stored, key),
            None => return Ok(None),
        },
    };
    Ok(lens_name_in_lens_data(&lens_data, lens_type).map(str::to_owned))
}

fn read_decryption_key(
    source: &mut impl Source,
    note: &MakerNote,
    camera_model: Option<&str>,
) -> Result<Option<DecryptionKey>> {
    let serial_text = note.tiff.read_text(source, &note.ifd, tag::NIKON_SERIAL)?;
    let shutter_count =
        note.tiff
            .first_unsigned_value(source, &note.ifd, tag::NIKON_SHUTTER_COUNT)?;
    Ok(match (serial_text, shutter_count) {
        (Some(serial_text), Some(shutter_count)) => Some(DecryptionKey::new(
            serial_number_key(&serial_text, camera_model),
            shutter_count,
        )),
        _ => None,
    })
}

fn is_encrypted(lens_data: &[u8]) -> bool {
    lens_data.starts_with(b"02") || lens_data.starts_with(b"08")
}

fn layout_of(version: &[u8]) -> Option<LensDataLayout> {
    match version {
        b"0100" => Some(LensDataLayout::FMount { first_field: 0x06 }),
        b"0101" | b"0201" | b"0202" | b"0203" => Some(LensDataLayout::FMount { first_field: 0x0B }),
        b"0204" => Some(LensDataLayout::FMount { first_field: 0x0C }),
        b"0800" | b"0801" | b"0802" => Some(LensDataLayout::ZMount),
        _ => None,
    }
}

fn lens_name_in_lens_data(lens_data: &[u8], lens_type: Option<u8>) -> Option<&'static str> {
    match layout_of(lens_data.get(..VERSION_LENGTH)?)? {
        LensDataLayout::FMount { first_field } => {
            f_mount_lens_name(lens_data, first_field, lens_type?)
        }
        LensDataLayout::ZMount => z_mount_lens_name(lens_data)
            .or_else(|| z_adapted_f_mount_lens_name(lens_data, lens_type?)),
    }
}

fn z_mount_lens_name(lens_data: &[u8]) -> Option<&'static str> {
    if !has_any_data(lens_data, Z_LENS_BYTES) {
        return None;
    }
    let id_bytes = lens_data.get(Z_LENS_ID_POSITION..Z_LENS_ID_POSITION + 2)?;
    let lens_id = u16::from_le_bytes([id_bytes[0], id_bytes[1]]);
    let position = Z_MOUNT_LENSES
        .binary_search_by_key(&lens_id, |(known_id, _)| *known_id)
        .ok()?;
    Some(Z_MOUNT_LENSES[position].1)
}

fn z_adapted_f_mount_lens_name(lens_data: &[u8], lens_type: u8) -> Option<&'static str> {
    if !has_any_data(lens_data, Z_ADAPTED_F_LENS_BYTES) {
        return None;
    }
    f_mount_lens_name(lens_data, Z_ADAPTED_F_LENS_FIRST_FIELD, lens_type)
}

fn has_any_data(lens_data: &[u8], bytes: std::ops::Range<usize>) -> bool {
    lens_data
        .get(bytes)
        .is_some_and(|bytes| bytes.iter().any(|&byte| byte != 0))
}

fn f_mount_lens_name(lens_data: &[u8], first_field: usize, lens_type: u8) -> Option<&'static str> {
    let fields = lens_data.get(first_field..first_field + F_MOUNT_KEY_FIELDS)?;
    let mut key = [0; F_MOUNT_KEY_FIELDS + 1];
    key[..F_MOUNT_KEY_FIELDS].copy_from_slice(fields);
    key[F_MOUNT_KEY_FIELDS] = lens_type;
    let position = F_MOUNT_LENSES
        .binary_search_by_key(&key, |(known_key, _)| *known_key)
        .ok()?;
    Some(F_MOUNT_LENSES[position].1)
}

fn read_lens_range(source: &mut impl Source, note: &MakerNote) -> Result<Option<String>> {
    let lens_info = note
        .tiff
        .read_rationals(source, &note.ifd, tag::NIKON_LENS_INFO)?;
    Ok(lens_info.and_then(|values| describe_lens_info(&values)))
}

fn describe_lens_info(values: &[f64]) -> Option<String> {
    let &[
        shortest_focal,
        longest_focal,
        widest_aperture,
        narrowest_aperture,
    ] = values
    else {
        return None;
    };
    let plausible = [
        shortest_focal,
        longest_focal,
        widest_aperture,
        narrowest_aperture,
    ]
    .iter()
    .all(|value| value.is_finite() && *value > 0.0);
    if !plausible {
        return None;
    }
    let focal = match shortest_focal == longest_focal {
        true => format!("{}mm", compact_number(shortest_focal)),
        false => format!(
            "{}-{}mm",
            compact_number(shortest_focal),
            compact_number(longest_focal)
        ),
    };
    let aperture = match widest_aperture == narrowest_aperture {
        true => format!("f/{}", compact_number(widest_aperture)),
        false => format!(
            "f/{}-{}",
            compact_number(widest_aperture),
            compact_number(narrowest_aperture)
        ),
    };
    Some(format!("{focal} {aperture}"))
}

fn compact_number(value: f64) -> String {
    let one_decimal = format!("{value:.1}");
    one_decimal
        .strip_suffix(".0")
        .map_or(one_decimal.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lens_data(version: &[u8; 4], total_length: usize) -> Vec<u8> {
        let mut data = vec![0; total_length];
        data[..4].copy_from_slice(version);
        data
    }

    #[test]
    fn names_an_f_mount_lens_from_the_fields_of_a_d750_era_lens_data_block() {
        let mut data = lens_data(b"0204", 0x20);
        data[0x0C..0x13].copy_from_slice(&[0x93, 0x48, 0x37, 0x5C, 0x24, 0x24, 0x95]);

        let name = lens_name_in_lens_data(&data, Some(0x06));

        assert_eq!(name, Some("AF-S Zoom-Nikkor 24-70mm f/2.8G ED"));
    }

    #[test]
    fn reads_the_unencrypted_layouts_of_older_bodies_at_their_own_offsets() {
        let mut older = lens_data(b"0100", 0x10);
        older[0x06..0x0D].copy_from_slice(&[0x01, 0x58, 0x50, 0x50, 0x14, 0x14, 0x02]);
        let mut early_encrypted = lens_data(b"0201", 0x20);
        early_encrypted[0x0B..0x12].copy_from_slice(&[0x01, 0x58, 0x50, 0x50, 0x14, 0x14, 0x02]);

        assert_eq!(
            lens_name_in_lens_data(&older, Some(0x00)),
            Some("AF Nikkor 50mm f/1.8")
        );
        assert_eq!(
            lens_name_in_lens_data(&early_encrypted, Some(0x00)),
            Some("AF Nikkor 50mm f/1.8")
        );
    }

    #[test]
    fn names_a_native_z_lens_by_its_id() {
        let mut data = lens_data(b"0801", 0x60);
        data[Z_LENS_ID_POSITION..Z_LENS_ID_POSITION + 2].copy_from_slice(&13u16.to_le_bytes());

        let name = lens_name_in_lens_data(&data, Some(0x00));

        assert_eq!(name, Some("Nikkor Z 24-70mm f/2.8 S"));
    }

    #[test]
    fn names_an_f_mount_lens_on_the_ftz_adapter_from_the_old_fields() {
        let mut data = lens_data(b"0801", 0x60);
        data[0x0D..0x14].copy_from_slice(&[0xA2, 0x48, 0x5C, 0x80, 0x24, 0x24, 0xA4]);

        let name = lens_name_in_lens_data(&data, Some(0x0E));

        assert!(
            name.is_some_and(|name| name.contains("70-200mm f/2.8")),
            "{name:?}"
        );
    }

    #[test]
    fn an_unknown_lens_has_no_name() {
        let mut data = lens_data(b"0204", 0x20);
        data[0x0C..0x13].copy_from_slice(&[0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE, 0xEE]);

        assert_eq!(lens_name_in_lens_data(&data, Some(0x06)), None);
        assert_eq!(
            lens_name_in_lens_data(&lens_data(b"0999", 0x20), Some(0)),
            None
        );
        assert_eq!(lens_name_in_lens_data(b"02", Some(0)), None);
    }

    #[test]
    fn only_the_versions_nikon_encrypts_are_decrypted() {
        assert!(!is_encrypted(b"0100"));
        assert!(!is_encrypted(b"0101"));
        assert!(is_encrypted(b"0204"));
        assert!(is_encrypted(b"0801"));
    }

    #[test]
    fn the_lens_tables_are_sorted_for_binary_search() {
        assert!(F_MOUNT_LENSES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert!(Z_MOUNT_LENSES.windows(2).all(|pair| pair[0].0 < pair[1].0));
    }
}
