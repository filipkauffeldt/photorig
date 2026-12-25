use crate::xml::XmlElement;
use crate::xmp::{PropertySpec, described_text, remove_described, set_described_text, simple};

pub const CAMERA_RAW_NAMESPACE: &str = "http://ns.adobe.com/camera-raw-settings/1.0/";

const fn camera_raw(local: &'static str) -> PropertySpec {
    simple(CAMERA_RAW_NAMESPACE, "crs", local)
}

const HAS_CROP_PROPERTY: PropertySpec = camera_raw("HasCrop");
const CROP_LEFT_PROPERTY: PropertySpec = camera_raw("CropLeft");
const CROP_TOP_PROPERTY: PropertySpec = camera_raw("CropTop");
const CROP_RIGHT_PROPERTY: PropertySpec = camera_raw("CropRight");
const CROP_BOTTOM_PROPERTY: PropertySpec = camera_raw("CropBottom");
const CROP_ANGLE_PROPERTY: PropertySpec = camera_raw("CropAngle");
const CONSTRAIN_TO_WARP_PROPERTY: PropertySpec = camera_raw("CropConstrainToWarp");
const HAS_SETTINGS_PROPERTY: PropertySpec = camera_raw("HasSettings");
const ALREADY_APPLIED_PROPERTY: PropertySpec = camera_raw("AlreadyApplied");

// What Lightroom and Photo Mechanic put beside a crop they write.
const COMPANIONS_OF_A_CROP: [(PropertySpec, &str); 3] = [
    (CONSTRAIN_TO_WARP_PROPERTY, "0"),
    (HAS_SETTINGS_PROPERTY, "False"),
    (ALREADY_APPLIED_PROPERTY, "False"),
];
// The edges, the angle and Lightroom's export size for the crop they describe.
const PROPERTIES_OF_ONE_CROP: [&str; 9] = [
    "CropLeft",
    "CropTop",
    "CropRight",
    "CropBottom",
    "CropAngle",
    "CropWidth",
    "CropHeight",
    "CropUnit",
    "CropUnits",
];
// Lightroom writes six decimals.
const EDGE_DECIMALS: usize = 6;
// An `f32` angle holds no more: with six, writing what was read could change the last one.
const ANGLE_DECIMALS: usize = 5;

/// Two opposite corners as fractions of the stored, unrotated picture, the rectangle between
/// them turned clockwise by the angle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Crop {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub angle_degrees: f32,
}

impl Eq for Crop {}

/// What a file and its sidecar say of a crop. Saying there is none is not the same as saying
/// nothing: only then does the camera's own framing show.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CropStatement {
    #[default]
    Unstated,
    NoCrop,
    Cropped(Crop),
}

impl CropStatement {
    /// A statement that there is this crop, or none.
    pub fn of(crop: Option<Crop>) -> Self {
        crop.map_or(Self::NoCrop, Self::Cropped)
    }

    pub fn stated_crop(self) -> Option<Crop> {
        match self {
            Self::Cropped(crop) => Some(crop),
            Self::Unstated | Self::NoCrop => None,
        }
    }

    /// The crop a photo is shown with, given what its camera framed.
    pub fn or_camera(self, camera: Option<Crop>) -> Option<Crop> {
        match self {
            Self::Unstated => camera,
            Self::NoCrop => None,
            Self::Cropped(crop) => Some(crop),
        }
    }
}

