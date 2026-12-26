use std::path::{Path, PathBuf};
use std::sync::Arc;

use photorig_core::{ImageRecord, MetadataFields, Orientation, is_heif_path, is_video_path};
use photorig_meta::{
    CodeReplacementSet, Crop, ExpansionContext, crop_kept_off_the_dng_preview, existing_sidecar_of,
    expand_hot_codes_then_variables, is_dng_path, is_written_into, sidecar_path_for,
    takes_metadata_inside,
};

use super::metadata::TemplateUse;
use super::options::{PairedFiles, SendOptions};
use super::render::RenderSpec;
use crate::crop_picture::framing_cut_into;
use crate::facts::is_jpeg;
use crate::metadata::expansion_context;

pub(crate) struct SendRequest<'a> {
    pub(crate) record: &'a ImageRecord,
    // The names the photo had when Send was pressed: it may have been renamed since.
    pub(crate) sent_as: &'a ImageRecord,
    pub(crate) fields: &'a MetadataFields,
    pub(crate) orientation: Orientation,
    pub(crate) crop: Option<Crop>,
    pub(crate) options: &'a SendOptions,
    pub(crate) sequence: u32,
    pub(crate) include_sidecar: bool,
    pub(crate) codes: &'a Arc<CodeReplacementSet>,
    // The name another file of the photo already has on the server, which a rename keeps.
    pub(crate) stem_already_taken: Option<&'a str>,
}

#[derive(Debug, Clone)]
pub(crate) enum Content {
    Original,
    TemplatedCopy(TemplateUse),
    TemplatedSidecar(TemplateUse),
    SidecarOfDng,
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

