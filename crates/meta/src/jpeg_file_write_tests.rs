use std::fs;
use std::path::{Path, PathBuf};

use photorig_core::Rating;

use crate::error::MetaError;
use crate::iim::{ImageResource, encode_irb};
use crate::jpeg::tests_support as support;
use crate::jpeg::{XMP_APP1_SIGNATURE, read_jpeg_segments};
use crate::photo::{read_photo_metadata, write_photo_metadata};
use crate::xmp::PhotoMetadata;

const EXTENSION_APP1_SIGNATURE: &[u8] = b"http://ns.adobe.com/xmp/extension/\x00";

fn rated(stars: u8) -> PhotoMetadata {
    PhotoMetadata {
        rating: Rating::new(stars).unwrap(),
        ..PhotoMetadata::default()
    }
}

fn write_camera_jpeg(folder: &Path) -> PathBuf {
    let path = folder.join("camera.jpg");
    fs::write(&path, support::camera_jpeg_without_metadata()).unwrap();
    path
}

fn leftover_part_files(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "part")
        })
        .collect()
}

fn marker_order(path: &Path) -> Vec<u8> {
    read_jpeg_segments(fs::File::open(path).unwrap())
        .unwrap()
        .segments
        .iter()
        .map(|segment| segment.marker)
        .collect()
}

#[test]
fn rating_a_camera_jpeg_keeps_jfif_and_exif_first_and_adds_xmp_and_iptc_after_them() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_camera_jpeg(folder.path());

    write_photo_metadata(&path, &rated(4)).unwrap();

    assert_eq!(
        marker_order(&path),
        vec![0xe0, 0xe1, 0xe1, 0xed, 0xdb, 0xda]
    );
    let segments = read_jpeg_segments(fs::File::open(&path).unwrap()).unwrap();
    assert_eq!(segments.segments[0].payload, support::JFIF_APP0_PAYLOAD);
    assert_eq!(segments.segments[1].payload, support::EXIF_APP1_PAYLOAD);
    assert!(segments.segments[2].payload.starts_with(XMP_APP1_SIGNATURE));
    assert_eq!(
        read_photo_metadata(&path).unwrap().rating,
        Rating::new(4).unwrap()
    );
}

#[test]
fn a_caption_too_large_for_one_xmp_segment_is_refused_and_the_jpeg_is_untouched() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_camera_jpeg(folder.path());
    let before = fs::read(&path).unwrap();
    let mut metadata = rated(3);
    metadata.fields.description = Some("a caption that never ends ".repeat(4_000));

    let failure = write_photo_metadata(&path, &metadata).unwrap_err();

    assert!(matches!(
        failure,
        MetaError::XmpPacketTooLargeForJpeg { .. }
    ));
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(leftover_part_files(folder.path()).is_empty());
}

#[test]
fn a_jpeg_with_a_huge_photoshop_resource_keeps_every_resource_after_a_rating() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("edited-in-photoshop.jpg");
    let preserved: Vec<ImageResource> = [(0x0305u16, 90_000usize), (0x040c, 30_000), (0x0409, 7)]
        .into_iter()
        .map(|(id, size)| ImageResource {
            id,
            name: Vec::new(),
            data: (0..size).map(|index| (index % 239) as u8).collect(),
        })
        .collect();
    let irb = encode_irb(&preserved);
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    for block in irb.chunks(60_000) {
        let mut payload = crate::iim::PHOTOSHOP_SIGNATURE.to_vec();
        payload.extend_from_slice(block);
        support::push_segment(&mut jpeg, 0xed, &payload);
    }
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0x12, 0xff, 0xd9]);
    fs::write(&path, jpeg).unwrap();

    write_photo_metadata(&path, &rated(5)).unwrap();

    let segments = read_jpeg_segments(fs::File::open(&path).unwrap()).unwrap();
    let resources = segments.photoshop_resources().unwrap();
    for resource in &preserved {
        assert!(
            resources.contains(resource),
            "resource {:#06x}",
            resource.id
        );
    }
    assert!(
        segments
            .segments
            .iter()
            .filter(|segment| segment.marker == 0xed)
            .all(|segment| segment.payload.len() <= 65_533)
    );
    assert_eq!(
        read_photo_metadata(&path).unwrap().rating,
        Rating::new(5).unwrap()
    );
}

