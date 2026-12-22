use std::path::PathBuf;

use photorig_preview::RawInfo;

const TOLERANCE: f32 = 0.001;
// Centre x, centre y, width and height as fractions of the picture.
const SAMPLES: [(&str, Option<[f32; 4]>); 19] = [
    ("nef/Z_9_23.69.NEF", Some([0.5941, 0.4471, 0.0352, 0.0587])),
    ("nef/Z_9_33.94.NEF", Some([0.5941, 0.4471, 0.0352, 0.0587])),
    ("nef/Z_f_12.84.NEF", Some([0.4998, 0.5, 0.3074, 0.3601])),
    ("nef/Z6_3_18.65.NEF", Some([0.4998, 0.5, 0.027, 0.0432])),
    ("nef/Z6_3_12.81.NEF", Some([0.4998, 0.5, 0.027, 0.0432])),
    ("nef/Z6_3_8.74.NEF", Some([0.4998, 0.5, 0.0367, 0.0608])),
    ("nef/Z6_3_1x1_7808.NEF", Some([0.4998, 0.5, 0.0404, 0.0432])),
    ("nef/Z6_3_16x9_7809.NEF", Some([0.4998, 0.5, 0.027, 0.0512])),
    (
        "nef/Z50_2_11.86.NEF",
        Some([0.5009, 0.5032, 0.0503, 0.0754]),
    ),
    (
        "nef/Z50_2_1x1_7767.NEF",
        Some([0.5022, 0.5032, 0.0749, 0.0744]),
    ),
    ("nef/Z_7_3x2_2795.NEF", Some([0.5945, 0.5, 0.0354, 0.0589])),
    ("nef/Z_6_3x2_3587.NEF", Some([0.5, 0.2883, 0.0472, 0.0765])),
    ("nef/Z_8_23.25.NEF", None),
    ("nef/Z_8_34.09.NEF", None),
    ("nef/Z5_2_8.3.NEF", None),
    ("nef/D5_28.58.NEF", Some([0.5526, 0.6538, 0.1056, 0.1347])),
    ("nef/D750_17.2.NEF", Some([0.5, 0.5, 0.026, 0.039])),
    ("nef/D6_17.74.NEF", Some([0.6676, 0.5, 0.0248, 0.0372])),
    ("nef/D500_21.0.NEF", Some([0.586, 0.612, 0.02, 0.03])),
];

#[test]
fn reads_the_focus_area_of_every_nikon_sample() {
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
    }
}
