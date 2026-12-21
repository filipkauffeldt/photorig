use super::*;

fn matrix_profile_of(primaries: Primaries, curve: TransferCurve, description: &str) -> Vec<u8> {
    matrix_profile(&MatrixProfileSpec {
        description,
        primaries,
        white_point: D65_CHROMATICITY,
        curve,
    })
}

fn assert_colorants(found: [Xyz; 3], published: [Xyz; 3]) {
    for (found, published) in found.iter().zip(published) {
        assert!(
            is_close(*found, published, 0.0005),
            "{found:?} vs {published:?}"
        );
    }
}

fn renamed_tag(mut profile: Vec<u8>, from: &[u8; 4], to: &[u8; 4]) -> Vec<u8> {
    let at = profile[PROFILE_HEADER_BYTES..]
        .windows(4)
        .position(|window| window == from)
        .unwrap();
    profile[PROFILE_HEADER_BYTES + at..PROFILE_HEADER_BYTES + at + 4].copy_from_slice(to);
    profile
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
fn an_srgb_profile_is_srgb_whatever_it_is_called() {
    for description in ["sRGB IEC61966-2.1", "My calibrated monitor", ""] {
        let profile = srgb_profile_described_as(description);

        assert!(icc_profile_is_srgb(&profile), "{description:?}");
    }
}

#[test]
fn the_generated_srgb_profile_is_srgb() {
    assert!(icc_profile_is_srgb(&srgb_compatible_profile()));
}

#[test]
fn an_srgb_profile_with_a_sampled_curve_is_srgb() {
    let profile = matrix_profile_of(SRGB_PRIMARIES, TransferCurve::SampledSrgb, "sampled");

    assert!(icc_profile_is_srgb(&profile));
}

#[test]
fn the_adobe_rgb_profile_the_app_generates_is_not_srgb() {
    assert!(!icc_profile_is_srgb(&adobe_rgb_1998_compatible_profile()));
}

#[test]
fn a_profile_called_srgb_with_adobe_rgb_colorants_is_not_srgb() {
    let profile = matrix_profile_of(
        ADOBE_RGB_PRIMARIES,
        TransferCurve::Gamma(563.0 / 256.0),
        "sRGB IEC61966-2.1",
    );

    assert!(!icc_profile_is_srgb(&profile));
}

#[test]
fn srgb_colorants_with_a_plain_gamma_curve_are_not_srgb() {
    let profile = matrix_profile_of(SRGB_PRIMARIES, TransferCurve::Gamma(2.2), "gamma 2.2");

    assert!(!icc_profile_is_srgb(&profile));
}

#[test]
fn a_profile_without_matrix_colorants_is_not_srgb() {
    let profile = renamed_tag(srgb_profile_described_as("lut"), b"rXYZ", b"A2B0");

    assert!(!icc_profile_is_srgb(&profile));
}

#[test]
fn bytes_that_are_not_an_rgb_profile_are_not_srgb() {
    let mut grey = srgb_profile_described_as("grey");
    grey[COLOR_SPACE_OFFSET..COLOR_SPACE_OFFSET + 4].copy_from_slice(b"GRAY");

    assert!(!icc_profile_is_srgb(&grey));
    assert!(!icc_profile_is_srgb(b"not a profile"));
    assert!(!icc_profile_is_srgb(&[]));
}

#[test]
fn a_truncated_profile_is_not_srgb() {
    let profile = srgb_profile_described_as("cut short");

    assert!(!icc_profile_is_srgb(&profile[..profile.len() / 2]));
}

#[test]
fn the_generated_adobe_rgb_profile_is_a_well_formed_icc_profile() {
    let profile = adobe_rgb_1998_compatible_profile();

    assert_eq!(big_endian_u32(&profile, 0), Some(profile.len() as u32));
    assert_eq!(&profile[12..24], b"mntrRGB XYZ ");
    assert_eq!(&profile[36..40], b"acsp");
    assert_eq!(profile.len() % 4, 0);
    let tag_count = big_endian_u32(&profile, 128).unwrap() as usize;
    assert_eq!(tag_count, 9);
    for index in 0..tag_count {
        let entry = 132 + index * 12;
        let offset = big_endian_u32(&profile, entry + 4).unwrap() as usize;
        let length = big_endian_u32(&profile, entry + 8).unwrap() as usize;
        assert_eq!(offset % 4, 0);
        assert!(offset + length <= profile.len());
    }
}

#[test]
fn the_generated_adobe_rgb_profile_has_the_published_gamma_white_point_and_colorants() {
    let profile = adobe_rgb_1998_compatible_profile();

    let reading = read_matrix_profile(&profile).unwrap();

    assert_colorants(
        reading.colorants,
        [
            [0.60974, 0.31111, 0.01947],
            [0.20528, 0.62567, 0.06087],
            [0.14919, 0.06322, 0.74457],
        ],
    );
    assert!(is_close(reading.white_point, [0.9505, 1.0, 1.0890], 0.0002));
    for curve in &reading.curves {
        assert!(matches!(curve, Curve::Gamma(gamma) if *gamma == 563.0 / 256.0));
    }
}

#[test]
fn an_srgb_profile_whose_media_white_is_d50_is_srgb_too() {
    let mut profile = srgb_profile_described_as("D50 white");
    let white = tag_offset(&profile, b"wtpt");
    for (index, component) in D50.iter().enumerate() {
        profile[white + 8 + index * 4..white + 12 + index * 4]
            .copy_from_slice(&fixed16_bytes(*component));
    }

    assert!(icc_profile_is_srgb(&profile));
}

#[test]
fn an_srgb_profile_with_some_other_media_white_is_not_srgb() {
    let mut profile = srgb_profile_described_as("warm white");
    let white = tag_offset(&profile, b"wtpt");
    profile[white + 8..white + 12].copy_from_slice(&fixed16_bytes(1.05));

    assert!(!icc_profile_is_srgb(&profile));
}

fn tag_offset(profile: &[u8], signature: &[u8; 4]) -> usize {
    let entry = profile[PROFILE_HEADER_BYTES..]
        .windows(4)
        .position(|window| window == signature)
        .unwrap()
        + PROFILE_HEADER_BYTES;
    big_endian_u32(profile, entry + 4).unwrap() as usize
}

#[test]
fn the_generated_profile_is_the_same_every_time() {
    assert_eq!(
        adobe_rgb_1998_compatible_profile(),
        adobe_rgb_1998_compatible_profile()
    );
}

#[test]
fn a_profile_claiming_u32_max_tags_finds_none_and_is_not_srgb() {
    let mut profile = vec![0u8; PROFILE_HEADER_BYTES + TAG_COUNT_BYTES];
    profile[COLOR_SPACE_OFFSET..COLOR_SPACE_OFFSET + 4].copy_from_slice(RGB_COLOR_SPACE);
    profile[FILE_SIGNATURE_OFFSET..FILE_SIGNATURE_OFFSET + 4].copy_from_slice(FILE_SIGNATURE);
    profile[PROFILE_HEADER_BYTES..].copy_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(profile.len(), 132);

    assert_eq!(tag_data(&profile, b"rXYZ"), None);
    assert!(!icc_profile_is_srgb(&profile));
}