impl Crop {
    /// The crop a file holds once this one is written to it; none if it cuts nothing off.
    pub fn as_written(self) -> Option<Crop> {
        let edge = |value| rounded(value, EDGE_DECIMALS);
        let crop = Crop {
            left: edge(self.left),
            top: edge(self.top),
            right: edge(self.right),
            bottom: edge(self.bottom),
            angle_degrees: rounded(self.angle_degrees, ANGLE_DECIMALS),
        };
        (crop.has_two_distinct_corners() && !crop.is_the_whole_frame()).then_some(crop)
    }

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

fn number_text(value: f32, decimals: usize) -> String {
    let fixed = format!("{value:.decimals$}");
    let trimmed = fixed.trim_end_matches('0').trim_end_matches('.');
    match trimmed {
        "-0" => "0".to_owned(),
        _ => trimmed.to_owned(),
    }
}

fn rounded(value: f32, decimals: usize) -> f32 {
    number_text(value, decimals).parse().unwrap_or(value)
}

pub(crate) fn states_a_crop(document: &XmlElement) -> bool {
    [
        HAS_CROP_PROPERTY,
        CROP_LEFT_PROPERTY,
        CROP_TOP_PROPERTY,
        CROP_RIGHT_PROPERTY,
        CROP_BOTTOM_PROPERTY,
        CROP_ANGLE_PROPERTY,
    ]
    .into_iter()
    .any(|property| described_text(document, property).is_some())
}

pub(crate) fn crop_statement_of(document: &XmlElement) -> CropStatement {
    if !states_a_crop(document) && !is_already_in_the_pixels(document) {
        return CropStatement::Unstated;
    }
    CropStatement::of(crop_of(document))
}

fn crop_of(document: &XmlElement) -> Option<Crop> {
    if says_false(document, HAS_CROP_PROPERTY) || is_already_in_the_pixels(document) {
        return None;
    }
    let crop = Crop {
        left: edge_of(document, CROP_LEFT_PROPERTY)?,
        top: edge_of(document, CROP_TOP_PROPERTY)?,
        right: edge_of(document, CROP_RIGHT_PROPERTY)?,
        bottom: edge_of(document, CROP_BOTTOM_PROPERTY)?,
        angle_degrees: number_of(document, CROP_ANGLE_PROPERTY).unwrap_or(0.0),
    };
    crop.as_written()
}

pub(crate) fn write_crop(document: &mut XmlElement, statement: CropStatement) {
    match statement {
        CropStatement::Cropped(crop) => state_crop(document, crop),
        CropStatement::NoCrop => state_no_crop(document),
        CropStatement::Unstated => remove_crop_statement(document),
    }
}

fn state_crop(document: &mut XmlElement, crop: Crop) {
    if is_already_in_the_pixels(document) {
        // Lightroom would develop the picture a second time with them.
        remove_described(document, CAMERA_RAW_NAMESPACE, |_| true);
    }
    remove_properties_of_the_old_crop(document);
    set_described_text(document, HAS_CROP_PROPERTY, "True");
    for (property, value) in [
        (CROP_LEFT_PROPERTY, crop.left),
        (CROP_TOP_PROPERTY, crop.top),
        (CROP_RIGHT_PROPERTY, crop.right),
        (CROP_BOTTOM_PROPERTY, crop.bottom),
    ] {
        set_described_text(document, property, &number_text(value, EDGE_DECIMALS));
    }
    let angle = number_text(crop.angle_degrees, ANGLE_DECIMALS);
    set_described_text(document, CROP_ANGLE_PROPERTY, &angle);
    for (property, value) in COMPANIONS_OF_A_CROP {
        if described_text(document, property).is_none() {
            set_described_text(document, property, value);
        }
    }
}

fn state_no_crop(document: &mut XmlElement) {
    remove_properties_of_the_old_crop(document);
    set_described_text(document, HAS_CROP_PROPERTY, "False");
}

/// Leaves the document saying nothing of a crop, for whatever else states one to be read.
pub(crate) fn remove_crop_statement(document: &mut XmlElement) {
    remove_properties_of_the_old_crop(document);
    remove_described(document, CAMERA_RAW_NAMESPACE, |local| {
        local == HAS_CROP_PROPERTY.local_name()
    });
}

fn remove_properties_of_the_old_crop(document: &mut XmlElement) {
    remove_described(document, CAMERA_RAW_NAMESPACE, |local| {
        PROPERTIES_OF_ONE_CROP.contains(&local)
    });
}

// Lightroom marks a picture it exported: the crop beside the mark is cut into the pixels.
pub(crate) fn is_already_in_the_pixels(document: &XmlElement) -> bool {
    described_text(document, ALREADY_APPLIED_PROPERTY)
        .is_some_and(|text| text.trim().eq_ignore_ascii_case("true"))
}

fn says_false(document: &XmlElement, property: PropertySpec) -> bool {
    described_text(document, property)
        .is_some_and(|text| matches!(text.trim().to_lowercase().as_str(), "false" | "0"))
}

fn edge_of(document: &XmlElement, property: PropertySpec) -> Option<f32> {
    number_of(document, property).map(|edge| edge.clamp(0.0, 1.0))
}

fn number_of(document: &XmlElement, property: PropertySpec) -> Option<f32> {
    let value: f32 = described_text(document, property)?.trim().parse().ok()?;
    value.is_finite().then_some(value)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::change::MetadataChange;
    use crate::jpeg::tests_support::{SCAN_AND_IMAGE_DATA, camera_jpeg_without_metadata};
    use crate::xmp::{PhotoMetadata, parse_xmp, read_metadata};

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

            assert_eq!(metadata.crop.stated_crop(), Some(expected_crop()));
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

        assert_eq!(metadata.crop.stated_crop(), Some(expected_crop()));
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
            metadata.crop.stated_crop(),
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
        assert!(reread.crop.stated_crop().is_some());
    }

