use crate::xml::XmlElement;
use crate::xmp::{PropertySpec, property_texts, simple};

pub const CAMERA_RAW_NAMESPACE: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";

const HAS_CROP_PROPERTY: PropertySpec = simple(CAMERA_RAW_NAMESPACE, "crs", "HasCrop");
const CROP_LEFT_PROPERTY: PropertySpec = simple(CAMERA_RAW_NAMESPACE, "crs", "CropLeft");
const CROP_TOP_PROPERTY: PropertySpec = simple(CAMERA_RAW_NAMESPACE, "crs", "CropTop");
const CROP_RIGHT_PROPERTY: PropertySpec = simple(CAMERA_RAW_NAMESPACE, "crs", "CropRight");
const CROP_BOTTOM_PROPERTY: PropertySpec = simple(CAMERA_RAW_NAMESPACE, "crs", "CropBottom");
const CROP_ANGLE_PROPERTY: PropertySpec = simple(CAMERA_RAW_NAMESPACE, "crs", "CropAngle");
const ALREADY_APPLIED_PROPERTY: PropertySpec =
    simple(CAMERA_RAW_NAMESPACE, "crs", "AlreadyApplied");

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub angle_degrees: f32,
}

impl Eq for Crop {}

impl Crop {
    fn is_the_whole_frame(&self) -> bool {
        self.angle_degrees == 0.0
            && self.left <= 0.0
            && self.top <= 0.0
            && self.right >= 1.0
            && self.bottom >= 1.0
    }

    fn has_two_distinct_corners(&self) -> bool {
        self.left != self.right || self.top != self.bottom
    }
}

pub(crate) fn crop_of(document: &XmlElement) -> Option<Crop> {
    if crop_is_switched_off(document) || is_already_in_the_pixels(document) {
        return None;
    }
    let crop = Crop {
        left: edge_of(document, CROP_LEFT_PROPERTY)?,
        top: edge_of(document, CROP_TOP_PROPERTY)?,
        right: edge_of(document, CROP_RIGHT_PROPERTY)?,
        bottom: edge_of(document, CROP_BOTTOM_PROPERTY)?,
        angle_degrees: number_of(document, CROP_ANGLE_PROPERTY).unwrap_or(0.0),
    };
    (crop.has_two_distinct_corners() && !crop.is_the_whole_frame()).then_some(crop)
}

fn crop_is_switched_off(document: &XmlElement) -> bool {
    property_texts(document, HAS_CROP_PROPERTY)
        .first()
        .is_some_and(|text| matches!(text.trim().to_lowercase().as_str(), "false" | "0"))
}

// Lightroom marks a picture it exported: the crop beside the mark is cut into the pixels.
fn is_already_in_the_pixels(document: &XmlElement) -> bool {
    property_texts(document, ALREADY_APPLIED_PROPERTY)
        .first()
        .is_some_and(|text| text.trim().eq_ignore_ascii_case("true"))
}

fn edge_of(document: &XmlElement, property: PropertySpec) -> Option<f32> {
    number_of(document, property).map(|edge| edge.clamp(0.0, 1.0))
}

