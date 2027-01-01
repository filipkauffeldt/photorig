use std::fs::File;
use std::path::PathBuf;

use photorig_preview::{
    CaptureHeader, PreviewFormat, PreviewKind, RawFile, RawInfo, SCREEN_EDGE, THUMBNAIL_EDGE,
};

struct KnownSample {
    path: &'static str,
    model: &'static str,
    capture_time: &'static str,
    pixel_size: (u32, u32),
}

const fn sample(
    path: &'static str,
    model: &'static str,
    capture_time: &'static str,
    pixel_size: (u32, u32),
) -> KnownSample {
    KnownSample {
        path,
        model,
        capture_time,
        pixel_size,
    }
}

const KNOWN_SAMPLES: [KnownSample; 32] = [
    sample(
        "arw/ILCE-7M4_DSC06677_FullFrame-Raw-Compressed.ARW",
        "ILCE-7M4",
        "2023-10-19 16:15:24.428",
        (7008, 4672),
    ),
    sample(
        "arw/ILCE-7M4_DSC06681_APS-C-Raw-Compressed.ARW",
        "ILCE-7M4",
        "2023-10-19 16:18:54.794",
        (4608, 3072),
    ),
    sample(
        "cr2/EOS_5D_Mark_III_5G4A9394.CR2",
        "Canon EOS 5D Mark III",
        "2017-01-05 13:52:55.960",
        (5760, 3840),
    ),
    sample(
        "cr2/EOS_5D_Mark_III_5G4A9395.CR2",
        "Canon EOS 5D Mark III",
        "2017-01-05 13:53:29.750",
        (3960, 2640),
    ),
    sample(
        "cr3/Canon_EOS_R5_CRAW_ISO_100_nocrop_nodual.CR3",
        "Canon EOS R5",
        "2021-05-15 13:04:45.240",
        (8192, 5464),
    ),
    sample(
        "cr3/Canon_EOS_R5_RAW_ISO_100_nocrop_nodual.CR3",
        "Canon EOS R5",
        "2021-05-15 13:02:02.010",
        (8192, 5464),
    ),
    sample(
        "cr3/Canon_EOS_R6_CRAW_ISO_100_crop_nodual.CR3",
        "Canon EOS R6",
        "2021-05-12 12:21:21.920",
        (3408, 2272),
    ),
    sample(
        "cr3/Canon_EOS_R6_RAW_ISO_100_nocrop_nodual.CR3",
        "Canon EOS R6",
        "2021-05-12 12:16:33.060",
        (5472, 3648),
    ),
    sample(
        "cr3/Canon_EOS_R7_443A0157.CR3",
        "Canon EOS R7",
        "2022-06-26 10:44:44.070",
        (6960, 4640),
    ),
    sample(
        "cr3/Canon_EOS_R_CRAW_ISO_100.CR3",
        "Canon EOS R",
        "2021-05-10 16:02:58.490",
        (6720, 4480),
    ),
    sample(
        "cr3/Canon_EOS_R_RAW_ISO_100.CR3",
        "Canon EOS R",
        "2021-05-10 15:58:48.050",
        (6720, 4480),
    ),
    sample(
        "dng/iPhone_12_Pro_IMG_1361.DNG",
        "iPhone 12 Pro",
        "2020-12-29 14:24:45.700",
        (4032, 3024),
    ),
    sample(
        "dng/K-3_IMGP6916.DNG",
        "PENTAX K-3",
        "2017-02-07 20:16:49",
        (6016, 4000),
    ),
    sample(
        "dng/Pixel_7_Pro_PXL_20221204_063131635.dng",
        "Pixel 7 Pro",
        "2022-12-04 16:31:31.682399",
        (3866, 2908),
    ),
    sample(
        "nrw/COOLPIX_P1000_DSCN1113.NRW",
        "COOLPIX P1000",
        "2019-07-07 05:25:06",
        (4608, 3456),
    ),
    sample(
        "nrw/Coolpix_P7800_DSCN2039.NRW",
        "COOLPIX P7800",
        "2017-05-20 11:55:14",
        (4000, 3000),
    ),
    sample(
        "orf/E-M1MarkII_Olympus_EM1mk2_Standard_20MP.ORF",
        "E-M1MarkII",
        "2017-11-30 20:21:49",
        (5184, 3888),
    ),
    sample(
        "orf/E-M1MarkIII__3160531.ORF",
        "E-M1MarkIII",
        "2020-03-16 14:50:08",
        (5184, 3888),
    ),
    sample(
        "pef/K-3_IMGP6917.PEF",
        "PENTAX K-3",
        "2017-02-07 20:17:17",
        (6016, 4000),
    ),
    sample(
        "pef/K-3_Mark_III_IMGP9854.PEF",
        "PENTAX K-3 Mark III",
        "2022-08-03 20:56:05.750",
        (6192, 4128),
    ),
    sample(
        "raf/GFX50S_II_32.92.RAF",
        "GFX50S II",
        "2021-12-13 13:27:00",
        (8256, 6192),
    ),
    sample(
        "raf/X100VI_28.47.RAF",
        "X100VI",
        "2024-03-02 17:00:51.170",
        (7728, 5152),
    ),
    sample(
        "raf/X_H2S_29.38.RAF",
        "X-H2S",
        "2022-10-05 15:43:44",
        (6240, 4160),
    ),
    sample(
        "raf/X_T1_32.24.RAF",
        "X-T1",
        "2017-12-29 11:09:16",
        (4896, 3264),
    ),
    sample(
        "raf/X_T2_22.26.RAF",
        "X-T2",
        "2017-01-14 17:43:41",
        (6000, 4000),
    ),
    sample(
        "raf/X_T3_26.05.RAF",
        "X-T3",
        "2018-09-25 16:54:12",
        (6240, 4160),
    ),
    sample(
        "raf/X_T5_24.54.RAF",
        "X-T5",
        "2024-01-29 12:34:55",
        (6000, 4000),
    ),
    sample(
        "raf/X_T5_26.74.RAF",
        "X-T5",
        "2022-11-20 15:38:58",
        (7728, 5152),
    ),
    sample(
        "rw2/DC-GH5__T012014.RW2",
        "DC-GH5",
        "2017-06-13 16:06:42.687",
        (5184, 3888),
    ),
    sample(
        "rw2/DC-S5_P1047510.RW2",
        "DC-S5",
        "2023-01-24 11:40:48.295",
        (6000, 4000),
    ),
    sample(
        "srw/NX1_2016-07-23-142101_sam_9364.srw",
        "NX1",
        "2016-07-23 14:21:01",
        (6480, 4320),
    ),
    sample(
        "srw/NX500_SAM_2927.SRW",
        "NX500",
        "2015-02-03 20:06:19",
        (6480, 4320),
    ),
];