    #[test]
    fn a_sidecar_that_switched_the_crop_off_gives_none() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("plain.NEF");
        let uncropped =
            cropped_packet(1).replace(r#" crs:HasCrop="True""#, r#" crs:HasCrop="False""#);
        std::fs::write(raw.with_extension("xmp"), uncropped).unwrap();

        let stated = crate::read_photo_metadata(&raw).unwrap().crop;
        assert_eq!(stated, CropStatement::NoCrop);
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
        assert_eq!(reread.crop.stated_crop(), Some(expected_crop()));
        assert_eq!(reread.rating, photorig_core::Rating::new(3).unwrap());
    }

    #[test]
    fn reads_the_crop_together_with_the_orientation_in_one_pass() {
        let document = sidecar(
            r#"tiff:Orientation="6" crs:HasCrop="True" crs:CropLeft="0.1" crs:CropTop="0.1" crs:CropRight="0.5" crs:CropBottom="0.5""#,
        );

        let metadata = read_metadata(&document);

        assert!(metadata.crop.stated_crop().is_some());
        assert_eq!(
            metadata.orientation,
            Some(photorig_core::Orientation::Rotate90)
        );
    }

    fn a_new_crop() -> Crop {
        Crop {
            left: 0.125,
            top: 0.2,
            right: 0.875,
            bottom: 0.7,
            angle_degrees: -14.7646,
        }
    }

    fn change_the_crop_of(photo: &Path, crop: Option<Crop>) {
        let before = crate::read_photo_metadata(photo).unwrap();
        let after = PhotoMetadata {
            crop: CropStatement::of(crop),
            ..before.clone()
        };
        crate::write_metadata_change(photo, &MetadataChange::between(&before, &after)).unwrap();
    }

    fn crop_read_from(photo: &Path) -> Option<Crop> {
        crate::read_photo_metadata(photo)
            .unwrap()
            .crop
            .stated_crop()
    }

    fn assert_holds(xmp: &str, properties: &[(&str, &str)]) {
        for (name, value) in properties {
            let as_element = format!("<crs:{name}>{value}</crs:{name}>");
            let as_attribute = format!("crs:{name}=\"{value}\"");
            assert!(
                xmp.contains(&as_element) || xmp.contains(&as_attribute),
                "{name} is not {value} in {xmp}"
            );
        }
    }