fn number_of(document: &XmlElement, property: PropertySpec) -> Option<f32> {
    let texts = property_texts(document, property);
    let value: f32 = texts.first()?.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xmp::{parse_xmp, read_metadata};

    fn sidecar(properties: &str) -> XmlElement {
        parse_xmp(&format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:crs="{CAMERA_RAW_NAMESPACE}" xmlns:tiff="http://ns.adobe.com/tiff/1.0/" {properties}/></rdf:RDF></x:xmpmeta>"#
        ))
        .unwrap()
    }

    fn lightroom_crop(has_crop: &str) -> XmlElement {
        sidecar(&format!(
            r#"crs:HasCrop="{has_crop}" crs:CropLeft="0.1" crs:CropTop="0.2" crs:CropRight="0.9" crs:CropBottom="0.8" crs:CropAngle="0""#
        ))
    }

    #[test]
    fn reads_the_crop_lightroom_writes_when_has_crop_is_true() {
        let crop = crop_of(&lightroom_crop("True")).unwrap();

        assert_eq!(
            crop,
            Crop {
                left: 0.1,
                top: 0.2,
                right: 0.9,
                bottom: 0.8,
                angle_degrees: 0.0
            }
        );
    }

    // As Lightroom marks a file it exported.
    #[test]
    fn a_crop_already_cut_into_the_pixels_is_not_read_as_a_crop() {
        let document = sidecar(
            r#"crs:AlreadyApplied="True" crs:HasCrop="True" crs:CropLeft="0.1" crs:CropTop="0.2" crs:CropRight="0.9" crs:CropBottom="0.8""#,
        );

        assert_eq!(crop_of(&document), None);
    }

    #[test]
    fn ignores_stale_coordinates_when_has_crop_is_false() {
        assert_eq!(crop_of(&lightroom_crop("False")), None);
    }

    #[test]
    fn reads_a_crop_without_has_crop_as_other_tools_write_it() {
        let document = sidecar(
            r#"crs:CropLeft="0.25" crs:CropTop="0.25" crs:CropRight="0.75" crs:CropBottom="0.75""#,
        );

        assert!(crop_of(&document).is_some());
    }

    #[test]
    fn reads_the_straighten_angle_in_degrees() {
        let document = sidecar(
            r#"crs:HasCrop="True" crs:CropLeft="0.1" crs:CropTop="0.1" crs:CropRight="0.9" crs:CropBottom="0.9" crs:CropAngle="-2.5""#,
        );

        assert_eq!(crop_of(&document).unwrap().angle_degrees, -2.5);
    }

    #[test]
    fn reads_the_element_form_of_the_properties() {
        let document = parse_xmp(&format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:crs="{CAMERA_RAW_NAMESPACE}"><crs:HasCrop>True</crs:HasCrop><crs:CropLeft>0.1</crs:CropLeft><crs:CropTop>0.1</crs:CropTop><crs:CropRight>0.6</crs:CropRight><crs:CropBottom>0.7</crs:CropBottom></rdf:Description></rdf:RDF></x:xmpmeta>"#
        ))
        .unwrap();

        assert_eq!(crop_of(&document).unwrap().bottom, 0.7);
    }

    #[test]
    fn a_missing_edge_means_no_crop() {
        let document = sidecar(r#"crs:HasCrop="True" crs:CropLeft="0.1" crs:CropTop="0.1""#);

        assert_eq!(crop_of(&document), None);
    }

    #[test]
    fn an_unreadable_edge_means_no_crop() {
        let document = sidecar(
            r#"crs:HasCrop="True" crs:CropLeft="wide" crs:CropTop="0.1" crs:CropRight="0.9" crs:CropBottom="0.9""#,
        );

        assert_eq!(crop_of(&document), None);
    }

    #[test]
    fn the_whole_frame_without_an_angle_is_not_a_crop() {
        let document = sidecar(
            r#"crs:HasCrop="True" crs:CropLeft="0" crs:CropTop="0" crs:CropRight="1" crs:CropBottom="1" crs:CropAngle="0""#,
        );

        assert_eq!(crop_of(&document), None);
    }

    #[test]
    fn the_whole_frame_straightened_is_still_a_crop() {
        let document = sidecar(
            r#"crs:HasCrop="True" crs:CropLeft="0" crs:CropTop="0" crs:CropRight="1" crs:CropBottom="1" crs:CropAngle="3""#,
        );

        assert!(crop_of(&document).is_some());
    }

    #[test]
    fn edges_far_outside_the_frame_are_clamped_to_the_frame() {
        let document = sidecar(
            r#"crs:CropLeft="-1e30" crs:CropTop="-1e30" crs:CropRight="1e30" crs:CropBottom="1e30" crs:CropAngle="30""#,
        );

        assert_eq!(
            crop_of(&document),
            Some(Crop {
                left: 0.0,
                top: 0.0,
                right: 1.0,
                bottom: 1.0,
                angle_degrees: 30.0
            })
        );
    }

    #[test]
    fn edges_swapped_by_clamping_into_one_point_mean_no_crop() {
        let document = sidecar(
            r#"crs:CropLeft="1e30" crs:CropTop="1e30" crs:CropRight="2e30" crs:CropBottom="2e30""#,
        );

        assert_eq!(crop_of(&document), None);
    }

    #[test]
    fn an_edge_slightly_outside_the_frame_is_pulled_onto_it() {
        let document = sidecar(
            r#"crs:CropLeft="-0.2" crs:CropTop="0.1" crs:CropRight="0.5" crs:CropBottom="1.3""#,
        );

        let crop = crop_of(&document).unwrap();

        assert_eq!((crop.left, crop.bottom), (0.0, 1.0));
    }

    fn cropped_packet(orientation: u16) -> String {
        format!(
            r#"<x:xmpmeta xmlns:x="adobe:ns:meta/"><rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#"><rdf:Description rdf:about="" xmlns:crs="{CAMERA_RAW_NAMESPACE}" xmlns:tiff="http://ns.adobe.com/tiff/1.0/" tiff:Orientation="{orientation}" crs:HasCrop="True" crs:CropLeft="0.1" crs:CropTop="0.2" crs:CropRight="0.6" crs:CropBottom="0.9" crs:CropAngle="1.5"/></rdf:RDF></x:xmpmeta>"#
        )
    }

    fn expected_crop() -> Crop {
        Crop {
            left: 0.1,
            top: 0.2,
            right: 0.6,
            bottom: 0.9,
            angle_degrees: 1.5,
        }
    }

    #[test]
    fn a_raw_files_sidecar_gives_its_crop_with_orientation_six_and_eight() {
        let folder = tempfile::tempdir().unwrap();
        for (orientation, expected) in [
            (6, photorig_core::Orientation::Rotate90),
            (8, photorig_core::Orientation::Rotate270),
        ] {
            let raw = folder.path().join(format!("portrait{orientation}.NEF"));
            std::fs::write(raw.with_extension("xmp"), cropped_packet(orientation)).unwrap();

            let metadata = crate::read_photo_metadata(&raw).unwrap();

            assert_eq!(metadata.crop, Some(expected_crop()));
            assert_eq!(metadata.orientation, Some(expected));
        }
    }

    #[test]
    fn a_jpegs_embedded_xmp_gives_its_crop() {
        let folder = tempfile::tempdir().unwrap();
        let jpeg = folder.path().join("edited.jpg");
        std::fs::write(
            &jpeg,
            crate::jpeg::tests_support::sample_jpeg_with_xmp_packet(cropped_packet(6).as_bytes()),
        )
        .unwrap();

        let metadata = crate::read_photo_metadata(&jpeg).unwrap();

        assert_eq!(metadata.crop, Some(expected_crop()));
    }

    const PHOTO_MECHANIC_CROPPED_SIDECAR: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/" x:xmptk="XMP Core 5.6.0">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:xmp="http://ns.adobe.com/xap/1.0/"
    xmlns:photomechanic="http://ns.camerabits.com/photomechanic/1.0/"
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    xmlns:dc="http://purl.org/dc/elements/1.1/"
   xmp:Rating="0"
   photomechanic:Tagged="True"
   photomechanic:PMVersion="PM6"
   photomechanic:CropImageWidth="5584"
   photomechanic:CropImageHeight="3728"
   crs:HasSettings="False"
   crs:AlreadyApplied="False"
   crs:HasCrop="True"
   crs:CropLeft="0.209979"
   crs:CropTop="0.157937"
   crs:CropRight="0.758031"
   crs:CropBottom="0.870410"
   crs:CropAngle="0.000000"
   crs:CropConstrainToWarp="0">
   <dc:description>
    <rdf:Alt>
     <rdf:li xml:lang="x-default">Cropped in Photo Mechanic</rdf:li>
    </rdf:Alt>
   </dc:description>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;

    fn sidecar_names(folder: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.to_lowercase().ends_with(".xmp"))
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_photo_mechanic_crop_in_an_uppercase_sidecar_is_read() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("ND5_0836.NEF");
        std::fs::write(
            folder.path().join("ND5_0836.XMP"),
            PHOTO_MECHANIC_CROPPED_SIDECAR,
        )
        .unwrap();

        let metadata = crate::read_photo_metadata(&raw).unwrap();

        assert_eq!(
            metadata.crop,
            Some(Crop {
                left: 0.209979,
                top: 0.157937,
                right: 0.758031,
                bottom: 0.870410,
                angle_degrees: 0.0,
            })
        );
        assert_eq!(
            metadata.fields.description.as_deref(),
            Some("Cropped in Photo Mechanic")
        );
    }

    #[test]
    fn editing_writes_into_the_uppercase_sidecar_instead_of_adding_a_second_one() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("ND5_0836.NEF");
        std::fs::write(
            folder.path().join("ND5_0836.XMP"),
            PHOTO_MECHANIC_CROPPED_SIDECAR,
        )
        .unwrap();
        let mut metadata = crate::read_photo_metadata(&raw).unwrap();
        metadata.set_rating(photorig_core::Rating::new(4).unwrap());

        crate::write_photo_metadata(&raw, &metadata).unwrap();

        assert_eq!(sidecar_names(folder.path()), ["ND5_0836.XMP"]);
        let reread = crate::read_photo_metadata(&raw).unwrap();
        assert_eq!(reread.rating, photorig_core::Rating::new(4).unwrap());
        assert!(reread.crop.is_some());
    }

    #[test]
    fn a_sidecar_that_switched_the_crop_off_gives_none() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("plain.NEF");
        let uncropped =
            cropped_packet(1).replace(r#" crs:HasCrop="True""#, r#" crs:HasCrop="False""#);
        std::fs::write(raw.with_extension("xmp"), uncropped).unwrap();

        assert_eq!(crate::read_photo_metadata(&raw).unwrap().crop, None);
    }

    #[test]
    fn writing_other_metadata_keeps_the_crop_properties_in_the_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("kept.NEF");
        std::fs::write(raw.with_extension("xmp"), cropped_packet(1)).unwrap();
        let mut metadata = crate::read_photo_metadata(&raw).unwrap();
        metadata.set_rating(photorig_core::Rating::new(3).unwrap());

        crate::write_photo_metadata(&raw, &metadata).unwrap();

        let reread = crate::read_photo_metadata(&raw).unwrap();
        assert_eq!(reread.crop, Some(expected_crop()));
        assert_eq!(reread.rating, photorig_core::Rating::new(3).unwrap());
    }

    #[test]
    fn reads_the_crop_together_with_the_orientation_in_one_pass() {
        let document = sidecar(
            r#"tiff:Orientation="6" crs:HasCrop="True" crs:CropLeft="0.1" crs:CropTop="0.1" crs:CropRight="0.5" crs:CropBottom="0.5""#,
        );

        let metadata = read_metadata(&document);

        assert!(metadata.crop.is_some());
        assert_eq!(
            metadata.orientation,
            Some(photorig_core::Orientation::Rotate90)
        );
    }
}
