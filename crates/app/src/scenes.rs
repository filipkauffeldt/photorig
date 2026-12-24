use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Local, TimeZone, Utc};

use photorig_core::{Action, CardId, ColorLabel, FileCounts, Rating};
use photorig_ingest::{
    Card, CardSurvey, FileBatch, ShotKind, Standing, SurveyedFile, SurveyedShot, WatchPace,
    survey_card, watch_folder,
};
use photorig_meta::{
    CodeReplacementSet, Crop, FieldMode, FieldName, MetadataTemplate, TemplateEntry, TemplateLabel,
    TemplateValue, parse_code_replacement_file,
};
use photorig_preview::{FocusArea, FocusPoints};
use photorig_transfer::{AuthMethod, DestinationPreset, JobId, Protocol};
use photorig_update::{DevBuild, DevIdentity, DevList, DevPullRequest, DevSource};
use rune::{InputCause, TextEdit, Tx};

use crate::info_rows::InfoRow;
use crate::ingest::{
    CardOrigin, CardRun, FailedFile, IngestFileTypes, IngestOrder, Media, WatchProgress,
    WatchedFolder,
};
use crate::metadata::{
    CaptionStartRule, CaptionStartRules, CodeFile, CodeTables, Field, FoldedGroup, RuleKind,
};
use crate::panels::PanelEdge;
use crate::release_notes::readable_release_notes;
use crate::saved_filters::{SavedFilter, SentFilter};
use crate::settings::{SortOrder, SwitcherLimit};
use crate::state::{
    BatchJobHandle, EditorStep, Filter, JobProgress, LabelOption, MarkFilter, Overlay,
    ProblemSource, SettingsTab, ShownLicence, State, SwitcherStep, TagOption, TemplateChoice,
    TemplateSource, UpdateStatus, UploadJobView, UploadMark, UploadPhase, filterable_ratings,
};
use crate::template_draft::EditorTab;
use crate::update_source::{Installed, OfferKind, UpdateOffer, UpdateProblem, UpdateSource};
use crate::upload::marks_file::{KeptMark, SendAttempt, SendDetails};