    const PROPERTIES_OF_A_NEW_CROP: [(&str, &str); 9] = [
        ("HasCrop", "True"),
        ("CropLeft", "0.125"),
        ("CropTop", "0.2"),
        ("CropRight", "0.875"),
        ("CropBottom", "0.7"),
        ("CropAngle", "-14.7646"),
        ("CropConstrainToWarp", "0"),
        ("HasSettings", "False"),
        ("AlreadyApplied", "False"),
    ];

    #[test]
    fn a_raws_crop_goes_into_a_new_sidecar() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("a.NEF");
        std::fs::write(&raw, b"raw bytes").unwrap();

        change_the_crop_of(&raw, Some(a_new_crop()));

        let sidecar = std::fs::read_to_string(folder.path().join("a.xmp")).unwrap();
        assert_holds(&sidecar, &PROPERTIES_OF_A_NEW_CROP);
        assert_eq!(crop_read_from(&raw), Some(a_new_crop()));
        assert_eq!(std::fs::read(&raw).unwrap(), b"raw bytes");
    }

    #[test]
    fn a_jpegs_crop_goes_into_the_file_and_leaves_the_pixels_alone() {
        let folder = tempfile::tempdir().unwrap();
        let jpeg = folder.path().join("a.jpg");
        std::fs::write(&jpeg, camera_jpeg_without_metadata()).unwrap();

        change_the_crop_of(&jpeg, Some(a_new_crop()));

        let written = std::fs::read(&jpeg).unwrap();
        assert_holds(
            &String::from_utf8_lossy(&written),
            &PROPERTIES_OF_A_NEW_CROP,
        );
        assert_eq!(crop_read_from(&jpeg), Some(a_new_crop()));
        assert!(written.ends_with(SCAN_AND_IMAGE_DATA));
    }

    // As Lightroom Classic lays out a developed, cropped photo with a snapshot of an earlier crop.
    const DEVELOPED_IN_LIGHTROOM: &str = r#"<x:xmpmeta xmlns:x="adobe:ns:meta/">
 <rdf:RDF xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#">
  <rdf:Description rdf:about=""
    xmlns:crs="http://ns.adobe.com/camera-raw-settings/1.0/"
    xmlns:crss="http://ns.adobe.com/camera-raw-saved-settings/1.0/"
   crs:ProcessVersion="11.0"
   crs:Exposure2012="+0.35"
   crs:CropTop="0.1"
   crs:CropLeft="0.1"
   crs:CropBottom="0.9"
   crs:CropRight="0.9"
   crs:CropAngle="0"
   crs:CropConstrainToWarp="1"
   crs:CropWidth="16"
   crs:CropHeight="9"
   crs:CropUnit="3"
   crs:HasCrop="True"
   crs:HasSettings="True"
   crs:AlreadyApplied="False">
   <crs:ToneCurvePV2012><rdf:Seq><rdf:li>0, 0</rdf:li></rdf:Seq></crs:ToneCurvePV2012>
   <crss:SavedSettings><rdf:Bag><rdf:li rdf:parseType="Resource">
    <crss:Parameters rdf:parseType="Resource"><crs:CropLeft>0.3</crs:CropLeft></crss:Parameters>
   </rdf:li></rdf:Bag></crss:SavedSettings>
  </rdf:Description>
 </rdf:RDF>
