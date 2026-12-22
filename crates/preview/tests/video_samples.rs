use std::fs::File;
use std::path::PathBuf;

use photorig_preview::MovieInfo;

// Openly licensed clips; the values are what ExifTool reads from them.
const CLIPS: &[(&str, u128, Option<&str>, &str)] = &[
    (
        "canon-550D.MOV",
        29_120,
        Some("Canon EOS 550D"),
        "2010-08-19T13:00:08",
    ),
    (
        "canon-650D.MOV",
        9_843,
        Some("Canon EOS REBEL T4i"),
        "2013-01-05T18:41:23.620",
    ),
    ("canon-MVI_4700.MOV", 15_715, None, "2011-11-01T10:48:39"),
    (
        "fujifilm-DSCF1605.MOV",
        9_890,
        Some("FinePix HS50EXR"),
        "2014-08-30T22:49:05",
    ),
    (
        "fujifilm-DSCF2856.MOV",
        16_016,
        Some("FinePix S9400W S9450W"),
        "2016-08-26T20:06:44",
    ),
    (
        "fujifilm-DSCF7281.MOV",
        34_034,
        Some("X100S"),
        "2014-09-25T13:49:24",
    ),
    (
        "nikon-DSCN5237.MOV",
        15_015,
        Some("COOLPIX AW100"),
        "2018-08-02T21:20:43",
    ),
    (
        "nikon-DSCN5596.MP4",
        274_274,
        Some("COOLPIX P1000"),
        "2024-03-16T17:46:11",
    ),
    (
        "nikon-DSCN6907.MP4",
        398_398,
        Some("COOLPIX P1000"),
        "2024-12-13T16:07:11",
    ),
    (
        "nikon-DSC_0104.MOV",
        21_396,
        Some("NIKON D3100"),
        "2014-05-09T16:41:53",
    ),
    (
        "nikon-DSC_0115.MOV",
        53_803,
        Some("NIKON D3100"),
        "2016-06-01T15:50:23",
    ),
    (
        "nikon-DSC_0486.MOV",
        18_268,
        Some("NIKON D3100"),
        "2014-03-05T12:25:45",
    ),
    (
        "nikon-DSC_1466.MOV",
        30_497,
        Some("NIKON 1 V1"),
        "2011-10-30T08:18:31",
    ),
    (
        "nikon-woodpecker.MOV",
        35_035,
        Some("COOLPIX P900"),
        "2018-09-23T13:35:31",
    ),
    (
        "panasonic-P1460274.MP4",
        79_079,
        Some("DMC-GH4"),
        "2015-11-05T01:39:37.080",
    ),
    (
        "panasonic-stonechat.MP4",
        7_680,
        Some("DMC-TZ40"),
        "2017-05-23T10:10:28",
    ),
];

#[test]
fn reads_the_length_camera_and_time_of_every_video_sample() {
    let Some(folder) = std::env::var_os("PHOTORIG_VIDEO_SAMPLES").map(PathBuf::from) else {
        return;
    };
    let mut wrong = Vec::new();
    for &(name, milliseconds, model, clock) in CLIPS {
        let Ok(mut file) = File::open(folder.join(name)) else {
            eprintln!("{name} is missing; skipping it");
            continue;
        };
        let info = MovieInfo::from_reader(&mut file).unwrap();
        let read = (
            info.duration.map(|duration| duration.as_millis()),
            info.camera.model.as_deref(),
            info.capture_time(),
        );
        let expected = (Some(milliseconds), model, clock.parse().ok());
        if read != expected {
            wrong.push(format!("{name}: read {read:?}, expected {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
