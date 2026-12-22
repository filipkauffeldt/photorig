use std::path::PathBuf;
use std::sync::Arc;

use chrono::NaiveDateTime;
use photorig_core::{Orientation, ShootingData};
use photorig_meta::{CodeReplacementSet, Crop, ExpansionContext};
use serde::{Deserialize, Serialize};

use super::metadata::TemplateUse;
use super::plan::{Content, PlannedFile};
use super::render::RenderSpec;
use super::watermark::Watermark;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct SavedPlannedFile {
    #[serde(with = "crate::saved_path")]
    source: PathBuf,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    metadata_source: Option<PathBuf>,
    remote_file_name: String,
    content: SavedContent,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
enum SavedContent {
    Original,
    TemplatedCopy {
        template: SavedTemplate,
    },
    TemplatedSidecar {
        template: SavedTemplate,
    },
    SidecarOfDng,
    Rendered {
        spec: SavedRenderSpec,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<SavedTemplate>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedTemplate {
    #[serde(with = "crate::saved_path")]
    path: PathBuf,
    expansion: SavedExpansion,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedExpansion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    photo_folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_name_base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capture_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    file_modified_time: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    now: Option<NaiveDateTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    camera_make: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    camera_model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    camera_serial: Option<String>,
    #[serde(default)]
    shooting: ShootingData,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sequence: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedRenderSpec {
    quality: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size_limit_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crop: Option<SavedCrop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    long_edge: Option<u32>,
    #[serde(default)]
    convert_to_srgb: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    watermark: Option<Watermark>,
    orientation: Orientation,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
struct SavedCrop {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    angle_degrees: f32,
}

pub(crate) fn save_planned_file(planned: &PlannedFile) -> SavedPlannedFile {
    SavedPlannedFile {
        source: planned.source.clone(),
        metadata_source: planned.metadata_source.clone(),
        remote_file_name: planned.remote_file_name.clone(),
        content: save_content(&planned.content),
    }
}

pub(crate) fn restore_planned_file(
    saved: SavedPlannedFile,
    codes: &Arc<CodeReplacementSet>,
) -> PlannedFile {
    PlannedFile {
        source: saved.source,
        metadata_source: saved.metadata_source,
        remote_file_name: saved.remote_file_name,
        content: restore_content(saved.content, codes),
    }
}

fn save_content(content: &Content) -> SavedContent {
    match content {
        Content::Original => SavedContent::Original,
        Content::TemplatedCopy(template) => SavedContent::TemplatedCopy {
            template: save_template(template),
        },
        Content::TemplatedSidecar(template) => SavedContent::TemplatedSidecar {
            template: save_template(template),
        },
        Content::SidecarOfDng => SavedContent::SidecarOfDng,
        Content::Rendered { spec, template } => SavedContent::Rendered {
            spec: save_render_spec(spec),
            template: template.as_ref().map(save_template),
        },
    }
}

fn restore_content(saved: SavedContent, codes: &Arc<CodeReplacementSet>) -> Content {
    match saved {
        SavedContent::Original => Content::Original,
        SavedContent::TemplatedCopy { template } => {
            Content::TemplatedCopy(restore_template(template, codes))
        }
        SavedContent::TemplatedSidecar { template } => {
            Content::TemplatedSidecar(restore_template(template, codes))
        }
        SavedContent::SidecarOfDng => Content::SidecarOfDng,
        SavedContent::Rendered { spec, template } => Content::Rendered {
            spec: restore_render_spec(spec),
            template: template.map(|template| restore_template(template, codes)),
        },
    }
}

fn save_template(template: &TemplateUse) -> SavedTemplate {
    let expansion = &template.expansion;
    SavedTemplate {
        path: template.path.clone(),
        expansion: SavedExpansion {
            file_path: expansion.file_path.clone(),
            photo_folder: expansion.photo_folder.clone(),
            file_name: expansion.file_name.clone(),
            file_name_base: expansion.file_name_base.clone(),
            capture_time: expansion.capture_time.clone(),
            file_modified_time: expansion.file_modified_time.clone(),
            now: expansion.now,
            camera_make: expansion.camera_make.clone(),
            camera_model: expansion.camera_model.clone(),
            camera_serial: expansion.camera_serial.clone(),
            shooting: expansion.shooting.clone(),
            sequence: expansion.sequence,
        },
    }
}

fn restore_template(saved: SavedTemplate, codes: &Arc<CodeReplacementSet>) -> TemplateUse {
    let expansion = saved.expansion;
    TemplateUse {
        path: saved.path,
        expansion: ExpansionContext {
            file_path: expansion.file_path,
            photo_folder: expansion.photo_folder,
            file_name: expansion.file_name,
            file_name_base: expansion.file_name_base,
            path_on_card: None,
            capture_time: expansion.capture_time,
            file_modified_time: expansion.file_modified_time,
            now: expansion.now,
            camera_make: expansion.camera_make,
            camera_model: expansion.camera_model,
            camera_serial: expansion.camera_serial,
            shooting: expansion.shooting,
            fields: None,
            sequence: expansion.sequence,
        },
        codes: codes.clone(),
    }
}

fn save_render_spec(spec: &RenderSpec) -> SavedRenderSpec {
    SavedRenderSpec {
        quality: spec.quality,
        size_limit_bytes: spec.size_limit_bytes,
        crop: spec.crop.map(save_crop),
        long_edge: spec.long_edge,
        convert_to_srgb: spec.convert_to_srgb,
        watermark: spec.watermark.clone(),
        orientation: spec.orientation,
    }
}

fn restore_render_spec(saved: SavedRenderSpec) -> RenderSpec {
    RenderSpec {
        quality: saved.quality,
        size_limit_bytes: saved.size_limit_bytes,
        crop: saved.crop.map(restore_crop),
        long_edge: saved.long_edge,
        convert_to_srgb: saved.convert_to_srgb,
        watermark: saved.watermark,
        orientation: saved.orientation,
    }
}

fn save_crop(crop: Crop) -> SavedCrop {
    SavedCrop {
        left: crop.left,
        top: crop.top,
        right: crop.right,
        bottom: crop.bottom,
        angle_degrees: crop.angle_degrees,
    }
}

fn restore_crop(saved: SavedCrop) -> Crop {
    Crop {
        left: saved.left,
        top: saved.top,
        right: saved.right,
        bottom: saved.bottom,
        angle_degrees: saved.angle_degrees,
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;
    use crate::send::{GridPosition, WatermarkMark};

    fn a_template() -> TemplateUse {
        TemplateUse {
            path: PathBuf::from("/templates/match.ttemplate"),
            expansion: ExpansionContext {
                file_path: Some("/photos/a.NEF".into()),
                file_name_base: Some("a".into()),
                now: NaiveDate::from_ymd_opt(2026, 12, 6)
                    .and_then(|day| day.and_hms_milli_opt(15, 30, 12, 250)),
                shooting: ShootingData {
                    f_number: Some(2.8),
                    ..ShootingData::default()
                },
                sequence: Some(7),
                ..ExpansionContext::default()
            },
            codes: Arc::new(CodeReplacementSet::empty(None)),
        }
    }

    fn a_rendered_jpeg() -> PlannedFile {
        PlannedFile {
            source: PathBuf::from("/photos/a.JPG"),
            metadata_source: Some(PathBuf::from("/photos/a.NEF")),
            remote_file_name: "match-0007.jpg".into(),
            content: Content::Rendered {
                spec: RenderSpec {
                    quality: 85,
                    size_limit_bytes: Some(2_000_000),
                    crop: Some(Crop {
                        left: 0.1,
                        top: 0.2,
                        right: 0.9,
                        bottom: 0.8,
                        angle_degrees: 1.5,
                    }),
                    long_edge: Some(2048),
                    convert_to_srgb: true,
                    watermark: Some(Watermark {
                        mark: WatermarkMark::Text {
                            text: "Alex Photo".into(),
                        },
                        position: GridPosition::BottomRight,
                        size_percent: 20,
                        opacity_percent: 60,
                    }),
                    orientation: Orientation::default(),
                },
                template: Some(a_template()),
            },
        }
    }

    fn through_toml(planned: &PlannedFile) -> PlannedFile {
        let text = toml::to_string(&save_planned_file(planned)).unwrap();
        let saved: SavedPlannedFile = toml::from_str(&text).unwrap();
        restore_planned_file(saved, &Arc::new(CodeReplacementSet::empty(None)))
    }

    #[test]
    fn a_rendered_jpeg_with_every_option_comes_back_from_a_file_as_it_was() {
        let planned = a_rendered_jpeg();

        let restored = through_toml(&planned);

        assert_eq!(restored.source, planned.source);
        assert_eq!(restored.metadata_source, planned.metadata_source);
        assert_eq!(restored.remote_file_name, planned.remote_file_name);
        let (
            Content::Rendered { spec, template },
            Content::Rendered {
                spec: kept,
                template: kept_template,
            },
        ) = (&restored.content, &planned.content)
        else {
            panic!("a rendered jpeg stays a rendered jpeg");
        };
        assert_eq!(spec, kept);
        let (template, kept_template) =
            (template.as_ref().unwrap(), kept_template.as_ref().unwrap());
        assert_eq!(template.path, kept_template.path);
        assert_eq!(template.expansion, kept_template.expansion);
    }

    #[test]
    fn an_original_and_a_templated_sidecar_survive_a_file_too() {
        let original = PlannedFile {
            source: PathBuf::from("/photos/a.NEF"),
            metadata_source: None,
            remote_file_name: "a.NEF".into(),
            content: Content::Original,
        };
        let sidecar = PlannedFile {
            content: Content::TemplatedSidecar(a_template()),
            remote_file_name: "a.xmp".into(),
            ..original.clone()
        };

        assert!(through_toml(&original).is_sent_as_it_is());
        assert!(matches!(
            through_toml(&sidecar).content,
            Content::TemplatedSidecar(_)
        ));
    }
}
