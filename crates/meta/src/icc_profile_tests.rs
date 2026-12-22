use super::*;

fn assert_colorants(found: [Xyz; 3], published: [Xyz; 3]) {
    for (found, published) in found.iter().flatten().zip(published.iter().flatten()) {
        assert!(
            (found - published).abs() <= 0.0005,
            "{found} vs {published}"
        );
    }
}

fn big_endian_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
fn srgb_primaries_come_out_as_the_published_d50_colorants() {
    assert_colorants(
        colorants_in_d50(SRGB_PRIMARIES, D65_CHROMATICITY),
        [
            [0.43607, 0.22249, 0.01392],
            [0.38515, 0.71687, 0.09708],
            [0.14307, 0.06061, 0.71410],
        ],
    );
}

#[test]
fn adobe_rgb_primaries_come_out_as_the_published_d50_colorants() {
    assert_colorants(
        colorants_in_d50(ADOBE_RGB_PRIMARIES, D65_CHROMATICITY),
        [
            [0.60974, 0.31111, 0.01947],
            [0.20528, 0.62567, 0.06087],
            [0.14919, 0.06322, 0.74457],
        ],
    );
}

#[test]
fn the_generated_adobe_rgb_profile_is_a_well_formed_icc_profile() {
    let profile = adobe_rgb_1998_compatible_profile();

    assert_eq!(big_endian_u32(&profile, 0), profile.len() as u32);
    assert_eq!(&profile[12..24], b"mntrRGB XYZ ");
    assert_eq!(&profile[36..40], b"acsp");
    assert_eq!(profile.len() % 4, 0);
    let tag_count = big_endian_u32(&profile, 128) as usize;
    assert_eq!(tag_count, 9);
    for index in 0..tag_count {
        let entry = 132 + index * 12;
        let offset = big_endian_u32(&profile, entry + 4) as usize;
        let length = big_endian_u32(&profile, entry + 8) as usize;
        assert_eq!(offset % 4, 0);
        assert!(offset + length <= profile.len());
    }
}

#[test]
fn the_generated_profile_is_the_same_every_time() {
    assert_eq!(
        adobe_rgb_1998_compatible_profile(),
        adobe_rgb_1998_compatible_profile()
    );
}
