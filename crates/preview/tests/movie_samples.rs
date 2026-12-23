use std::fs::File;
use std::path::PathBuf;

use photorig_preview::MovieInfo;

#[test]
fn every_picture_in_the_sample_clips_takes_the_shape_of_its_frames() {
    let Some(directory) = std::env::var_os("PHOTORIG_VIDEO_SAMPLES").map(PathBuf::from) else {
        return;
    };
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let is_clip = path.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("mov") || extension.eq_ignore_ascii_case("mp4")
        });
        if !is_clip {
            continue;
        }
        let mut file = File::open(&path).unwrap();
        let info = MovieInfo::from_reader(&mut file).unwrap();
        for picture in &info.pictures {
            let bytes = picture.read(&mut file).unwrap();

            let shown = info.upright_picture(&bytes, None).unwrap();

            assert_eq!(
                (shown.width, shown.height),
                info.upright_size(picture),
                "{path:?}"
            );
        }
        println!(
            "{}: {:?} {:?} {:?} {:?}",
            path.file_name().unwrap().to_string_lossy(),
            info.duration,
            info.camera.model,
            info.frame_size,
            (info.pictures.iter())
                .map(|picture| (picture.width, picture.height, info.upright_size(picture)))
                .collect::<Vec<_>>(),
        );
    }
}