#[test]
fn a_jpeg_with_extended_xmp_keeps_its_extension_chunks_and_the_link_to_them() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("extended.jpg");
    let main_packet = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n\
         <x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\
         <rdf:Description rdf:about=\"\" xmlns:xmpNote=\"http://ns.adobe.com/xmp/note/\" \
         xmpNote:HasExtendedXMP=\"0123456789ABCDEF0123456789ABCDEF\"/></rdf:RDF></x:xmpmeta>\n\
         <?xpacket end=\"w\"?>";
    let mut main_payload = XMP_APP1_SIGNATURE.to_vec();
    main_payload.extend_from_slice(main_packet.as_bytes());
    let mut extension_payload = EXTENSION_APP1_SIGNATURE.to_vec();
    extension_payload.extend_from_slice(b"0123456789ABCDEF0123456789ABCDEF");
    extension_payload.extend_from_slice(&[0, 0, 0, 20, 0, 0, 0, 0]);
    extension_payload.extend_from_slice(b"extended payload");
    let mut jpeg = vec![0xff, 0xd8];
    support::push_segment(&mut jpeg, 0xe0, support::JFIF_APP0_PAYLOAD);
    support::push_segment(&mut jpeg, 0xe1, &main_payload);
    support::push_segment(&mut jpeg, 0xe1, &extension_payload);
    support::push_segment(&mut jpeg, 0xda, &[0, 4, 1, 0x3f, 0x00]);
    jpeg.extend_from_slice(&[0xff, 0xd9]);
    fs::write(&path, jpeg).unwrap();

    write_photo_metadata(&path, &rated(2)).unwrap();

    let segments = read_jpeg_segments(fs::File::open(&path).unwrap()).unwrap();
    let rewritten_packet = String::from_utf8_lossy(segments.xmp_packet().unwrap()).into_owned();
    assert!(rewritten_packet.contains("xmpNote:HasExtendedXMP"));
    assert!(rewritten_packet.contains("0123456789ABCDEF0123456789ABCDEF"));
    assert!(
        segments
            .segments
            .iter()
            .any(|segment| segment.payload == extension_payload)
    );
}

#[test]
fn a_failed_jpeg_write_leaves_no_part_file_and_the_original_byte_for_byte() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("damaged.jpg");
    let mut damaged = vec![0xff, 0xd8];
    support::push_segment(&mut damaged, 0xe0, support::JFIF_APP0_PAYLOAD);
    damaged.extend_from_slice(&[0xff, 0xe1, 0x01]);
    fs::write(&path, &damaged).unwrap();

    let failure = write_photo_metadata(&path, &rated(1));

    assert!(failure.is_err());
    assert_eq!(fs::read(&path).unwrap(), damaged);
    assert!(leftover_part_files(folder.path()).is_empty());
}

#[cfg(unix)]
#[test]
fn a_refused_jpeg_write_in_a_folder_that_cannot_hold_a_part_file_leaves_the_original() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let path = write_camera_jpeg(folder.path());
    let before = fs::read(&path).unwrap();
    fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o555)).unwrap();

    let failure = write_photo_metadata(&path, &rated(4));

    fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(failure.is_err());
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[cfg(unix)]
#[test]
fn a_rewritten_jpeg_keeps_the_unix_mode_it_had() {
    use std::os::unix::fs::PermissionsExt;
    let folder = tempfile::tempdir().unwrap();
    let path = write_camera_jpeg(folder.path());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();

    write_photo_metadata(&path, &rated(4)).unwrap();

    let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
    assert_eq!(mode, 0o640);
    assert_eq!(
        read_photo_metadata(&path).unwrap().rating,
        Rating::new(4).unwrap()
    );
}

#[test]
fn a_rewritten_jpeg_stays_read_only_when_it_was_read_only() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_camera_jpeg(folder.path());
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&path, permissions).unwrap();

    write_photo_metadata(&path, &rated(4)).unwrap();

    assert!(fs::metadata(&path).unwrap().permissions().readonly());
    assert_eq!(
        read_photo_metadata(&path).unwrap().rating,
        Rating::new(4).unwrap()
    );
}

#[test]
fn a_rewritten_jpeg_gets_a_new_modified_time() {
    let folder = tempfile::tempdir().unwrap();
    let path = write_camera_jpeg(folder.path());
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();

    write_photo_metadata(&path, &rated(4)).unwrap();

    assert!(fs::metadata(&path).unwrap().modified().unwrap() > long_ago);
}