fn raw_sample_directory() -> Option<PathBuf> {
    let directory = PathBuf::from(std::env::var_os("PHOTORIG_RAW_SAMPLES")?);
    directory.is_dir().then_some(directory)
}

fn present_samples() -> Vec<(PathBuf, &'static KnownSample)> {
    let Some(directory) = raw_sample_directory() else {
        eprintln!("no raw samples; skipping");
        return Vec::new();
    };
    KNOWN_SAMPLES
        .iter()
        .map(|known| (directory.join(known.path), known))
        .filter(|(path, known)| {
            let present = path.is_file();
            if !present {
                eprintln!("{} is missing; skipping it", known.path);
            }
            present
        })
        .collect()
}

fn full_jpeg_long_edge(info: &RawInfo) -> u32 {
    info.full_jpeg()
        .map(|full| full.long_edge())
        .expect("every sample carries a JPEG preview")
}

#[test]
fn reads_capture_time_camera_and_pixel_size_from_every_raw_sample() {
    for (path, known) in present_samples() {
        let info = RawInfo::from_bytes(&std::fs::read(&path).unwrap()).unwrap();

        let capture_time = info
            .capture_time
            .map(|time| time.format("%Y-%m-%d %H:%M:%S%.f").to_string());
        assert_eq!(
            capture_time.as_deref(),
            Some(known.capture_time),
            "{}",
            known.path
        );
        assert_eq!(
            info.camera.model.as_deref(),
            Some(known.model),
            "{}",
            known.path
        );
        assert!(info.camera_make.is_some(), "{}", known.path);
        assert_eq!(info.pixel_size, Some(known.pixel_size), "{}", known.path);
        assert!(info.shooting.shutter_seconds.is_some(), "{}", known.path);
        assert!(info.shooting.f_number.is_some(), "{}", known.path);
    }
}

