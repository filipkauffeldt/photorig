use super::decryption_table::XLAT;

const FIRST_ENCRYPTED_BYTE: usize = 4;
const KEY_SEED: u8 = 0x60;
const D50_SERIAL_KEY: u32 = 0x22;
const SERIAL_KEY_ROW: usize = 0;
const SHUTTER_COUNT_KEY_ROW: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::raw) struct DecryptionKey {
    serial_number: u32,
    shutter_count: u32,
}

impl DecryptionKey {
    pub(in crate::raw) fn new(serial_number: u32, shutter_count: u32) -> Self {
        Self {
            serial_number,
            shutter_count,
        }
    }

    fn serial_byte(self) -> u8 {
        XLAT[SERIAL_KEY_ROW][(self.serial_number & 0xFF) as usize]
    }

    fn count_byte(self) -> u8 {
        let folded = self
            .shutter_count
            .to_le_bytes()
            .iter()
            .fold(0, |folded, byte| folded ^ byte);
        XLAT[SHUTTER_COUNT_KEY_ROW][usize::from(folded)]
    }
}

pub(in crate::raw) fn serial_number_key(serial_text: &str, camera_model: Option<&str>) -> u32 {
    match serial_text.trim().parse::<u32>() {
        Ok(serial_number) => serial_number,
        Err(_) if is_nikon_d50(camera_model) => D50_SERIAL_KEY,
        Err(_) => u32::from(KEY_SEED),
    }
}

fn is_nikon_d50(camera_model: Option<&str>) -> bool {
    camera_model.is_some_and(|model| model.trim_end().ends_with("D50"))
}

pub(in crate::raw) fn decrypt_after_the_version(encrypted: &[u8], key: DecryptionKey) -> Vec<u8> {
    let multiplier = key.serial_byte();
    let mut running_sum = key.count_byte();
    let mut counter = KEY_SEED;
    let mut decrypted = encrypted.to_vec();
    for byte in decrypted.iter_mut().skip(FIRST_ENCRYPTED_BYTE) {
        running_sum = running_sum.wrapping_add(multiplier.wrapping_mul(counter));
        counter = counter.wrapping_add(1);
        *byte ^= running_sum;
    }
    decrypted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypting_twice_gives_the_original_bytes() {
        let key = DecryptionKey::new(6_070_474, 0x0002_418A);
        let original: Vec<u8> = (0..64).collect();

        let there_and_back =
            decrypt_after_the_version(&decrypt_after_the_version(&original, key), key);

        assert_eq!(there_and_back, original);
    }

    #[test]
    fn the_version_bytes_stay_readable() {
        let key = DecryptionKey::new(6_070_474, 0x0002_418A);

        let decrypted = decrypt_after_the_version(b"0801 and what follows", key);

        assert_eq!(&decrypted[..4], b"0801");
        assert_ne!(&decrypted[4..], b" and what follows");
    }

    #[test]
    fn decrypts_a_z_6_lens_data_block_into_the_fields_of_the_adapted_lens() {
        let encrypted = [
            0x30, 0x38, 0x30, 0x31, 0x4D, 0x39, 0x43, 0xD7, 0x67, 0x00, 0x21, 0xFB, 0xD2, 0xDB,
            0x03, 0x5E, 0x1E, 0x3B, 0xA1, 0x74, 0x24, 0x18, 0x5D, 0xF9, 0xE6,
        ];
        let key = DecryptionKey::new(6_070_474, 0x0002_418A);

        let decrypted = decrypt_after_the_version(&encrypted, key);

        assert_eq!(
            &decrypted[4..22],
            [
                0x15, 0x24, 0x84, 0x81, 0xAD, 0x23, 0x40, 0x7F, 0x5E, 0xA2, 0x48, 0x5C, 0x80, 0x24,
                0x24, 0xA4, 0x24, 0x0D
            ]
        );
    }

    #[test]
    fn a_serial_that_is_not_a_number_falls_back_to_the_fixed_keys() {
        assert_eq!(serial_number_key("6070474", Some("NIKON Z 6")), 6_070_474);
        assert_eq!(serial_number_key("NO= 0000", Some("NIKON D50")), 0x22);
        assert_eq!(serial_number_key("NO= 0000", Some("NIKON D200")), 0x60);
        assert_eq!(serial_number_key("", None), 0x60);
    }
}