</x:xmpmeta>"#;

    const WHAT_A_CROP_CHANGE_KEEPS: [&str; 5] = [
        r#"crs:ProcessVersion="11.0""#,
        r#"crs:Exposure2012="+0.35""#,
        r#"crs:HasSettings="True""#,
        "<rdf:li>0, 0</rdf:li>",
        "<crs:CropLeft>0.3</crs:CropLeft>",
    ];

    fn a_developed_raw(folder: &Path) -> std::path::PathBuf {
        let raw = folder.join("a.NEF");
        std::fs::write(folder.join("a.xmp"), DEVELOPED_IN_LIGHTROOM).unwrap();
        raw
    }

    #[test]
    fn changing_a_crop_lightroom_made_keeps_the_develop_settings_and_snapshots() {
        let folder = tempfile::tempdir().unwrap();
        let raw = a_developed_raw(folder.path());

        change_the_crop_of(&raw, Some(a_new_crop()));

        let sidecar = std::fs::read_to_string(folder.path().join("a.xmp")).unwrap();
        for kept in WHAT_A_CROP_CHANGE_KEEPS {
            assert!(sidecar.contains(kept), "{kept} is gone from {sidecar}");
        }
        assert_holds(&sidecar, &[("CropConstrainToWarp", "1")]);
        assert!(!sidecar.contains("CropWidth") && !sidecar.contains("CropUnit"));
        assert_eq!(crop_read_from(&raw), Some(a_new_crop()));
    }

    #[test]
    fn removing_a_crop_states_that_there_is_none_as_lightroom_does() {
        let folder = tempfile::tempdir().unwrap();
        let raw = a_developed_raw(folder.path());

        change_the_crop_of(&raw, None);

        let sidecar = std::fs::read_to_string(folder.path().join("a.xmp")).unwrap();
        for kept in WHAT_A_CROP_CHANGE_KEEPS {
            assert!(sidecar.contains(kept), "{kept} is gone from {sidecar}");
        }
        assert_holds(&sidecar, &[("HasCrop", "False")]);
        assert!(!sidecar.contains("crs:CropTop") && !sidecar.contains("crs:CropAngle"));
        assert_eq!(crop_read_from(&raw), None);
    }

    // As Lightroom marks a file it exported.
    fn exported_by_lightroom() -> String {
        DEVELOPED_IN_LIGHTROOM.replace(r#"AlreadyApplied="False""#, r#"AlreadyApplied="True""#)
    }

    #[test]
    fn cropping_an_exported_file_drops_the_settings_its_pixels_already_hold() {
        let folder = tempfile::tempdir().unwrap();
        let raw = folder.path().join("a.NEF");
        std::fs::write(folder.path().join("a.xmp"), exported_by_lightroom()).unwrap();

        change_the_crop_of(&raw, Some(a_new_crop()));

        let sidecar = std::fs::read_to_string(folder.path().join("a.xmp")).unwrap();
        assert!(!sidecar.contains("Exposure2012") && !sidecar.contains("ToneCurve"));
        assert_holds(&sidecar, &PROPERTIES_OF_A_NEW_CROP);
        assert_eq!(crop_read_from(&raw), Some(a_new_crop()));
    }

    #[test]
    fn a_crop_read_and_written_again_keeps_every_number() {
        for step in 0..=2000_u16 {
            let fraction = f32::from(step) / 2000.0;
            let crop = Crop {
                left: fraction / 3.0,
                top: fraction / 7.0,
                right: 1.0 - fraction / 11.0,
                bottom: 1.0 - fraction / 13.0,
                angle_degrees: fraction * 90.0 - 45.0,
            };
            let written = crop.as_written().unwrap();

            let mut document = crate::xmp::new_document();
            write_crop(&mut document, CropStatement::Cropped(written));

            assert_eq!(crop_of(&document), Some(written), "{crop:?}");
        }
    }

    #[test]
    fn saying_there_is_no_crop_differs_from_saying_nothing_of_one() {
        let statement_of = |attributes| read_metadata(&sidecar(attributes)).crop;

        assert_eq!(statement_of(r#"xmp:Rating="3""#), CropStatement::Unstated);
        for says_none in [r#"crs:HasCrop="False""#, r#"crs:AlreadyApplied="True""#] {
            assert_eq!(
                statement_of(says_none),
                CropStatement::NoCrop,
                "{says_none}"
            );
        }
    }

    #[test]
    fn a_crop_of_the_whole_picture_is_no_crop() {
        let crop = Crop {
            left: 0.000_000_1,
            top: 0.0,
            right: 0.999_999_9,
            bottom: 1.0,
            angle_degrees: -0.000_001,
        };

        assert_eq!(crop.as_written(), None);
    }
}