    pub(crate) fn template_sequence(&self) -> Option<u64> {
        let template = match &self.content {
            Content::Original | Content::SidecarOfDng => None,
            Content::TemplatedCopy(template) | Content::TemplatedSidecar(template) => {
                Some(template)
            }
            Content::Rendered { template, .. } => template.as_ref(),
        };
        template.and_then(|template| template.expansion.sequence)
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

pub(crate) fn renders_from_the_raw(record: &ImageRecord, options: &SendOptions) -> bool {
    options.saves_as_jpeg() && photo_files_to_send(record, options).contains(&record.path)
}

pub(crate) fn photo_files_to_send(record: &ImageRecord, options: &SendOptions) -> Vec<PathBuf> {
    let Some(companion) = &record.companion else {
        return vec![record.path.clone()];
    };
    match (options.paired_files, options.saves_as_jpeg()) {
        (PairedFiles::RawOnly, _) => vec![record.path.clone()],
        // Nothing can be made of a HEIF, so the JPEG is rendered from its raw.
        (_, true) if is_heif_path(companion) => vec![record.path.clone()],
        (PairedFiles::Both, true) | (PairedFiles::JpegOnly, _) => vec![companion.clone()],
        (PairedFiles::Both, false) => vec![record.path.clone(), companion.clone()],
    }
}

fn plan_photo_file(request: &SendRequest, source: PathBuf) -> Vec<PlannedFile> {
    let saves_as_jpeg = request.options.saves_as_jpeg();
    if !saves_as_jpeg && is_heif_companion(request.record, &source) {
        return heif_companion_as_it_is(request, source);
    }
    match (is_video_path(&source), saves_as_jpeg, is_jpeg(&source)) {
        (true, ..) | (false, false, false) => original_with_its_sidecar(request, source),
        (false, true, _) => vec![rendered_jpeg(request, source)],
        (false, false, true) => vec![file_holding_its_metadata(request, source)],
    }
}

fn rendered_jpeg(request: &SendRequest, source: PathBuf) -> PlannedFile {
    let options = request.options;
    let (source, crop) = source_and_crop_to_render(request, source);
    let spec = RenderSpec {
        quality: options.jpeg_quality_in_range(),
        size_limit_bytes: options.size_limit_bytes(),
        crop,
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

fn file_holding_its_metadata(request: &SendRequest, source: PathBuf) -> PlannedFile {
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

// why: a JPEG the camera cut shows nothing outside its framing, so any other crop is of the raw
fn source_and_crop_to_render(request: &SendRequest, source: PathBuf) -> (PathBuf, Option<Crop>) {
    if !request.options.apply_crop {
        return (source, None);
    }
    let raw = &request.record.path;
    let is_the_companion = request.record.companion.as_deref() == Some(source.as_path());
    let cut_to = (is_the_companion.then(|| framing_cut_into(&source, raw))).flatten();
    match cut_to {
        Some(framing) if request.crop == Some(framing) => (source, None),
        Some(_) => (raw.clone(), request.crop),
        None => {
            let crop =
                (request.crop).or_else(|| crop_only_the_jpeg_can_take(request.record, &source));
            (source, crop)
        }
    }
}

// why: a DNG's preview may hold its crop already, which the camera's JPEG beside it does not
fn crop_only_the_jpeg_can_take(record: &ImageRecord, planned_source: &Path) -> Option<Crop> {
    let is_the_companion = record.companion.as_deref() == Some(planned_source);
    is_the_companion
        .then(|| crop_kept_off_the_dng_preview(&record.path))
        .flatten()
}

fn pair_metadata_source(record: &ImageRecord, planned_source: &Path) -> Option<PathBuf> {
    let is_the_companion = record.companion.as_deref() == Some(planned_source);
    is_the_companion.then(|| record.path.clone())
}

fn is_heif_companion(record: &ImageRecord, source: &Path) -> bool {
    record.companion.as_deref() == Some(source) && is_heif_path(source)
}

// The two share one sidecar. It goes once: with the raw where that is sent, else with the HEIF.
fn heif_companion_as_it_is(request: &SendRequest, heif: PathBuf) -> Vec<PlannedFile> {
    let sidecar = match request.options.paired_files {
        PairedFiles::JpegOnly => sidecar_for_a_heif_sent_alone(request),
        PairedFiles::Both | PairedFiles::RawOnly => None,
    };
    let original = PlannedFile {
        metadata_source: pair_metadata_source(request.record, &heif),
        remote_file_name: remote_name(request, &heif, &extension_of(&heif)),
        content: Content::Original,
        source: heif,
    };
    std::iter::once(original).chain(sidecar).collect()
}

// why: a DNG holds inside it what another raw's sidecar would take along with the HEIF
fn sidecar_for_a_heif_sent_alone(request: &SendRequest) -> Option<PlannedFile> {
    let raw = &request.record.path;
    let is_held_inside =
        is_dng_path(raw) && request.include_sidecar && template_use(request).is_none();
    match is_held_inside {
        true => Some(PlannedFile {
            source: raw.clone(),
            metadata_source: None,
            content: Content::SidecarOfDng,
            remote_file_name: remote_sidecar_name(request, raw),
        }),
        false => planned_sidecar(request, raw),
    }
}

fn original_with_its_sidecar(request: &SendRequest, source: PathBuf) -> Vec<PlannedFile> {
    if template_use(request).is_some() && takes_a_template_inside(&source) {
        return vec![file_holding_its_metadata(request, source)];
    }
    let sidecar = planned_sidecar(request, &source);
    let original = PlannedFile {
        metadata_source: None,
        remote_file_name: remote_name(request, &source, &extension_of(&source)),
        content: Content::Original,
        source,
    };
    std::iter::once(original).chain(sidecar).collect()
}

// why: Lightroom ignores a sidecar beside a DNG, TIFF or PSD, so a template goes inside its copy
fn takes_a_template_inside(source: &Path) -> bool {
    is_dng_path(source) || (is_written_into(source) && takes_metadata_inside(source))
}

fn planned_sidecar(request: &SendRequest, described: &Path) -> Option<PlannedFile> {
    let sidecar_name = remote_sidecar_name(request, described);
    match (template_use(request), request.include_sidecar) {
        (Some(template), _) => Some(PlannedFile {
            source: described.to_owned(),
            metadata_source: None,
            content: Content::TemplatedSidecar(template),
            remote_file_name: sidecar_name,
        }),
        (None, true) => existing_sidecar_of(described).map(|sidecar| PlannedFile {
            source: sidecar,
            metadata_source: None,
            content: Content::Original,
            remote_file_name: sidecar_name,
        }),
        (None, false) => None,
    }
}

// An own sidecar such as `name.mov.xmp` keeps that name, or it would land on the sidecar of
// another file of its name.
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
            ..expansion_context(request.sent_as, request.fields)
        },
        codes: request.codes.clone(),
    })
}

fn remote_name(request: &SendRequest, source: &Path, output_extension: &str) -> String {
    let base = match request.options.rename() {
        Some(_) if let Some(taken) = request.stem_already_taken => taken.to_owned(),
        Some(template) => without_path_separators(&expand_hot_codes_then_variables(
            &template,
            &sequenced_context(request),
            request.codes,
        )),
        None => stem_of(name_at_send(request, source)),
    };
    name_with_extension(&base, &extension_of(source), output_extension)
}

fn without_path_separators(name: &str) -> String {
    name.replace(['/', '\\'], "_")
}

fn sequenced_context(request: &SendRequest) -> ExpansionContext {
    ExpansionContext {
        sequence: Some(u64::from(request.sequence)),
        ..expansion_context(request.sent_as, request.fields)
    }
}

fn name_at_send<'a>(request: &SendRequest<'a>, source: &'a Path) -> &'a Path {
    let (now, sent_as) = (request.record, request.sent_as);
    let companions = [
        (now.companion.as_deref(), sent_as.companion.as_deref()),
        (now.voice_memo.as_deref(), sent_as.voice_memo.as_deref()),
    ];
    if source == now.path {
        return &sent_as.path;
    }
    (companions.into_iter())
        .find(|(file, _)| *file == Some(source))
        .and_then(|(_, at_send)| at_send)
        .unwrap_or(source)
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
    use crate::crop_picture::tests::{
        WIDE_CROP, dng_with_the_wide_crop_cut_into_its_preview, framed_pair,
    };
    use crate::facts::tests::FRAMED_IN_THE_MIDDLE;
    use crate::picture_file::tests::{grey_psd_of, grey_tiff_of};
    use crate::send::options::Transmit;
    use crate::state::tests::record_named;

    struct Scenario {
        record: ImageRecord,
        options: SendOptions,
        include_sidecar: bool,
        sequence: u32,
        crop: Option<Crop>,
    }

    fn scenario() -> Scenario {
        Scenario {
            record: record_named("DSC_0001"),
            options: SendOptions::default(),
            include_sidecar: false,
            sequence: 7,
            crop: None,
        }
    }

    fn planned_contents(scenario: &Scenario) -> Vec<Content> {
        planned_files(scenario)
            .into_iter()
            .map(|planned| planned.content)
            .collect()
    }

    fn planned_files(scenario: &Scenario) -> Vec<PlannedFile> {
        let fields = MetadataFields::default();
        let codes = Arc::new(CodeReplacementSet::empty(None));
        let request = SendRequest {
            record: &scenario.record,
            sent_as: &scenario.record,
            stem_already_taken: None,
            fields: &fields,
            orientation: Orientation::Normal,
            crop: scenario.crop,
            options: &scenario.options,
            sequence: scenario.sequence,
            include_sidecar: scenario.include_sidecar,
            codes: &codes,
        };
        plan_files(&request)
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
    fn a_template_goes_inside_a_dng_rather_than_into_a_sidecar_beside_it() {
        let mut dng = scenario();
        dng.record.path = "DSC_0001.DNG".into();
        dng.include_sidecar = true;
        dng.options.metadata_template = Some("agency.toml".into());

        let contents = planned_contents(&dng);

        assert!(matches!(contents.as_slice(), [Content::TemplatedCopy(_)]));
    }

    #[test]
    fn a_template_goes_inside_a_tiff_or_psd_only_where_the_file_can_hold_it() {
        let folder = tempfile::tempdir().unwrap();
        let planned_for = |name: &str, bytes: &[u8]| {
            let mut tiff = scenario();
            tiff.record.path = folder.path().join(name);
            std::fs::write(&tiff.record.path, bytes).unwrap();
            tiff.options.metadata_template = Some("agency.toml".into());
            planned_contents(&tiff)
        };
        let big_tiff = b"II+\0\x08\0\0\0";

        let held = planned_for("held.tif", &grey_tiff_of(4, 4, 0));
        let held_psd = planned_for("held.psd", &grey_psd_of(4, 4, 0, None));
        let not_held = planned_for("big.tif", big_tiff);

        assert!(matches!(held.as_slice(), [Content::TemplatedCopy(_)]));
        assert!(matches!(held_psd.as_slice(), [Content::TemplatedCopy(_)]));
        assert!(matches!(
            not_held.as_slice(),
            [Content::Original, Content::TemplatedSidecar(_)]
        ));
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
            sent_as: &scenario.record,
            stem_already_taken: None,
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
    fn a_crop_cut_into_a_dngs_preview_is_still_applied_to_the_jpeg_beside_it() {
        let folder = tempfile::tempdir().unwrap();
        let mut pair = scenario();
        pair.record.path = dng_with_the_wide_crop_cut_into_its_preview(folder.path());
        pair.record.companion = Some(folder.path().join("a.jpg"));
        pair.options.transmit = Transmit::SavedAsJpeg;
        let planned_crop = |scenario: &Scenario| match planned_contents(scenario).as_slice() {
            [Content::Rendered { spec, .. }] => spec.crop,
            other => panic!("one rendering, not {other:?}"),
        };

        assert_eq!(planned_crop(&pair), Some(WIDE_CROP));

        pair.record.companion = None;
        assert_eq!(planned_crop(&pair), None);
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
            sent_as: &scenario.record,
            stem_already_taken: None,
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
    fn a_heif_beside_its_raw_goes_as_a_jpeg_would_but_is_never_rendered_from() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["a.NEF", "a.HIF", "a.xmp"] {
            std::fs::write(folder.path().join(name), b"").unwrap();
        }
        let mut pair = scenario();
        pair.record.path = folder.path().join("a.NEF");
        pair.record.companion = Some(folder.path().join("a.HIF"));
        pair.include_sidecar = true;
        use PairedFiles::{Both, JpegOnly, RawOnly};
        let cases: &[(PairedFiles, Transmit, &[&str])] = &[
            (Both, Transmit::Original, &["a.NEF", "a.xmp", "a.HIF"]),
            (RawOnly, Transmit::Original, &["a.NEF", "a.xmp"]),
            (JpegOnly, Transmit::Original, &["a.HIF", "a.xmp"]),
            (Both, Transmit::SavedAsJpeg, &["a.jpg"]),
            (JpegOnly, Transmit::SavedAsJpeg, &["a.jpg"]),
        ];

        for &(paired_files, transmit, expected) in cases {
            pair.options.paired_files = paired_files;
            pair.options.transmit = transmit;

            assert_eq!(
                planned_names(&pair),
                expected,
                "{paired_files:?} {transmit:?}"
            );
            assert!(
                planned_metadata_sources(&pair)
                    .iter()
                    .all(|(source, _)| transmit != Transmit::SavedAsJpeg
                        || source == &pair.record.path)
            );
        }
    }

    #[test]
    fn a_heif_sent_without_its_dng_takes_a_sidecar_of_what_the_dng_holds() {
        let mut pair = scenario();
        pair.record.path = "DSC_0001.DNG".into();
        pair.record.companion = Some("DSC_0001.HIF".into());
        pair.include_sidecar = true;
        pair.options.paired_files = PairedFiles::JpegOnly;

        let contents = planned_contents(&pair);

        assert!(matches!(
            contents.as_slice(),
            [Content::Original, Content::SidecarOfDng]
        ));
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
    fn a_jpeg_the_camera_cut_is_sent_only_while_the_crop_is_its_framing() {
        let folder = tempfile::tempdir().unwrap();
        let [raw, jpeg] = framed_pair(folder.path());
        let other_crop = Crop {
            left: 0.0,
            ..FRAMED_IN_THE_MIDDLE
        };
        let cases = [
            (Some(FRAMED_IN_THE_MIDDLE), true, (&jpeg, None)),
            (Some(other_crop), true, (&raw, Some(other_crop))),
            (None, true, (&raw, None)),
            (Some(other_crop), false, (&jpeg, None)),
        ];

        for (crop, apply_crop, (source, rendered_crop)) in cases {
            let mut pair = scenario();
            pair.record.path.clone_from(&raw);
            pair.record.companion = Some(jpeg.clone());
            pair.options.transmit = Transmit::SavedAsJpeg;
            pair.options.apply_crop = apply_crop;
            pair.crop = crop;

            let planned = planned_files(&pair);

            let Content::Rendered { spec, .. } = &planned[0].content else {
                panic!("{planned:?}");
            };
            assert_eq!(
                (&planned[0].source, spec.crop),
                (source, rendered_crop),
                "{crop:?} {apply_crop}"
            );
        }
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