type Scene = (&'static str, fn(&mut State));

pub(crate) const SCENES: &[Scene] = &[
    ("marked", show_marked_grid),
    ("single", show_single_view),
    ("tab", show_grid_without_panels),
    ("zoom", show_zoomed_single_view),
    ("filtered", show_filtered_grid),
    ("filter-popover", show_filter_popover),
    ("compare", show_comparison),
    ("keyboard", show_keyboard_settings),
    ("editor", show_editor_settings),
    ("about", show_about),
    ("about-filtered", show_filtered_licences),
    ("shortcuts", show_shortcut_list),
    ("collapsed", show_grid_without_sidebar),
    ("large", show_large_thumbnails),
    ("rotated", show_rotated_photos),
    ("filmstrip", show_filmstrip_marks),
    ("strip-default", show_default_filmstrip),
    ("strip-smallest", show_smallest_filmstrip),
    ("strip-largest", show_largest_filmstrip),
    ("sort-menu", show_sort_menu),
    ("general-settings", show_general_settings),
    ("display-settings", show_display_settings),
    ("sidebar-filters", show_sidebar_saved_filters),
    ("sidebar-cameras-hidden", show_sidebar_without_cameras),
    ("saved-filters-settings", show_saved_filters_settings),
    ("switcher-setting-5", show_switcher_setting_at_five),
    ("switcher-setting-10", show_switcher_setting_at_ten),
    ("switcher-10", show_switcher_with_ten_views),
    ("cropped", show_cropped_grid),
    ("cropped-single", show_cropped_single_view),
    ("cropped-straightened", show_straightened_crop),
    ("cropped-portrait", show_portrait_crop),
    ("cropped-compare", show_cropped_comparison),
    ("metadata-settings", show_metadata_settings),
    ("caption-start", show_stacked_caption_start_rules),
    ("caption-start-none", show_no_caption_start_rules),
    ("caption-start-invalid", show_invalid_caption_start_pattern),
    ("caption", show_caption_being_typed),
    ("unresolved", show_unresolved_code),
    ("keywords", show_keyword_being_typed),
    ("keyword-suggestions", show_keyword_suggestions),
    ("groups", show_every_group_open),
    ("selection", show_several_selected),
    ("pasted", show_pasted_toast),
    ("ingest", show_ingest_sheet),
    ("ingesting", show_ingest_under_way),
    ("ingest-failures", show_ingest_failures),
    ("watch-sheet", show_ingest_sheet_while_watching),
    ("watching", show_watched_folder_idle),
    ("watching-copying", show_watched_folder_copying),
    ("memo", show_voice_memo),
    ("quit", show_quit_question),
    ("batch-progress", show_batch_progress),
    ("batch-jobs", show_batch_jobs_popover),
    ("switcher", show_folder_switcher),
    ("resized", show_resized_panels),
    ("menu", show_photo_menu_on_several),
    ("shift-time", show_shift_capture_time),
    ("find-replace", show_find_and_replace),
    ("code-viewer", show_code_viewer),
    ("code-viewer-wide", show_wide_code_viewer),
    ("taken-shifted", show_shifted_taken_row),
    ("rename", show_rename_template),
    ("upload-settings", show_upload_settings),
    ("upload-host-key-untrusted", show_untrusted_sftp_host_key),
    ("upload-host-key-trusted", show_trusted_sftp_host_key),
    ("upload-dialog", show_upload_dialog),
    ("upload-watermark", show_upload_watermark),
    ("uploads", show_uploads_mid_send),
    ("uploads-restored", show_uploads_after_a_restart),
    ("sent-details", show_photos_sent_twice_and_failed),
    ("general", show_general_settings),
    ("crash", show_crash_notice),
    ("copy-fields", show_copy_field_picker),
    ("template-picker", show_template_picker),
    ("template-editor", show_template_editor),
    ("template-marks", show_template_marks),
    ("template-unsaved", show_unsaved_template_question),
    ("info", show_exposure_and_histogram),
    ("info-clipped", show_clipped_highlights),
    ("info-rows", show_info_row_switches),
    ("info-rows-hidden", show_inspector_with_rows_hidden),
    ("focus", show_focus_point),
    ("focus-points", show_several_focus_points),
    ("focus-zoom", show_zoom_on_focus_point),
    ("update-question", show_update_question),
    ("update-up-to-date", show_up_to_date),
    ("update-available", show_available_update),
    ("update-downloading", show_update_downloading),
    ("update-ready", show_update_ready_to_restart),
    ("update-failed", show_failed_update_check),
    ("update-notice", show_notice_of_an_available_update),
    ("update-notice-downloading", show_notice_while_downloading),
    ("update-notice-ready", show_notice_ready_to_restart),
    ("update-notice-failed", show_notice_of_a_failed_download),
    ("update-notice-opened", show_notice_of_an_opened_disk_image),
    ("update-whats-new", show_whats_new),
    ("update-dev", show_about_in_a_development_build),
    (
        "dev-about-switch",
        show_dev_about_with_a_pull_request_picked,
    ),
    ("dev-about-picker", show_dev_about_with_the_picker_open),
    ("dev-about-merged", show_dev_about_on_a_merged_pull_request),
    ("dev-notice-merged", show_notice_of_a_merged_pull_request),
];

fn show_marked_grid(state: &mut State) {
    mark_the_first_photos(state);
    show_photos_still_copying(state, 21..25);
    state.select(2);
}

fn show_photos_still_copying(state: &mut State, indices: std::ops::Range<usize>) {
    let listed = state.photos.image_count();
    for index in indices.filter(|&index| index < listed) {
        state.photos.stage_copying(index);
    }
    state.refresh_order(&mut Tx::default());
}

fn mark_the_first_photos(state: &mut State) {
    let labels = [
        ColorLabel::Red,
        ColorLabel::Green,
        ColorLabel::Yellow,
        ColorLabel::Blue,
        ColorLabel::Purple,
    ];
    for index in 0..21 {
        let tagged = index % 5 == 0 || index == 2;
        let stars = if index % 2 == 0 {
            (index % 5 + 1) as u8
        } else {
            0
        };
        let rating = Rating::new(stars).unwrap_or_default();
        let label = (index % 4 == 2).then(|| labels[index / 4 % labels.len()]);
        state.photos.stage_marks(index, rating, label, tagged);
    }
}

fn show_single_view(state: &mut State) {
    show_marked_grid(state);
    state.open_single_view();
}

fn show_filmstrip_marks(state: &mut State) {
    mark_the_first_photos(state);
    mark_the_portrait_photos(state);
    state.select(6);
    state.open_single_view();
}

fn show_default_filmstrip(state: &mut State) {
    show_filmstrip_of_length(state, PanelEdge::Filmstrip.default_length());
}

fn show_smallest_filmstrip(state: &mut State) {
    show_filmstrip_of_length(state, *PanelEdge::Filmstrip.lengths().start());
}

fn show_largest_filmstrip(state: &mut State) {
    show_filmstrip_of_length(state, *PanelEdge::Filmstrip.lengths().end());
}

fn show_filmstrip_of_length(state: &mut State, length: f32) {
    mark_the_first_photos(state);
    mark_the_portrait_photos(state);
    state.window.panels.set_length(PanelEdge::Filmstrip, length);
    state.select(10);
    state.open_single_view();
}

fn show_sort_menu(state: &mut State) {
    mark_the_first_photos(state);
    state.settings.general.sort = SortOrder::Rating;
    state.refresh_order(&mut Tx::default());
    state.menus.stage_sort_menu_open(true);
}

fn show_general_settings(state: &mut State) {
    state.settings.general.sort = SortOrder::Rating;
    state.open_settings(SettingsTab::General);
}

fn show_display_settings(state: &mut State) {
    state.open_settings(SettingsTab::Display);
}

fn sample_saved_filters(state: &mut State) {
    mark_the_first_photos(state);
    for index in [0, 4] {
        state
            .photos
            .stage_marks(index, Rating::new(5).unwrap_or_default(), None, true);
    }
    for (index, record) in state.photos.records().iter().enumerate().take(6) {
        if index % 2 == 0 {
            state
                .uploads
                .marks
                .set_mark(record.path.clone(), UploadMark::Sent);
        }
    }
    let mut picks = Filter::default();
    picks.marks.toggle_tag(TagOption::Untagged);
    toggle_up_to_three_stars(&mut picks.marks);
    let mut to_send = Filter::default();
    to_send.marks.toggle_tag(TagOption::Untagged);
    to_send.sent = SentFilter::Unsent;
    let mut z6_keepers = Filter::default();
    toggle_up_to_three_stars(&mut z6_keepers.marks);
    z6_keepers.camera = Some("NIKON Z 6".to_owned());
    state.settings.saved_filters = vec![
        SavedFilter::from_filter("Picks".to_owned(), &picks),
        SavedFilter::from_filter("To send".to_owned(), &to_send),
        SavedFilter::from_filter("Z 6 · 4–5★".to_owned(), &z6_keepers),
    ];
    state.settings.general.show_filters_in_sidebar = true;
    state.refresh_counts();
}

fn show_sidebar_saved_filters(state: &mut State) {
    sample_saved_filters(state);
    state.apply_saved_filter(1, &mut Tx::default());
}

fn show_sidebar_without_cameras(state: &mut State) {
    sample_saved_filters(state);
    state.settings.general.show_cameras_in_sidebar = false;
}

fn show_saved_filters_settings(state: &mut State) {
    sample_saved_filters(state);
    state.open_settings(SettingsTab::Display);
    state.start_editing_saved_filter(1);
}

const SCENE_SHOOTS: [&str; 12] = [
    "Hammarby – AIK",
    "Degerfors – Mjällby",
    "Djurgården – Malmö",
    "Brommapojkarna – Sirius",
    "Elfsborg – Häcken",
    "Kalmar – Halmstad",
    "Värnamo – Norrköping",
    "Göteborg – Öster",
    "Norrköping – Gais",
    "Helsingborg – Brage",
    "Falkenberg – Trelleborg",
    "Utsikten – Landskrona",
];

fn open_scene_shoots(state: &mut State, count: usize) {
    for (shoot_index, shoot) in SCENE_SHOOTS.into_iter().take(count).enumerate() {
        let folder = scene_card_folder(&format!("switcher-limit/{shoot}"));
        write_scene_photos(&folder, shoot_index as u32 * 4);
        state.open_folder(&folder, &mut Tx::default());
    }
}

fn show_switcher_setting(state: &mut State, limit: usize) {
    open_scene_shoots(state, SCENE_SHOOTS.len());
    state.limit_the_switcher(SwitcherLimit::new(limit).unwrap());
    state.open_settings(SettingsTab::Display);
}

fn show_switcher_setting_at_five(state: &mut State) {
    show_switcher_setting(state, 5);
}

fn show_switcher_setting_at_ten(state: &mut State) {
    show_switcher_setting(state, 10);
}

fn show_switcher_with_ten_views(state: &mut State) {
    open_scene_shoots(state, 10);
    state.limit_the_switcher(SwitcherLimit::new(10).unwrap());
    state.open_folder_switcher(SwitcherStep::Forward, &mut Tx::default());
}

fn write_scene_photos(folder: &std::path::Path, first_index: u32) {
    for index in first_index..first_index + 4 {
        let picture = crate::synthetic::landscape(index, 320, 213);
        let jpeg = photorig_preview::encode_jpeg(&picture, 80).unwrap();
        std::fs::write(folder.join(format!("_DSC{index:04}.jpg")), jpeg).unwrap();
    }
}

fn show_cropped_grid(state: &mut State) {
    mark_the_first_photos(state);
    crop_a_few_photos(state);
    state.select(1);
}

fn show_cropped_single_view(state: &mut State) {
    crop_a_few_photos(state);
    state.select(1);
    state.open_single_view();
}

fn show_straightened_crop(state: &mut State) {
    crop_a_few_photos(state);
    state.select(4);
    state.open_single_view();
}

fn show_portrait_crop(state: &mut State) {
    crop_a_few_photos(state);
    state.select(6);
    state.open_single_view();
}

fn show_cropped_comparison(state: &mut State) {
    crop_a_few_photos(state);
    state.select(4);
    state.extend_selection_to(6);
    state.apply(Action::CompareView, &mut Tx::default());
}

fn crop_a_few_photos(state: &mut State) {
    let crops = [
        (0, straight_crop(0.12, 0.2, 0.82, 0.9)),
        (1, straight_crop(0.2, 0.1, 0.8, 0.7)),
        (2, straight_crop(0.3, 0.2, 0.7, 0.8)),
        (3, straight_crop(0.1, 0.25, 0.9, 0.75)),
        (4, straightened_crop(0.05, 0.05, 0.95, 0.95, 3.5)),
        (6, straight_crop(0.3, 0.3, 0.7, 0.7)),
        (10, straightened_crop(0.1, 0.1, 0.9, 0.9, -6.0)),
    ];
    for (index, crop) in crops {
        state.photos.stage_crop(index, crop);
    }
    state.select(6);
    state.apply(Action::RotateRight, &mut Tx::default());
}

fn straight_crop(left: f32, top: f32, right: f32, bottom: f32) -> Crop {
    straightened_crop(left, top, right, bottom, 0.0)
}

fn straightened_crop(left: f32, top: f32, right: f32, bottom: f32, angle_degrees: f32) -> Crop {
    Crop {
        left,
        top,
        right,
        bottom,
        angle_degrees,
    }
}

fn toggle_up_to_three_stars(marks: &mut MarkFilter) {
    filterable_ratings()
        .filter(|rating| rating.stars() <= 3)
        .for_each(|rating| marks.toggle_rating(rating));
}

fn mark_the_portrait_photos(state: &mut State) {
    let marks = [
        (3, 5, ColorLabel::Red, true),
        (10, 3, ColorLabel::Blue, true),
    ];
    for (index, rating, label, tagged) in marks {
        state.photos.stage_marks(
            index,
            Rating::new(rating).unwrap_or_default(),
            Some(label),
            tagged,
        );
    }
}

fn show_grid_without_panels(state: &mut State) {
    show_marked_grid(state);
    state.window.panels.sidebar = false;
    state.window.panels.metadata = false;
}

fn show_grid_without_sidebar(state: &mut State) {
    show_marked_grid(state);
    state.window.panels.sidebar = false;
}

fn show_large_thumbnails(state: &mut State) {
    show_marked_grid(state);
    state.apply(Action::ZoomIn, &mut Tx::default());
    state.apply(Action::ZoomIn, &mut Tx::default());
}

fn show_rotated_photos(state: &mut State) {
    state.select(2);
    state.extend_selection_to(3);
    state.apply(Action::RotateRight, &mut Tx::default());
}

fn show_zoomed_single_view(state: &mut State) {
    state.select(2);
    state.open_single_view();
    state.apply(Action::ZoomToggle, &mut Tx::default());
}

fn show_filtered_grid(state: &mut State) {
    mark_the_first_photos(state);
    state.change_mark_filter(
        |marks| {
            filterable_ratings()
                .filter(|rating| rating.stars() <= 2)
                .for_each(|rating| marks.toggle_rating(rating));
        },
        &mut Tx::default(),
    );
    state.select(state.browsing.order().first().unwrap_or(0));
}

fn show_filter_popover(state: &mut State) {
    show_filtered_grid(state);
    state.change_mark_filter(
        |marks| marks.toggle_label(LabelOption::Label(ColorLabel::Red)),
        &mut Tx::default(),
    );
    state.open_filter_popover();
}

fn show_comparison(state: &mut State) {
    mark_the_first_photos(state);
    state.select(2);
    state.extend_selection_to(4);
    state.apply(Action::CompareView, &mut Tx::default());
}

fn show_metadata_settings(state: &mut State) {
    state.settings.code_replacement_files = vec![
        "/home/alex/codes/players.txt".into(),
        "/home/alex/codes/venues.txt".into(),
    ];
    state.metadata_tools.active_template_file = Some("/home/alex/templates/match-day.toml".into());
    state.open_settings(SettingsTab::Metadata);
}

fn show_stacked_caption_start_rules(state: &mut State) {
    let caption = "20261201 EXCLUSIVE: Supporters of FC Example including Jane Doe (23) \
                   march to the ground ahead of the match.";
    state.inspector.editor_mut(Field::Description).text = TextEdit::new("");
    type_into(state, Field::Description, caption);
    show_caption_start_rules(
        state,
        [
            CaptionStartRule::new(RuleKind::Pattern, r"\d{6}(\d{2})?"),
            CaptionStartRule::new(RuleKind::Text, "EXCLUSIVE:"),
        ],
    );
}

fn show_no_caption_start_rules(state: &mut State) {
    show_caption_start_rules(state, []);
}

fn show_invalid_caption_start_pattern(state: &mut State) {
    show_caption_start_rules(state, [CaptionStartRule::new(RuleKind::Pattern, r"\d{6(")]);
    state
        .notices
        .show_problem_details(ProblemSource::CaptionStartRule(0));
}

fn show_caption_start_rules(state: &mut State, rules: impl IntoIterator<Item = CaptionStartRule>) {
    state.settings.caption_start = CaptionStartRules::new(rules);
    show_metadata_settings(state);
}

fn show_keyboard_settings(state: &mut State) {
    state.open_settings(SettingsTab::Keyboard);
}

fn show_editor_settings(state: &mut State) {
    state.settings.editor.command =
        r"C:\Program Files\Adobe\Adobe Photoshop 2027\Photoshop.exe".to_owned();
    state.open_settings(SettingsTab::Editor);
}

fn show_about(state: &mut State) {
    state.open_settings(SettingsTab::About);
}

fn show_filtered_licences(state: &mut State) {
    state.open_settings(SettingsTab::About);
    if let Some(window) = state.overlay.settings_window_mut() {
        window.about.filter = TextEdit::new("serde");
    }
    let serde = (crate::notices::third_party_parts().iter()).position(|part| part.name == "serde");
    if let Some(index) = serde {
        state.show_licence(ShownLicence::ThirdParty(index));
    }
}

fn show_shortcut_list(state: &mut State) {
    mark_the_first_photos(state);
    state.apply(Action::ShowShortcuts, &mut Tx::default());
}

fn show_caption_being_typed(state: &mut State) {
    show_single_view(state);
    state.focus_caption();
    make_room_at_the_caret(state);
    type_into(state, Field::Description, "Coach =jd");
    type_into(state, Field::Description, "=");
}

fn make_room_at_the_caret(state: &mut State) {
    let caption = &mut state.inspector.editor_mut(Field::Description).text;
    let caret = caption.focus;
    caption.insert(" ");
    caption.set_caret(caret);
}

fn show_unresolved_code(state: &mut State) {
    show_single_view(state);
    state.focus_caption();
    type_into(state, Field::Description, "Away fans =xx= ");
    state.expand_field(Field::Description);
}

fn show_keyword_being_typed(state: &mut State) {
    show_single_view(state);
    state.focus_keywords();
    type_into(state, Field::Keywords, "away end");
}

fn show_keyword_suggestions(state: &mut State) {
    show_marked_grid(state);
    state.select(2);
    stage_keyword_suggestions(state);
    state.focus_keywords();
    type_into(state, Field::Keywords, "bu");
}

fn stage_keyword_suggestions(state: &mut State) {
    if let Some(record) = state.photos.record(2) {
        let photo = record.id;
        let mut fields = state.metadata.fields(photo).cloned().unwrap_or_default();
        fields.keywords = ["football", "fans"].map(str::to_owned).to_vec();
        state.metadata.write(vec![(photo, fields)]);
    }
    let keyword_sets: &[(usize, &[&str])] = &[
        (0, &["Bus", "team bus", "Bundesliga"]),
        (1, &["Bus", "team bus", "Bus stop"]),
        (3, &["Bus", "team bus", "Bus stop", "city bus"]),
        (4, &["Bus", "team bus", "city bus"]),
        (5, &["Bundesliga", "bus lane"]),
        (6, &["Bus", "team bus"]),
        (7, &["Bundesliga"]),
    ];
    for &(index, keywords) in keyword_sets {
        let Some(record) = state.photos.record(index) else {
            continue;
        };
        let fields = photorig_core::MetadataFields {
            keywords: keywords
                .iter()
                .map(|keyword| (*keyword).to_owned())
                .collect(),
            ..photorig_core::MetadataFields::default()
        };
        state.metadata.note_scanned_fields(record.id, fields);
    }
}

fn show_every_group_open(state: &mut State) {
    show_single_view(state);
    state.sidebar_layout.open_groups = FoldedGroup::ALL.into_iter().collect();
    state.focus_field(Field::Headline);
}

fn show_several_selected(state: &mut State) {
    show_marked_grid(state);
    type_into(state, Field::Headline, " again");
    state.select_several(vec![2, 3, 4]);
}

fn show_photo_menu_on_several(state: &mut State) {
    show_several_selected(state);
    state.open_photo_menu(
        3,
        rune::PointerPress { x: 420.0, y: 150.0 },
        &mut Tx::default(),
    );
}

fn show_rename_template(state: &mut State) {
    show_several_selected(state);
    state.open_rename();
    if let Some(template) = state.rename_template_mut() {
        *template = rune::TextEdit::new("{date}_{filenamebase}_{sequence}");
    }
}

fn show_shift_capture_time(state: &mut State) {
    show_several_selected(state);
    state.open_shift_time();
    if let Some(seconds) = state.shift_seconds_mut() {
        seconds.text = "3".into();
    }
}

fn show_find_and_replace(state: &mut State) {
    show_marked_grid(state);
    state.select_several((0..12).collect());
    for index in [1, 3, 4, 6, 9] {
        misspell_the_players_name(state, index);
    }
    state.open_find_replace(&mut Tx::default());
    if let Some(find) = state.find_text_mut() {
        find.text = "Jane Doh".into();
    }
    if let Some(replacement) = state.replacement_text_mut() {
        replacement.text = "Jane Doe".into();
    }
    state.find_inputs_changed(&mut Tx::default());
}

fn show_code_viewer(state: &mut State) {
    show_marked_grid(state);
    let file = |name: &str, text: &str| CodeFile {
        name: name.to_owned(),
        table: parse_code_replacement_file(text),
    };
    state
        .metadata_tools
        .stage_code_tables(CodeTables::from_tables(vec![
            file(
                "match-day-codes.txt",
                "dif\tDegerfors IF\tDegerfors\tDIF\n\
             jd23\tJane Doe (23)\tDoe\tJane Doe\n\
             jan7\tJan Example (7)\tExample\tJan Example\tJ. Example\n\
             fcj\tFC Jankowo\tJankowo\n\
             stv\tStora Valla\tDegerfors, Sweden\n",
            ),
            file(
                "sweden-venues.txt",
                "jsa\tJansson Arena\tArena, Sweden\nrsa\tRoyal Stadium\n",
            ),
        ]));
    state.open_code_replacements();
    if let Some(search) = state.code_search_mut() {
        search.text = "jan".into();
    }
    state.code_search_changed();
    state.select_code_cell(1, 2);
}

fn show_wide_code_viewer(state: &mut State) {
    show_marked_grid(state);
    state
        .metadata_tools
        .stage_code_tables(CodeTables::from_tables(vec![CodeFile {
            name: "player-variations.txt".to_owned(),
            table: parse_code_replacement_file(
                "jd23\tJane Doe (23)\tDoe\tJane Doe\tJ. Doe\tJane D. (23)\tDoe, Jane\n\
                 jan7\tJan Example (7)\tExample\tJan Example\tJ. Example\tJan E. (7)\tExample, Jan\n\
                 fcj\tFC Jankowo\tJankowo\n",
            ),
        }]));
    state.open_code_replacements();
    state.select_code_cell(1, 1);
}

fn misspell_the_players_name(state: &mut State, index: usize) {
    let Some(photo) = state.open_metadata(index) else {
        return;
    };
    if let Some(fields) = state.metadata.unsaved_fields_mut(photo) {
        let caption = fields.description.take().unwrap_or_default();
        fields.description = Some(caption.replace("Jane Doe", "Jane Doh"));
    }
}

fn show_shifted_taken_row(state: &mut State) {
    state.select(2);
    let camera_time = chrono::NaiveDate::from_ymd_opt(2026, 12, 1)
        .and_then(|day| day.and_hms_milli_opt(17, 42, 8, 310))
        .expect("a valid sample time");
    state
        .photos
        .stage_capture_time(2, camera_time + chrono::TimeDelta::seconds(3));
    if let Some(photo) = state.photos.record(2).map(|record| record.id) {
        let mut info = crate::sample::shooting_info();
        info.camera_time = Some(camera_time);
        *state.photos.stage_shooting_info(photo) = info;
    }
    state.open_single_view();
}

fn show_pasted_toast(state: &mut State) {
    show_single_view(state);
    type_into(state, Field::Headline, " and march to the ground");
    state.select(3);
    state.apply(Action::PastePreviousMetadata, &mut Tx::default());
}

fn show_ingest_sheet(state: &mut State) {
    let destination = std::path::PathBuf::from("/home/alex/Pictures/2026-12-01 Match day");
    let backup = std::path::PathBuf::from("/mnt/backup/2026-12-01");
    state.ingest.options.destination = Some(destination.clone());
    state.ingest.options.backup = Some(backup.clone());
    state.ingest.options.rename = true;
    state.ingest.options.file_name_template = "{date:%Y%m%d}_{seq}".into();
    state.ingest.options.file_types = IngestFileTypes::Raw;
    state.ingest.options.verify = true;
    state.metadata_tools.active_template_file = Some("/home/alex/templates/match-day.toml".into());
    state.ingest.options.eject_when_done = true;
    state.ingest.options.rename = false;
    let mounted = Card::open(&scene_card_folder_with_a_photo("NIKON D5", "_DSC8359.NEF")).unwrap();
    let added = Card::open(&scene_card_folder("match day raw")).unwrap();
    let added_id = added.id();
    state
        .ingest
        .available
        .add(mounted.clone(), Media::Xqd, CardOrigin::MountedVolume);
    state
        .ingest
        .available
        .add(added, Media::Folder, CardOrigin::AddedFolder);
    record_sample_surveys(state, &mounted, added_id);
    state.ingest.free_space.extend([
        (destination, tenths_of_gigabytes(12_288)),
        (backup, tenths_of_gigabytes(98)),
    ]);
    show_ingest_sheet_keeping_the_sample_figures(state);
}

fn show_ingest_sheet_keeping_the_sample_figures(state: &mut State) {
    state.reset_ingest_form();
    state.overlay.top = Overlay::Ingest;
}

fn record_sample_surveys(state: &mut State, mounted: &Card, added: CardId) {
    let filters = state.ingest.options.ingest_filters();
    let first_file = survey_card(mounted, None, &filters)
        .unwrap()
        .first_file(&filters)
        .cloned();
    let mut mounted_shots = sample_shots(ShotKind::Raw, 412, tenths_of_gigabytes(106));
    mounted_shots[0].first_file = first_file;
    let added_shots = [
        sample_shots(ShotKind::Raw, 120, tenths_of_gigabytes(31)),
        sample_shots(ShotKind::Jpeg, 115, tenths_of_gigabytes(9)),
    ]
    .concat();
    for (card, shots) in [(mounted.id(), mounted_shots), (added, added_shots)] {
        let survey = CardSurvey::of_shots_in_filename_order(shots);
        state.ingest.available.record_survey(card, survey);
    }
}

fn sample_shots(kind: ShotKind, count: u32, total_bytes: u64) -> Vec<SurveyedShot> {
    let shot = SurveyedShot {
        holds_a_clip: false,
        kind,
        locked: false,
        passes_rated_only: None,
        files: vec![SurveyedFile {
            bytes: total_bytes / u64::from(count),
            standing: Standing::New,
        }],
        first_file: None,
    };
    vec![shot; count as usize]
}

fn tenths_of_gigabytes(tenths: u64) -> u64 {
    tenths * (1 << 30) / 10
}

fn scene_card_folder(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join("culling-scene").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn scene_card_folder_with_a_photo(name: &str, photo: &str) -> std::path::PathBuf {
    let folder = scene_card_folder(name);
    let photo_folder = folder.join("DCIM").join("100NIKON");
    std::fs::create_dir_all(&photo_folder).unwrap();
    std::fs::write(photo_folder.join(photo), b"x").unwrap();
    folder
}

fn show_ingest_under_way(state: &mut State) {
    mark_the_first_photos(state);
    show_photos_still_copying(state, 17..60);
    give_voice_memos(state, &[1, 6]);
    show_card_runs(state);
    state.select(2);
}

fn show_card_runs(state: &mut State) {
    let cards = [
        (CardId(1), "NIKON D5", Media::Xqd, 212, 640, 21),
        (CardId(2), "NIKON Z 6", Media::CfExpress, 388, 512, 20),
        (CardId(3), "NIKON D750", Media::Sd, 71, 420, 22),
    ];
    for (card, name, media, done, total, seconds) in cards {
        let bytes = |files: u32| u64::from(files) * 25_000_000;
        let mut run = CardRun::starting(card, name, media);
        run.record_progress(done, total, bytes(done), bytes(total), copied(done));
        run.started -= Duration::from_secs(seconds);
        state.ingest.runs.push(run);
    }
}

fn copied(files: u32) -> FileCounts {
    FileCounts {
        copied: files,
        ..FileCounts::default()
    }
}

fn show_ingest_failures(state: &mut State) {
    mark_the_first_photos(state);
    let mut run = CardRun::starting(CardId(1), "NIKON D5", Media::Xqd);
    let counts = FileCounts {
        copied: 638,
        failed: 2,
        ..FileCounts::default()
    };
    run.record_progress(640, 640, 16_000_000_000, 16_000_000_000, counts);
    let failures = [
        (
            "_DSC8361.NEF",
            "cannot read /media/alex/NIKON D5/DCIM/100NIKON/_DSC8361.NEF: Input/output error (os error 5)",
        ),
        (
            "_DSC8402.NEF",
            "cannot write /home/alex/Pictures/2026-12-01 Match day/_DSC8402.NEF.part: No space left on device (os error 28)",
        ),
    ];
    for (name, reason) in failures {
        run.record_failure(FailedFile {
            name: name.into(),
            reason: reason.into(),
            copied_anyway: false,
        });
    }
    run.finish();
    state.ingest.runs.push(run);
    state
        .notices
        .show_problem_details(ProblemSource::IngestSummary);
}

fn show_ingest_sheet_while_watching(state: &mut State) {
    let watched = watch_scene_folder(state);
    state.ingest.watched[watched].progress.end_batch();
    show_ingest_sheet(state);
}

fn show_watched_folder_idle(state: &mut State) {
    mark_the_first_photos(state);
    let watched = watch_scene_folder(state);
    let progress = &mut state.ingest.watched[watched].progress;
    progress.end_batch();
    progress.incomplete = vec!["_DSC8402.NEF".into()];
}

fn show_watched_folder_copying(state: &mut State) {
    mark_the_first_photos(state);
    show_photos_still_copying(state, 17..60);
    let watched = watch_scene_folder(state);
    let progress = &mut state.ingest.watched[watched].progress;
    progress.end_batch();
    progress.batch_to_start(CardId(4), "FTP inbox", FileBatch::default());
    if let Some(run) = &mut progress.run {
        run.record_progress(3, 8, 75_000_000, 200_000_000, copied(3));
        run.started -= Duration::from_secs(2);
    }
}

fn watch_scene_folder(state: &mut State) -> usize {
    let destination = "/home/alex/Pictures/2026-12-01 Match day".into();
    state.ingest.options.destination.get_or_insert(destination);
    let card = Card::open(&scene_card_folder("FTP inbox")).unwrap();
    state
        .ingest
        .available
        .add(card.clone(), Media::Folder, CardOrigin::AddedFolder);
    state.ingest.available.toggle_watch(card.id());
    let mut progress = WatchProgress::default();
    progress.batch_to_start(card.id(), card.label(), FileBatch::default());
    if let Some(run) = &mut progress.run {
        run.record_progress(42, 42, 1, 1, copied(42));
    }
    let serial = state.ingest.next_watch_serial();
    state.ingest.watched.push(WatchedFolder {
        order: IngestOrder::from_choices(
            &state.ingest.options,
            state.metadata_tools.active_template_file.as_deref(),
            &state.settings.code_replacement_files,
        )
        .unwrap(),
        serial,
        watcher: watch_folder(&card, WatchPace::default(), |_| {}).unwrap(),
        card,
        progress,
    });
    state.ingest.watched.len() - 1
}

fn give_voice_memos(state: &mut State, indices: &[usize]) {
    for &index in indices {
        let record = state.photos.record(index);
        if let Some(voice_memo) = record.map(|record| record.path.with_extension("WAV")) {
            state.photos.stage_voice_memo(index, voice_memo);
        }
    }
}

fn show_resized_panels(state: &mut State) {
    state.window.panels.set_length(PanelEdge::Sidebar, 280.0);
    state.window.panels.set_length(PanelEdge::Metadata, 400.0);
    state.window.panels.set_length(PanelEdge::Filmstrip, 190.0);
    show_filmstrip_marks(state);
}

fn show_copy_field_picker(state: &mut State) {
    show_single_view(state);
    for field in [
        FieldName::Source,
        FieldName::CopyrightNotice,
        FieldName::JobId,
    ] {
        state.toggle_copy_field(field);
    }
    state.open_copy_fields();
}

fn show_template_picker(state: &mut State) {
    show_single_view(state);
    state.metadata_tools.active_template_file = Some("/home/alex/templates/match-day.toml".into());
    let choice = |path: &str, source| TemplateChoice {
        path: path.into(),
        source,
    };
    state.metadata_tools.stage_template_choices(vec![
        choice("/home/alex/templates/match-day.toml", TemplateSource::Saved),
        choice("/home/alex/templates/press-room.xmp", TemplateSource::Saved),
        choice(
            "/home/alex/Downloads/agency-credit.xmp",
            TemplateSource::Recent,
        ),
    ]);
    state.overlay.top = Overlay::TemplatePicker;
}

fn show_template_editor(state: &mut State) {
    show_single_view(state);
    state
        .metadata_tools
        .stage_code_tables(CodeTables::holding(CodeReplacementSet::merged(
            &[parse_code_replacement_file("fce\tFC Example")],
            None,
            None,
        )));
    state.edit_template(EditorStep::New, &mut Tx::default());
    if let Some(editor) = state.overlay.template_editor_mut() {
        editor.show_as_read_from(
            &match_day_template(),
            "/home/alex/templates/match-day.xmp".into(),
        );
        editor.choices = [
            "/home/alex/templates/match-day.xmp",
            "/home/alex/templates/training.xmp",
            "/home/alex/templates/portrait-studio.toml",
        ]
        .map(|path| TemplateChoice {
            path: path.into(),
            source: TemplateSource::Saved,
        })
        .into();
    }
    state.toggle_template_preview();
}

fn match_day_template() -> MetadataTemplate {
    let entry = |field, mode, value| TemplateEntry { field, mode, value };
    let text = |value: &str| TemplateValue::Text(value.to_owned());
    MetadataTemplate {
        entries: vec![
            entry(FieldName::Headline, FieldMode::Replace, text("")),
            entry(
                FieldName::Description,
                FieldMode::Replace,
                text("{date:%Y%m%d} Supporters of =fce= ahead of the derby in {city}."),
            ),
            entry(
                FieldName::Keywords,
                FieldMode::Append,
                TemplateValue::List(vec!["football".into(), "derby".into(), "fans".into()]),
            ),
        ],
        rating: Some(3),
        label: Some(TemplateLabel::Color(ColorLabel::Green)),
        ..MetadataTemplate::default()
    }
}

fn show_template_marks(state: &mut State) {
    show_template_editor(state);
    state.show_editor_tab(EditorTab::Marks);
}

fn show_unsaved_template_question(state: &mut State) {
    show_template_editor(state);
    state.toggle_template_field(FieldName::Headline);
    state.close_template_editor_asking_about_changes(&mut Tx::default());
}

fn show_folder_switcher(state: &mut State) {
    state.open_folder_switcher(SwitcherStep::Forward, &mut Tx::default());
}

fn show_quit_question(state: &mut State) {
    show_ingest_under_way(state);
    state.ask_before_closing();
}

fn show_batch_progress(state: &mut State) {
    mark_the_first_photos(state);
    state.select(2);
    start_a_scene_export(state);
}

fn show_batch_jobs_popover(state: &mut State) {
    show_batch_progress(state);
    let deleting = state
        .batch_jobs
        .start("Deleting 12 photos", JobProgress::Indeterminate, false);
    keep_running_through_the_snapshot(deleting);
    state.toggle_batch_jobs_popover();
}

fn start_a_scene_export(state: &mut State) {
    let progress = JobProgress::Determinate {
        done: 0,
        total: 240,
    };
    let exporting = state
        .batch_jobs
        .start("Exporting to Finals", progress, true);
    exporting.advance(42, Some("_DSC8341.JPG".into()));
    keep_running_through_the_snapshot(exporting);
}

fn keep_running_through_the_snapshot(job: BatchJobHandle) {
    std::mem::forget(job);
}

fn show_voice_memo(state: &mut State) {
    mark_the_first_photos(state);
    give_voice_memos(state, &[2, 4, 7]);
    state.select(2);
    state.open_single_view();
}

fn agency_preset(
    name: &str,
    protocol: Protocol,
    host: &str,
    auto_send_tagged: bool,
    include_xmp_sidecar: bool,
) -> DestinationPreset {
    DestinationPreset {
        id: format!("{name}-id"),
        name: name.into(),
        protocol,
        host: host.into(),
        port: None,
        user: "photographer".into(),
        remote_directory: "/incoming".into(),
        passive_mode: true,
        auth: AuthMethod::Password,
        auto_send_tagged,
        include_xmp_sidecar,
        default_destination: false,
        pinned_certificate: None,
    }
}

fn sample_destination_presets(second_host: &str) -> Vec<DestinationPreset> {
    let mut presets = vec![
        agency_preset(
            "ImageFrank",
            Protocol::Ftp,
            "ftp.imagefrank.example",
            false,
            true,
        ),
        agency_preset("Reuters", Protocol::Sftp, second_host, true, false),
    ];
    presets[0].default_destination = true;
    presets
}

fn sample_upload_presets(state: &mut State) {
    state
        .uploads_ui
        .stage_presets(sample_destination_presets("sftp.reuters.example"));
}

fn show_upload_settings(state: &mut State) {
    mark_the_first_photos(state);
    sample_upload_presets(state);
    state.open_settings(SettingsTab::Upload);
    state.start_editing_preset(0);
}

// 20 December 2026, 12:00 UTC.
const SAMPLE_DEV_BUILT: u64 = 1_797_768_000;
const SCENE_HOST_KEY_FINGERPRINT: &str = "SHA256:k3Qv9TfA2mXcLp0eHs7WbN4ryG1uZq8dEj5oVt6i";

fn edit_the_sftp_destination_of_a_desk(state: &mut State) {
    state
        .uploads_ui
        .stage_presets(sample_destination_presets("ftp.example-desk.com"));
    state.open_settings(SettingsTab::Upload);
    state.start_editing_preset(1);
}

fn scene_host_key() -> photorig_transfer::ServerIdentity {
    photorig_transfer::ServerIdentity {
        fingerprint: SCENE_HOST_KEY_FINGERPRINT.to_owned(),
        subject: None,
        issuer: None,
    }
}

fn show_untrusted_sftp_host_key(state: &mut State) {
    edit_the_sftp_destination_of_a_desk(state);
    if let Some(draft) = state.preset_draft_mut() {
        draft.test =
            crate::state::ConnectionTest::Untrusted(crate::upload::connection_test::TrustPrompt {
                problem: photorig_transfer::TrustProblem::HostKeyNotTrusted,
                identity: scene_host_key(),
                action: crate::upload::connection_test::TrustAction::RememberHostKey {
                    host: "ftp.example-desk.com".into(),
                    port: 22,
                    key: String::new(),
                },
            });
    }
}

fn show_trusted_sftp_host_key(state: &mut State) {
    edit_the_sftp_destination_of_a_desk(state);
    if let Some(draft) = state.preset_draft_mut() {
        draft.test = crate::state::ConnectionTest::Connected(Some(scene_host_key()));
    }
}

fn show_upload_dialog(state: &mut State) {
    mark_the_first_photos(state);
    sample_upload_presets(state);
    state.select_several(vec![0, 2, 3]);
    state.open_upload_dialog();
    let options = crate::send::SendOptions {
        if_exists: photorig_transfer::IfExists::RenameUniquely,
        transmit: crate::send::Transmit::SavedAsJpeg,
        jpeg_quality: 85,
        size_limit_megabytes: Some(2.0),
        resize_long_edge: Some(2048),
        metadata_template: Some("/home/photographer/templates/agency.toml".into()),
        rename_template: "{filenamebase}-{seq:4}".into(),
        next_sequence: 12,
        save_copy: true,
        upload_log_folder: Some("/home/photographer/logs".into()),
        ..crate::send::SendOptions::default()
    };
    if let Some(dialog) = state.overlay.upload_dialog_mut() {
        dialog.use_options(&options);
    }
}

fn show_upload_watermark(state: &mut State) {
    mark_the_first_photos(state);
    sample_upload_presets(state);
    state.select_several(vec![0, 2, 3]);
    state.open_upload_dialog();
    let options = crate::send::SendOptions {
        transmit: crate::send::Transmit::SavedAsJpeg,
        jpeg_quality: 85,
        resize_long_edge: Some(2048),
        watermark: Some(crate::send::Watermark {
            mark: crate::send::WatermarkMark::Logo {
                file: "/home/photographer/logos/logo.png".into(),
            },
            position: crate::send::GridPosition::BottomRight,
            size_percent: 20,
            opacity_percent: 60,
        }),
        metadata_template: Some("/home/photographer/templates/agency.toml".into()),
        ..crate::send::SendOptions::default()
    };
    if let Some(dialog) = state.overlay.upload_dialog_mut() {
        dialog.use_options(&options);
    }
}

fn show_uploads_mid_send(state: &mut State) {
    mark_the_first_photos(state);
    state.uploads.replace_jobs(vec![
        sample_upload_job(3, "DSC_8337.jpg", UploadPhase::Succeeded, 1.0, None),
        sample_upload_job(
            2,
            "DSC_8336.NEF",
            UploadPhase::Failed,
            0.0,
            Some(
                "the server rejected the request: 421 Could not listen for passive connection: invalid passive IP",
            ),
        ),
        sample_upload_job(1, "DSC_8335.NEF", UploadPhase::Queued, 0.0, None),
        sample_upload_job(0, "DSC_8334-0002.NEF", UploadPhase::Sending, 0.2, None),
    ]);
    for (image, mark) in [
        (3, UploadMark::Sent),
        (4, UploadMark::Sending),
        (5, UploadMark::Sending),
        (6, UploadMark::Failed),
    ] {
        let photo = state.photos.records()[image].path.clone();
        state.uploads.marks.set_mark(photo, mark);
    }
    state.uploads_ui.stage_panel_open(true);
}

fn show_uploads_after_a_restart(state: &mut State) {
    mark_the_first_photos(state);
    state.uploads.replace_jobs(vec![
        sample_upload_job(
            0,
            "DSC_8334-0002.NEF",
            UploadPhase::Failed,
            0.0,
            Some("source file missing"),
        ),
        sample_upload_job(1, "DSC_8335.NEF", UploadPhase::Queued, 0.0, None),
        sample_upload_job(2, "DSC_8336.NEF", UploadPhase::Queued, 0.0, None),
        sample_upload_job(3, "DSC_8337.NEF", UploadPhase::Queued, 0.0, None),
    ]);
    for (image, mark) in [
        (1, UploadMark::Sent),
        (2, UploadMark::Sent),
        (3, UploadMark::Sent),
        (4, UploadMark::Sending),
        (5, UploadMark::Sending),
        (6, UploadMark::Sending),
        (7, UploadMark::Failed),
    ] {
        let photo = state.photos.records()[image].path.clone();
        state.uploads.marks.set_mark(photo, mark);
    }
    state.uploads_ui.stage_panel_open(true);
}

fn show_photos_sent_twice_and_failed(state: &mut State) {
    mark_the_first_photos(state);
    let sends = [
        (2, KeptMark::Sent, 5, "Club Dropbox"),
        (2, KeptMark::Sent, 32, "TT Bild FTP"),
        (6, KeptMark::Failed, 33, "TT Bild FTP"),
    ];
    for (image, outcome, minute, destination) in sends {
        let photo = state.photos.records()[image].path.clone();
        let attempt = SendAttempt {
            outcome,
            details: Some(SendDetails {
                finished_at: afternoon_of_the_seventh(minute),
                destination: Arc::from(destination),
            }),
        };
        state.uploads.marks.add_send(photo, attempt);
    }
}

fn afternoon_of_the_seventh(minute: u32) -> DateTime<Utc> {
    (Local
        .with_ymd_and_hms(2026, 12, 7, 14, minute, 0)
        .earliest())
    .expect("2 pm on 7 December is a real local time")
    .with_timezone(&Utc)
}

fn show_crash_notice(state: &mut State) {
    mark_the_first_photos(state);
    state.notices.show_unannounced_crash(
        "PhotoRig crash log\nMessage: index out of bounds\nLocation: crates/app/src/state/grid.rs:88:9"
            .to_owned(),
    );
}

fn sample_upload_job(
    id: u64,
    file_name: &str,
    phase: UploadPhase,
    fraction: f32,
    failure: Option<&str>,
) -> UploadJobView {
    const FILE_BYTES: u64 = 17_301_504;
    UploadJobView {
        job: JobId(id),
        file_name: file_name.into(),
        destination_name: "ImageFrank".into(),
        phase,
        bytes_sent: (FILE_BYTES as f32 * fraction) as u64,
        bytes_total: FILE_BYTES,
        failure: failure.map(str::to_owned),
    }
}

fn type_into(state: &mut State, field: Field, text: &str) {
    state.inspector.editor_mut(field).text.insert(text);
    state.field_typed(field, Some(InputCause::Typed));
}

fn show_exposure_and_histogram(state: &mut State) {
    state.select(2);
    state.open_single_view();
}

fn show_info_row_switches(state: &mut State) {
    hide_size_camera_and_focal(state);
    state.select(2);
    state.open_settings(SettingsTab::Display);
}

fn show_inspector_with_rows_hidden(state: &mut State) {
    hide_size_camera_and_focal(state);
    show_exposure_and_histogram(state);
}

fn hide_size_camera_and_focal(state: &mut State) {
    for row in [InfoRow::Size, InfoRow::Camera, InfoRow::Focal] {
        state.settings.general.hidden_info_rows.toggle(row);
    }
}

fn show_focus_point(state: &mut State) {
    show_focus_point_at(state, 0.62, 0.45, Vec::new());
}

fn show_several_focus_points(state: &mut State) {
    let neighbours = [(0.682, 0.45), (0.558, 0.45), (0.62, 0.36), (0.62, 0.54)];
    show_focus_point_at(state, 0.62, 0.45, neighbours.to_vec());
}

fn show_zoom_on_focus_point(state: &mut State) {
    show_focus_point_at(state, 0.62, 0.45, Vec::new());
    state.apply(Action::ZoomToggle, &mut Tx::default());
}

fn show_focus_point_at(state: &mut State, x: f32, y: f32, others: Vec<(f32, f32)>) {
    state.settings.general.show_focus_point = true;
    state.select(2);
    let area = |(center_x, center_y): (f32, f32), width: f32| FocusArea {
        center_x,
        center_y,
        width,
        height: width * 1.5,
    };
    let focus = FocusPoints {
        primary: Some(area((x, y), 0.06)),
        others: others.into_iter().map(|at| area(at, 0.03)).collect(),
    };
    if let Some(record) = state.photos.record(2) {
        let mut info = crate::sample::shooting_info();
        info.focus = focus;
        *state.photos.stage_shooting_info(record.id) = info;
    }
    state.open_single_view();
}

fn show_clipped_highlights(state: &mut State) {
    show_exposure_and_histogram(state);
    state.apply_loader_events(&mut Tx::default());
    let blown_sky: Vec<u8> = (0..400u32 * 100)
        .flat_map(|pixel| match pixel % 5 {
            0 => [255, 255, 255, 255],
            _ => {
                let level = (40 + pixel / 400 + (pixel % 400) / 3) as u8;
                [level, level, level, 255]
            }
        })
        .collect();
    let picture = photorig_preview::RgbaImage {
        width: 400,
        height: 100,
        pixels: blown_sky,
    };
    state.keep_histogram(
        2,
        Box::new(crate::histogram::Histogram::of_luminance(&picture)),
        crate::histogram::PictureKind::File,
    );
}

fn sample_dev_build(commit: &str, built: u64) -> DevBuild {
    DevBuild {
        commit: commit.repeat(8),
        built,
        run: 1,
        files: Vec::new(),
    }
}

fn sample_dev_list() -> DevList {
    let pull_request = |number, title: &str, build| DevPullRequest {
        number,
        title: title.to_owned(),
        build,
    };
    let pulls = vec![
        pull_request(
            291,
            "Sort the grid by rating",
            Some(sample_dev_build("9d04c", SAMPLE_DEV_BUILT)),
        ),
        pull_request(
            288,
            "Keep the loupe zoom between photos",
            Some(sample_dev_build("5aa8e", SAMPLE_DEV_BUILT)),
        ),
        pull_request(285, "Read voice memos from a second card slot", None),
    ];
    let main = sample_dev_build("c41f7", SAMPLE_DEV_BUILT);
    let release = "dev-builds-101".to_owned();
    DevList::new(SAMPLE_DEV_BUILT + 3600, release, Some(main), pulls)
}

struct StillDevBuilds {
    running: DevSource,
}

impl UpdateSource for StillDevBuilds {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem> {
        Ok(None)
    }

    fn download(
        &self,
        _: &std::sync::mpsc::Sender<photorig_update::DownloadProgress>,
    ) -> Result<(), UpdateProblem> {
        Ok(())
    }

    fn install(&self) -> Result<Installed, UpdateProblem> {
        Err(UpdateProblem::NothingDownloaded)
    }

    fn start_new_version(
        &self,
        _relaunch: &photorig_update::Relaunch,
    ) -> Result<(), UpdateProblem> {
        Err(UpdateProblem::NothingDownloaded)
    }

    fn running_dev_build(&self) -> Option<DevIdentity> {
        Some(DevIdentity {
            source: self.running,
            commit: "5e7b2".repeat(8),
            built: SAMPLE_DEV_BUILT - 86_400,
        })
    }

    fn dev_list(&self) -> Option<Arc<DevList>> {
        Some(Arc::new(sample_dev_list()))
    }
}

const SAMPLE_DEV_PULL_REQUEST: DevSource = DevSource::PullRequest(288);

fn show_dev_builds(state: &mut State, running: DevSource, status: UpdateStatus) {
    mark_the_first_photos(state);
    state
        .updates
        .use_source(Arc::new(StillDevBuilds { running }));
    state.settings.updates.check_at_startup = Some(true);
    state.updates.status = status;
    state.open_settings(SettingsTab::About);
}

fn show_dev_about_with_a_pull_request_picked(state: &mut State) {
    show_dev_builds(state, DevSource::Main, UpdateStatus::UpToDate);
    state.updates.pick_build(SAMPLE_DEV_PULL_REQUEST);
}

fn show_dev_about_with_the_picker_open(state: &mut State) {
    show_dev_about_with_a_pull_request_picked(state);
    state.updates.open_build_picker(true);
}

fn merged_offer() -> UpdateStatus {
    UpdateStatus::Available(UpdateOffer {
        name: crate::dev_builds::name_of(DevSource::Main, Some(&sample_dev_list())),
        notes: String::new(),
        kind: OfferKind::MainAfter {
            closed_pull_request: 279,
        },
    })
}

fn show_dev_about_on_a_merged_pull_request(state: &mut State) {
    show_dev_builds(state, DevSource::PullRequest(279), merged_offer());
}

fn show_notice_of_a_merged_pull_request(state: &mut State) {
    show_update_notice(state, merged_offer());
}

struct StillUpdates;

impl UpdateSource for StillUpdates {
    fn check(&self) -> Result<Option<UpdateOffer>, UpdateProblem> {
        Ok(None)
    }

    fn download(
        &self,
        _: &std::sync::mpsc::Sender<photorig_update::DownloadProgress>,
    ) -> Result<(), UpdateProblem> {
        Ok(())
    }

    fn install(&self) -> Result<Installed, UpdateProblem> {
        Err(UpdateProblem::NothingDownloaded)
    }

    fn start_new_version(
        &self,
        _relaunch: &photorig_update::Relaunch,
    ) -> Result<(), UpdateProblem> {
        Err(UpdateProblem::NothingDownloaded)
    }
}

fn sample_update_offer() -> UpdateOffer {
    UpdateOffer {
        name: "PhotoRig 0.2.0".to_owned(),
        kind: OfferKind::Release,
        notes: readable_release_notes(
            "## What's Changed\n\
             * Ingest skips cards it has already copied by @filipkauffeldt in https://github.com/filipkauffeldt/photorig/pull/118\n\
             * Faster previews for Nikon Z 8 NEFs by @filipkauffeldt in https://github.com/filipkauffeldt/photorig/pull/123\n\
             * Uploads resume after a restart by @filipkauffeldt in https://github.com/filipkauffeldt/photorig/pull/127\n\
             * The About tab lists every licence by @filipkauffeldt in https://github.com/filipkauffeldt/photorig/pull/104\n\
             \n\
             **Full Changelog**: https://github.com/filipkauffeldt/photorig/compare/v0.1.0...v0.2.0",
        ),
    }
}

fn sample_download_progress() -> photorig_update::DownloadProgress {
    photorig_update::DownloadProgress {
        received_bytes: 23_400_000,
        total_bytes: Some(61_800_000),
    }
}

fn show_about_with_updates(state: &mut State, status: UpdateStatus) {
    state.updates.use_source(Arc::new(StillUpdates));
    state.settings.updates.check_at_startup = Some(true);
    state.updates.status = status;
    state.open_settings(SettingsTab::About);
}

fn show_update_notice(state: &mut State, status: UpdateStatus) {
    mark_the_first_photos(state);
    state.updates.use_source(Arc::new(StillUpdates));
    state.updates.status = status;
    state.updates.notice_shown = true;
}

fn show_update_question(state: &mut State) {
    mark_the_first_photos(state);
    state.updates.use_source(Arc::new(StillUpdates));
    state.overlay.top = Overlay::UpdateQuestion;
}

fn show_up_to_date(state: &mut State) {
    show_about_with_updates(state, UpdateStatus::UpToDate);
}

fn show_available_update(state: &mut State) {
    show_about_with_updates(state, UpdateStatus::Available(sample_update_offer()));
}

fn show_update_downloading(state: &mut State) {
    let offer = sample_update_offer();
    let progress = sample_download_progress();
    show_about_with_updates(state, UpdateStatus::Downloading { offer, progress });
}

fn show_update_ready_to_restart(state: &mut State) {
    show_about_with_updates(state, UpdateStatus::ReadyToRestart(sample_update_offer()));
}

fn show_failed_update_check(state: &mut State) {
    let message = "can't reach the update server: connection refused".to_owned();
    show_about_with_updates(state, UpdateStatus::CheckFailed(message));
}

fn show_notice_of_an_available_update(state: &mut State) {
    show_update_notice(state, UpdateStatus::Available(sample_update_offer()));
}

fn show_notice_while_downloading(state: &mut State) {
    let offer = sample_update_offer();
    let progress = sample_download_progress();
    show_update_notice(state, UpdateStatus::Downloading { offer, progress });
}

fn show_notice_ready_to_restart(state: &mut State) {
    show_update_notice(state, UpdateStatus::ReadyToRestart(sample_update_offer()));
}

fn show_notice_of_a_failed_download(state: &mut State) {
    let offer = sample_update_offer();
    let message = "the download's signature doesn't match, so it was discarded".to_owned();
    show_update_notice(state, UpdateStatus::Failed { offer, message });
}

fn show_notice_of_an_opened_disk_image(state: &mut State) {
    let offer = sample_update_offer();
    let path = std::path::PathBuf::from("Downloads/photorig-0.2.0-mac-arm64.dmg");
    show_update_notice(state, UpdateStatus::DiskImageOpened { offer, path });
}

fn show_whats_new(state: &mut State) {
    show_notice_of_an_available_update(state);
    state.open_release_notes();
}

fn show_about_in_a_development_build(state: &mut State) {
    state.open_settings(SettingsTab::About);
}
