use std::path::PathBuf;

use photorig_preview::RawInfo;

const TOLERANCE: f32 = 0.001;
// Centre x, centre y, width and height of the primary area as fractions of the picture.
const SAMPLES: [(&str, Option<[f32; 4]>); 29] = [
    ("cr2/EOS_1D_X_Mark_II_23.56.CR2", None),
    (
        "cr2/EOS_5D_Mark_III_5G4A9394.CR2",
        Some([0.5, 0.5, 0.033, 0.049]),
    ),
    (
        "cr2/EOS_5D_Mark_III_5G4A9395.CR2",
        Some([0.5, 0.5, 0.033, 0.049]),
    ),
    (
        "cr2/EOS_5D_Mark_IV_32.33.CR2",
        Some([0.5, 0.5, 0.0324, 0.0487]),
    ),
    (
        "cr3/Canon_EOS_R5_CRAW_ISO_100_nocrop_nodual.CR3",
        Some([0.5569, 0.4085, 0.0352, 0.0527]),
    ),
    (
        "cr3/Canon_EOS_R5_RAW_ISO_100_nocrop_nodual.CR3",
        Some([0.5569, 0.4085, 0.0352, 0.0527]),
    ),
    ("cr3/Canon_EOS_R6_CRAW_ISO_100_crop_nodual.CR3", None),
    ("cr3/Canon_EOS_R6_RAW_ISO_100_nocrop_nodual.CR3", None),
    (
        "cr3/Canon_EOS_R7_443A0157.CR3",
        Some([0.453, 0.5328, 0.278, 0.3543]),
    ),
    (
        "cr3/Canon_EOS_R_CRAW_ISO_100.CR3",
        Some([0.4485, 0.5145, 0.0696, 0.0984]),
    ),
    (
        "cr3/Canon_EOS_R_RAW_ISO_100.CR3",
        Some([0.4402, 0.4975, 0.0696, 0.0984]),
    ),
    ("cr3/EOS_1D_X_Mark_III_20.3.CR3", None),
    (
        "cr3/EOS_R3_30.8.CR3",
        Some([0.5155, 0.4973, 0.0718, 0.1077]),
    ),
    ("cr3/EOS_R6_Mark_III_16.31.CR3", None),
    ("cr3/EOS_R6_Mark_III_33.01.CR3", None),
    (
        "cr3/EOS_R6_Mark_II_15.71.CR3",
        Some([0.764, 0.5365, 0.0217, 0.0328]),
    ),
    (
        "cr3/EOS_R6_Mark_II_24.21.CR3",
        Some([0.764, 0.573, 0.0217, 0.0328]),
    ),
    (
        "arw/ILCE-7M4_DSC06677_FullFrame-Raw-Compressed.ARW",
        Some([0.5, 0.4688, 0.0499, 0.0751]),
    ),
    (
        "arw/ILCE-7M4_DSC06681_APS-C-Raw-Compressed.ARW",
        Some([0.4937, 0.4935, 0.0499, 0.0752]),
    ),
    ("arw/ILCE_1M2_21.7.ARW", None),
    ("arw/ILCE_1M2_50.96.ARW", None),
    ("arw/ILCE_1_60.29.ARW", Some([0.5, 0.5, 0.1187, 0.1583])),
    ("arw/ILCE_7M3_24.44.ARW", Some([0.5, 0.5, 0.05, 0.075])),
    ("arw/ILCE_7M5_22.16.ARW", Some([0.5, 0.5, 0.1063, 0.1271])),
    (
        "arw/ILCE_7RM5_30.48.ARW",
        Some([0.4109, 0.6332, 0.022, 0.0334]),
    ),
    (
        "arw/ILCE_7SM3_14.75.ARW",
        Some([0.5, 0.4167, 0.0217, 0.0332]),
    ),
    (
        "arw/ILCE_9M2_23.78.ARW",
        Some([0.5155, 0.3852, 0.05, 0.075]),
    ),
    ("arw/ILCE_9M3_16.95.ARW", None),
    ("arw/ILCE_9M3_27.73.ARW", None),
];
// Every other sample has the primary area only.
const OTHER_AREAS: [(&str, usize); 2] = [
    ("cr3/EOS_R6_Mark_II_15.71.CR3", 61),
    ("cr3/EOS_R6_Mark_II_24.21.CR3", 51),
];

#[test]
fn reads_the_focus_area_of_every_canon_and_sony_sample() {
    let Some(directory) = std::env::var_os("PHOTORIG_RAW_SAMPLES").map(PathBuf::from) else {
        return;
    };
    for (path, expected) in SAMPLES {
        let Ok(file_bytes) = std::fs::read(directory.join(path)) else {
            eprintln!("{path} is missing; skipping it");
            continue;
        };
        let focus = RawInfo::from_bytes(&file_bytes).unwrap().focus;

        let area = focus
            .primary
            .map(|area| [area.center_x, area.center_y, area.width, area.height]);
        assert_eq!(area.is_some(), expected.is_some(), "{path}");
        for (actual, expected) in area.iter().flatten().zip(expected.iter().flatten()) {
            assert!((actual - expected).abs() < TOLERANCE, "{path}: {area:?}");
        }
        let expected_others = OTHER_AREAS
            .iter()
            .find(|(name, _)| *name == path)
            .map_or(0, |&(_, count)| count);
        assert_eq!(focus.others.len(), expected_others, "{path}");
    }
}