#[test]
fn the_capture_header_of_every_raw_sample_agrees_with_its_whole_header() {
    for (path, known) in present_samples() {
        let whole = RawFile::open(&path).unwrap().info;

        let capture = CaptureHeader::from_reader(&mut File::open(&path).unwrap()).unwrap();

        let agreeing = CaptureHeader {
            capture_time: whole.capture_time,
            camera: whole.camera,
            orientation: whole.orientation,
            shooting: whole.shooting,
            in_camera_rating: whole.in_camera_rating,
            may_be_framed: capture.may_be_framed,
        };
        assert_eq!(capture, agreeing, "{}", known.path);
        assert!(
            capture.may_be_framed || whole.framing.is_none(),
            "{}",
            known.path
        );
    }
}

#[test]
fn decodes_an_upright_preview_from_every_raw_sample() {
    for (path, known) in present_samples() {
        let mut raw_file = RawFile::open(&path).unwrap();
        let info = raw_file.info.clone();
        assert_eq!(
            info,
            RawInfo::from_bytes(&std::fs::read(&path).unwrap()).unwrap(),
            "{}",
            known.path
        );
        assert_eq!(
            info.preview_for(THUMBNAIL_EDGE)
                .map(|preview| preview.format),
            Some(PreviewFormat::Jpeg),
            "{}",
            known.path
        );

        for long_edge in [THUMBNAIL_EDGE, SCREEN_EDGE] {
            let rendered = raw_file.render(long_edge).unwrap();
            let expected_edge = long_edge.min(full_jpeg_long_edge(&info));
            assert_eq!(
                rendered.width.max(rendered.height),
                expected_edge,
                "{}",
                known.path
            );
            let is_portrait = info.orientation.swaps_dimensions();
            assert_eq!(
                rendered.height > rendered.width,
                is_portrait,
                "{}",
                known.path
            );
        }
    }
}

#[test]
fn finds_the_thumbnail_the_preview_and_a_full_size_jpeg_in_every_cr3_sample() {
    let cr3_samples = present_samples()
        .into_iter()
        .filter(|(_, known)| known.path.starts_with("cr3/"));
    for (path, known) in cr3_samples {
        let info = RawFile::open(&path).unwrap().info;

        let kinds: Vec<PreviewKind> = info.previews.iter().map(|preview| preview.kind).collect();
        assert_eq!(
            kinds,
            [
                PreviewKind::ThumbnailBox,
                PreviewKind::PreviewBox,
                PreviewKind::FirstTrack
            ],
            "{}",
            known.path
        );
        assert!(
            full_jpeg_long_edge(&info) >= known.pixel_size.0.min(5000),
            "{}",
            known.path
        );
        assert!(info.lens.is_some(), "{}", known.path);
        assert!(info.shooting.iso.is_some(), "{}", known.path);
    }
}

#[test]
fn finds_the_small_thumbnail_and_the_header_jpeg_in_every_raf_sample() {
    let raf_samples = present_samples()
        .into_iter()
        .filter(|(_, known)| known.path.starts_with("raf/"));
    for (path, known) in raf_samples {
        let info = RawFile::open(&path).unwrap().info;

        let kinds: Vec<PreviewKind> = info.previews.iter().map(|preview| preview.kind).collect();
        assert_eq!(
            kinds,
            [PreviewKind::ChainedIfdThumbnail, PreviewKind::RafHeaderJpeg],
            "{}",
            known.path
        );
        assert_eq!(
            info.orientation.swaps_dimensions(),
            known.model == "X100VI",
            "{}",
            known.path
        );
    }
}
