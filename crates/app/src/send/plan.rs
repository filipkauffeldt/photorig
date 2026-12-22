use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::{ImageRecord, MetadataFields, Orientation, is_video_path};
use photorig_meta::{
    CodeReplacementSet, Crop, ExpansionContext, existing_sidecar_of,
    expand_hot_codes_then_variables, sidecar_path_for,
};

use super::metadata::TemplateUse;
use super::options::{PairedFiles, SendOptions};
use super::render::RenderSpec;
use crate::facts::is_jpeg;
use crate::metadata::expansion_context;

pub(crate) struct SendRequest<'a> {
    pub(crate) record: &'a ImageRecord,
    pub(crate) fields: &'a MetadataFields,
    pub(crate) orientation: Orientation,
    pub(crate) crop: Option<Crop>,
    pub(crate) options: &'a SendOptions,
    pub(crate) sequence: u32,
    pub(crate) include_sidecar: bool,
    pub(crate) codes: &'a Arc<CodeReplacementSet>,
}

#[derive(Debug, Clone)]
pub(crate) enum Content {
    Original,
    TemplatedCopy(TemplateUse),
    TemplatedSidecar(TemplateUse),
    Rendered {
        spec: RenderSpec,
        template: Option<TemplateUse>,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct PlannedFile {
    pub(crate) source: PathBuf,
    pub(crate) metadata_source: Option<PathBuf>,
    pub(crate) content: Content,
    pub(crate) remote_file_name: String,
}

impl PlannedFile {
    pub(crate) fn metadata_path(&self) -> &Path {
        self.metadata_source.as_deref().unwrap_or(&self.source)
    }

    pub(crate) fn is_sent_as_it_is(&self) -> bool {
        matches!(self.content, Content::Original)
    }
}

pub(crate) fn plan_files(request: &SendRequest) -> Vec<PlannedFile> {
    let mut planned: Vec<PlannedFile> = photo_files_to_send(request.record, request.options)
        .into_iter()
        .flat_map(|source| plan_photo_file(request, source))
        .collect();
    planned.extend(plan_voice_memo(request));
    planned
}

fn photo_files_to_send(record: &ImageRecord, options: &SendOptions) -> Vec<PathBuf> {
    let Some(jpeg) = &record.companion else {
        return vec![record.path.clone()];
    };
    match (options.paired_files, options.saves_as_jpeg()) {
        (PairedFiles::Both, true) | (PairedFiles::JpegOnly, _) => vec![jpeg.clone()],
        (PairedFiles::Both, false) => vec![record.path.clone(), jpeg.clone()],
        (PairedFiles::RawOnly, _) => vec![record.path.clone()],
    }
}

fn plan_photo_file(request: &SendRequest, source: PathBuf) -> Vec<PlannedFile> {
    let saves_as_jpeg = request.options.saves_as_jpeg();
    match (is_video_path(&source), saves_as_jpeg, is_jpeg(&source)) {
        (true, ..) | (false, false, false) => original_with_its_sidecar(request, source),
        (false, true, _) => vec![rendered_jpeg(request, source)],
        (false, false, true) => vec![original_jpeg(request, source)],
    }
}

fn rendered_jpeg(request: &SendRequest, source: PathBuf) -> PlannedFile {
    let options = request.options;
    let spec = RenderSpec {
        quality: options.jpeg_quality_in_range(),
        size_limit_bytes: options.size_limit_bytes(),
        crop: request.crop.filter(|_| options.apply_crop),
        long_edge: options.resize_long_edge,
        convert_to_srgb: options.convert_to_srgb,
        watermark: options.watermark.clone(),
        orientation: request.orientation,
    };
    PlannedFile {
        metadata_source: pair_metadata_source(request.record, &source),
        remote_file_name: remote_name(request, &source, "jpg"),
        content: Content::Rendered {
            spec,
            template: template_use(request),
        },
        source,
    }
}

fn original_jpeg(request: &SendRequest, source: PathBuf) -> PlannedFile {
    let content = match template_use(request) {
        Some(template) => Content::TemplatedCopy(template),
        None => Content::Original,
    };
    PlannedFile {
        metadata_source: pair_metadata_source(request.record, &source),
        remote_file_name: remote_name(request, &source, &extension_of(&source)),
        content,
        source,
    }
}

fn pair_metadata_source(record: &ImageRecord, planned_source: &Path) -> Option<PathBuf> {
    let is_the_companion = record.companion.as_deref() == Some(planned_source);
    is_the_companion.then(|| record.path.clone())
}

fn original_with_its_sidecar(request: &SendRequest, source: PathBuf) -> Vec<PlannedFile> {
    let sidecar_name = remote_sidecar_name(request, &source);
    let sidecar = match (template_use(request), request.include_sidecar) {
        (Some(template), _) => Some(PlannedFile {
            source: source.clone(),
            metadata_source: None,
            content: Content::TemplatedSidecar(template),
            remote_file_name: sidecar_name,
        }),
        (None, true) => existing_sidecar_of(&source).map(|sidecar| PlannedFile {
            source: sidecar,
            metadata_source: None,
            content: Content::Original,
            remote_file_name: sidecar_name,
        }),
        (None, false) => None,
    };
    let original = PlannedFile {
        metadata_source: None,
        remote_file_name: remote_name(request, &source, &extension_of(&source)),
        content: Content::Original,
        source,
    };
    std::iter::once(original).chain(sidecar).collect()
}

// A video's own `name.mov.xmp` keeps that name, or it would land on the sidecar of the picture of
// its name.
fn remote_sidecar_name(request: &SendRequest, source: &Path) -> String {
    let is_own = sidecar_path_for(source).file_stem() == source.file_name();
    let extension = match is_own {
        true => format!("{}.xmp", extension_of(source)),
        false => "xmp".to_owned(),
    };
    remote_name(request, source, &extension)
}

fn plan_voice_memo(request: &SendRequest) -> Option<PlannedFile> {
    let memo = request.record.voice_memo.as_ref()?;
    request.options.voice_memos.then(|| PlannedFile {
        metadata_source: None,
        remote_file_name: remote_name(request, memo, &extension_of(memo)),
        content: Content::Original,
        source: memo.clone(),
    })
}

fn template_use(request: &SendRequest) -> Option<TemplateUse> {
    let path = request.options.metadata_template.clone()?;
    Some(TemplateUse {
        path,
        expansion: ExpansionContext {
            sequence: Some(u64::from(request.sequence)),
            ..expansion_context(request.record, request.fields)
        },
        codes: request.codes.clone(),
    })
}

fn remote_name(request: &SendRequest, source: &Path, output_extension: &str) -> String {
    let base = match request.options.rename() {
        Some(template) => without_path_separators(&expand_hot_codes_then_variables(
            &template,
            &sequenced_context(request),
            request.codes,
        )),
        None => stem_of(source),
    };
    name_with_extension(&base, &extension_of(source), output_extension)
}

fn without_path_separators(name: &str) -> String {
    name.replace(['/', '\\'], "_")
}

fn sequenced_context(request: &SendRequest) -> ExpansionContext {
    ExpansionContext {
        sequence: Some(u64::from(request.sequence)),
        ..expansion_context(request.record, request.fields)
    }
}

fn stem_of(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn extension_of(path: &Path) -> String {
    path.extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub(crate) fn name_with_extension(
    base: &str,
    source_extension: &str,
    output_extension: &str,
) -> String {
    let ends_with = |extension: &str| {
        let suffix = format!(".{}", extension.to_lowercase());
        !extension.is_empty() && base.to_lowercase().ends_with(&suffix)
    };
    let already_output = ends_with(output_extension)
        || (output_extension.eq_ignore_ascii_case("jpg") && ends_with("jpeg"));
    match (already_output, ends_with(source_extension)) {
        (true, _) => base.to_owned(),
        (false, true) => {
            let kept = base.len() - source_extension.len() - 1;
            format!("{}.{output_extension}", &base[..kept])
        }
        (false, false) => format!("{base}.{output_extension}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::send::options::Transmit;
    use crate::state::tests::record_named;

    struct Scenario {
        record: ImageRecord,
        options: SendOptions,
        include_sidecar: bool,
        sequence: u32,
    }

    fn scenario() -> Scenario {
        Scenario {
            record: record_named("DSC_0001"),
            options: SendOptions::default(),
            include_sidecar: false,
            sequence: 7,
        }
    }

    fn planned_contents(scenario: &Scenario) -> Vec<Content> {
        let fields = MetadataFields::default();
        let codes = Arc::new(CodeReplacementSet::empty(None));
        let request = SendRequest {
            record: &scenario.record,
            fields: &fields,
            orientation: Orientation::Normal,
            crop: None,
            options: &scenario.options,
            sequence: scenario.sequence,
            include_sidecar: scenario.include_sidecar,
            codes: &codes,
        };
        plan_files(&request)
            .into_iter()
            .map(|planned| planned.content)
            .collect()
    }

    fn a_watermark() -> crate::send::Watermark {
        crate::send::Watermark {
            mark: crate::send::WatermarkMark::Text {
                text: "Alex Photo".into(),
            },
            position: crate::send::GridPosition::BottomRight,
            size_percent: 20,
            opacity_percent: 60,
        }
    }

    #[test]
    fn picture_options_are_planned_only_for_photos_saved_as_jpeg() {
        let mut pair = paired(scenario());
        pair.options.watermark = Some(a_watermark());
        pair.options.convert_to_srgb = true;

        assert!(
            planned_contents(&pair)
                .iter()
                .all(|content| matches!(content, Content::Original))
        );

        pair.options.transmit = Transmit::SavedAsJpeg;
        let contents = planned_contents(&pair);
        assert!(matches!(
            contents.as_slice(),
            [Content::Rendered { spec, .. }]
                if spec.watermark == Some(a_watermark()) && spec.convert_to_srgb
        ));
    }

    fn planned_metadata_sources(scenario: &Scenario) -> Vec<(PathBuf, Option<PathBuf>)> {
        let fields = MetadataFields::default();
        let codes = Arc::new(CodeReplacementSet::empty(None));
        let request = SendRequest {
            record: &scenario.record,
            fields: &fields,
            orientation: Orientation::Normal,
            crop: None,
            options: &scenario.options,
            sequence: scenario.sequence,
            include_sidecar: scenario.include_sidecar,
            codes: &codes,
        };
        plan_files(&request)
            .into_iter()
            .map(|planned| (planned.source, planned.metadata_source))
            .collect()
    }

    #[test]
    fn a_companion_saved_as_jpeg_takes_its_metadata_from_the_raw() {
        let mut pair = paired(scenario());
        pair.options.transmit = Transmit::SavedAsJpeg;

        assert_eq!(
            planned_metadata_sources(&pair),
            [(
                PathBuf::from("/photos/DSC_0001.JPG"),
                Some(PathBuf::from("/photos/DSC_0001.NEF"))
            )]
        );
    }

    #[test]
    fn a_companion_sent_with_a_template_takes_its_metadata_from_the_raw() {
        let mut pair = paired(scenario());
        pair.options.metadata_template = Some(PathBuf::from("/templates/caption.toml"));

        let sources = planned_metadata_sources(&pair);

        assert!(sources.contains(&(
            PathBuf::from("/photos/DSC_0001.JPG"),
            Some(PathBuf::from("/photos/DSC_0001.NEF"))
        )));
        assert!(
            sources
                .iter()
                .filter(|(source, _)| source
                    .extension()
                    .is_some_and(|extension| extension == "NEF"))
                .all(|(_, metadata_source)| metadata_source.is_none())
        );
    }

    #[test]
    fn a_jpeg_without_a_raw_takes_its_metadata_from_itself() {
        let mut jpeg_only = scenario();
        jpeg_only.record.path = PathBuf::from("/photos/DSC_0001.JPG");
        jpeg_only.options.transmit = Transmit::SavedAsJpeg;

        assert_eq!(
            planned_metadata_sources(&jpeg_only),
            [(PathBuf::from("/photos/DSC_0001.JPG"), None)]
        );
    }

    fn planned_names(scenario: &Scenario) -> Vec<String> {
        let fields = MetadataFields::default();
        let codes = Arc::new(CodeReplacementSet::empty(None));
        let request = SendRequest {
            record: &scenario.record,
            fields: &fields,
            orientation: Orientation::Normal,
            crop: None,
            options: &scenario.options,
            sequence: scenario.sequence,
            include_sidecar: scenario.include_sidecar,
            codes: &codes,
        };
        plan_files(&request)
            .into_iter()
            .map(|planned| planned.remote_file_name)
            .collect()
    }

    #[test]
    fn a_video_goes_as_it_is_and_its_own_sidecar_keeps_its_name() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a.NEF", "a.MOV", "a.MOV.xmp"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }
        let mut video = scenario();
        video.record.path = folder.path().join("a.MOV");
        video.include_sidecar = true;
        video.options.transmit = Transmit::SavedAsJpeg;
        video.options.watermark = Some(a_watermark());

        assert!(
            planned_contents(&video)
                .iter()
                .all(|content| matches!(content, Content::Original))
        );
        assert_eq!(planned_names(&video), ["a.MOV", "a.MOV.xmp"]);

        video.options.rename_template = "match".into();
        assert_eq!(planned_names(&video), ["match.MOV", "match.MOV.xmp"]);
    }

    fn paired(mut scenario: Scenario) -> Scenario {
        scenario.record.path = PathBuf::from("/photos/DSC_0001.NEF");
        scenario.record.companion = Some(PathBuf::from("/photos/DSC_0001.JPG"));
        scenario
    }

    #[test]
    fn a_photo_goes_under_its_own_name_unless_renamed() {
        let mut scenario = scenario();
        scenario.record.path = PathBuf::from("/photos/DSC_0001.NEF");

        assert_eq!(planned_names(&scenario), ["DSC_0001.NEF"]);
    }

    #[test]
    fn the_rename_template_counts_with_the_sequence_number() {
        let mut scenario = scenario();
        scenario.record.path = PathBuf::from("/photos/DSC_0001.NEF");
        scenario.options.rename_template = "match-{seq:4}".into();

        assert_eq!(planned_names(&scenario), ["match-0007.NEF"]);
    }

    #[test]
    fn exposure_variables_in_a_rename_never_add_a_folder_level() {
        let mut scenario = scenario();
        scenario.record.path = PathBuf::from("/photos/DSC_0001.NEF");
        scenario.record.shooting.shutter_seconds = Some(1.0 / 500.0);
        scenario.record.shooting.f_number = Some(2.8);
        scenario.options.rename_template = "{filenamebase}_{shutter}_{aperture}".into();

        assert_eq!(planned_names(&scenario), ["DSC_0001_1_500_f_2.8.NEF"]);
    }

    #[test]
    fn a_pair_goes_as_both_files_by_default_and_as_one_when_asked() {
        let mut both = paired(scenario());
        assert_eq!(planned_names(&both), ["DSC_0001.NEF", "DSC_0001.JPG"]);

        both.options.paired_files = PairedFiles::RawOnly;
        assert_eq!(planned_names(&both), ["DSC_0001.NEF"]);

        both.options.paired_files = PairedFiles::JpegOnly;
        assert_eq!(planned_names(&both), ["DSC_0001.JPG"]);
    }

    #[test]
    fn saving_a_pair_as_jpeg_makes_one_jpeg_not_two_with_the_same_name() {
        let mut pair = paired(scenario());
        pair.options.transmit = Transmit::SavedAsJpeg;

        assert_eq!(planned_names(&pair), ["DSC_0001.jpg"]);
    }

    #[test]
    fn a_saved_jpeg_replaces_the_raw_extension_in_a_rename() {
        let mut scenario = scenario();
        scenario.record.path = PathBuf::from("/photos/DSC_0001.NEF");
        scenario.options.transmit = Transmit::SavedAsJpeg;
        scenario.options.rename_template = "{filenamebase}.NEF".into();

        assert_eq!(planned_names(&scenario), ["DSC_0001.jpg"]);
    }

    #[test]
    fn voice_memos_go_along_only_when_switched_on() {
        let mut scenario = scenario();
        scenario.record.path = PathBuf::from("/photos/DSC_0001.NEF");
        scenario.record.voice_memo = Some(PathBuf::from("/photos/DSC_0001.WAV"));
        assert_eq!(planned_names(&scenario), ["DSC_0001.NEF"]);

        scenario.options.voice_memos = true;
        assert_eq!(planned_names(&scenario), ["DSC_0001.NEF", "DSC_0001.WAV"]);
    }

    #[test]
    fn the_sidecar_follows_a_raw_when_it_exists_and_the_destination_wants_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut scenario = scenario();
        scenario.record.path = folder.path().join("DSC_0001.NEF");
        scenario.include_sidecar = true;
        assert_eq!(planned_names(&scenario), ["DSC_0001.NEF"]);

        std::fs::write(folder.path().join("DSC_0001.xmp"), b"<x/>").unwrap();
        assert_eq!(planned_names(&scenario), ["DSC_0001.NEF", "DSC_0001.xmp"]);
    }

    #[test]
    fn a_name_keeps_or_swaps_the_extension_as_the_output_needs() {
        assert_eq!(name_with_extension("a", "NEF", "NEF"), "a.NEF");
        assert_eq!(name_with_extension("a.nef", "NEF", "NEF"), "a.nef");
        assert_eq!(name_with_extension("a.NEF", "NEF", "jpg"), "a.jpg");
        assert_eq!(name_with_extension("a.jpeg", "JPG", "jpg"), "a.jpeg");
        assert_eq!(name_with_extension("IMG.7", "NEF", "jpg"), "IMG.7.jpg");
    }
}
