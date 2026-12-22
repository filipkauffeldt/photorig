use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};

use photorig_meta::{FieldName, FieldSelection};
use serde::{Deserialize, Deserializer, Serialize};

use crate::folder_identity::{
    FolderSet, ViewedFolders, plain_folder, resolved_without_duplicates, same_folder,
    without_duplicates,
};
use crate::info_rows::HiddenInfoRows;
use crate::metadata::CaptionStartRules;
use crate::saved_filters::SavedFilter;
use crate::send::SendOptions;
use crate::theme::size;

const VIEWS_KEPT_BEYOND_THE_LISTED_FOLDERS: usize = 8;
pub(crate) const FEWEST_FOLDERS_FOR_ALL: usize = 2;
const MOST_RECENT_TEMPLATES: usize = 8;
// PhotoRig 0.x rejects a whole settings file whose `copy_fields` names a field it does not know,
// so that key holds only the fields it knows: the first of `FieldName::ALL`.
const FIELDS_UNDER_THE_FIRST_COPY_KEY: usize = 23;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    #[serde(with = "crate::saved_path::list")]
    pub(crate) code_replacement_files: Vec<PathBuf>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) metadata_template: Option<PathBuf>,
    pub(crate) caption_start: CaptionStartRules,
    #[serde(flatten)]
    pub(crate) copy_fields: CopyFields,
    #[serde(with = "crate::saved_path::list")]
    pub(crate) recent_templates: Vec<PathBuf>,
    #[serde(
        skip_serializing_if = "Vec::is_empty",
        with = "crate::saved_path::list"
    )]
    forgotten_templates: Vec<PathBuf>,
    #[serde(with = "crate::saved_path::list")]
    pub(crate) recent_folders: Vec<PathBuf>,
    #[serde(with = "crate::saved_path::list")]
    pub(crate) folders_by_recency: Vec<PathBuf>,
    pub(crate) views_by_recency: Vec<ViewedFolders>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    views_hidden_from_the_switcher: Vec<ViewedFolders>,
    #[serde(
        rename = "last_opened_folder",
        skip_serializing,
        with = "crate::saved_path::option"
    )]
    retired_last_opened_folder: Option<PathBuf>,
    pub(crate) general: General,
    pub(crate) panels: Panels,
    pub(crate) editor: ExternalEditor,
    pub(crate) ingest: IngestDefaults,
    pub(crate) uploads: UploadPreferences,
    pub(crate) dialog_folders: DialogFolders,
    pub(crate) updates: UpdatePreferences,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) saved_filters: Vec<SavedFilter>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct UpdatePreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) check_at_startup: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct DialogFolders {
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) folders: Option<PathBuf>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) setup_files: Option<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct UploadPreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) last_destination: Option<String>,
    pub(crate) options: BTreeMap<String, SendOptions>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(from = "SavedCopyFields", into = "SavedCopyFields")]
pub(crate) struct CopyFields(Vec<FieldName>);

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct SavedCopyFields {
    copy_fields: Vec<FieldName>,
    copy_added_fields: Option<Vec<FieldName>>,
}

impl Default for SavedCopyFields {
    fn default() -> Self {
        Self {
            copy_fields: FieldName::ALL[..FIELDS_UNDER_THE_FIRST_COPY_KEY].to_vec(),
            copy_added_fields: None,
        }
    }
}

impl From<SavedCopyFields> for CopyFields {
    fn from(saved: SavedCopyFields) -> Self {
        let (first, added) = FieldName::ALL.split_at(FIELDS_UNDER_THE_FIRST_COPY_KEY);
        // Without the second key, whoever had every field checked gets the new ones too.
        let checked_added = saved.copy_added_fields.unwrap_or_else(|| {
            let had_every_field = first.iter().all(|field| saved.copy_fields.contains(field));
            match had_every_field {
                true => added.to_vec(),
                false => Vec::new(),
            }
        });
        Self([saved.copy_fields, checked_added].concat())
    }
}

impl From<CopyFields> for SavedCopyFields {
    fn from(fields: CopyFields) -> Self {
        let first = &FieldName::ALL[..FIELDS_UNDER_THE_FIRST_COPY_KEY];
        let (copy_fields, added) = (fields.0.into_iter()).partition(|field| first.contains(field));
        Self {
            copy_fields,
            copy_added_fields: Some(added),
        }
    }
}

impl Default for CopyFields {
    fn default() -> Self {
        Self::all()
    }
}

impl CopyFields {
    pub(crate) fn all() -> Self {
        Self(FieldName::ALL.to_vec())
    }

    pub(crate) fn none() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn contains(&self, field: FieldName) -> bool {
        self.0.contains(&field)
    }

    pub(crate) fn selection(&self) -> FieldSelection {
        FieldSelection::only(&self.0)
    }

    pub(crate) fn toggle(&mut self, field: FieldName) {
        let checked: Vec<FieldName> = FieldName::ALL
            .into_iter()
            .filter(|&candidate| self.contains(candidate) != (candidate == field))
            .collect();
        self.0 = checked;
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SettingsError {
    #[error("could not read {path}")]
    Unreadable {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("invalid settings {path}: {message}")]
    Invalid { path: PathBuf, message: String },
}

pub(crate) fn load(path: &Path) -> Result<Settings, SettingsError> {
    let toml_text = match std::fs::read_to_string(path) {
        Ok(toml_text) => toml_text,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Settings::default()),
        Err(error) if error.kind() == ErrorKind::InvalidData => {
            return Err(SettingsError::Invalid {
                path: path.to_owned(),
                message: error.to_string(),
            });
        }
        Err(source) => {
            return Err(SettingsError::Unreadable {
                path: path.to_owned(),
                source,
            });
        }
    };
    let settings: Settings =
        toml::from_str(&toml_text).map_err(|source| SettingsError::Invalid {
            path: path.to_owned(),
            message: source.to_string(),
        })?;
    Ok(settings
        .with_one_recency_order()
        .with_recent_folders_deduplicated()
        .with_views_ranked_like_the_folders_when_none_were_kept()
        .with_one_active_template()
        .with_send_size_limits_in_range()
        .with_the_filmstrip_off_its_old_default())
}

impl Settings {
    fn with_the_filmstrip_off_its_old_default(mut self) -> Self {
        if self.panels.filmstrip_height == size::STRIP_BEFORE_DENSER {
            self.panels
                .set_length(PanelEdge::Filmstrip, PanelEdge::Filmstrip.default_length());
        }
        self
    }

    fn with_send_size_limits_in_range(mut self) -> Self {
        self.uploads.options = std::mem::take(&mut self.uploads.options)
            .into_iter()
            .map(|(destination, options)| (destination, options.with_size_limit_in_range()))
            .collect();
        self
    }

    fn with_one_active_template(mut self) -> Self {
        if let Some(ingest_choice) = self.ingest.retired_ingest_template.take() {
            self.metadata_template = Some(ingest_choice);
        }
        self
    }

    pub(crate) fn to_toml(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    pub(crate) fn remember_template(&mut self, template: PathBuf) {
        self.recent_templates.retain(|known| *known != template);
        self.forgotten_templates.retain(|known| *known != template);
        self.recent_templates.insert(0, template);
        self.recent_templates.truncate(MOST_RECENT_TEMPLATES);
    }

    pub(crate) fn forget_template(&mut self, template: &Path) {
        self.recent_templates.retain(|known| known != template);
        if !self.has_forgotten_template(template) {
            self.forgotten_templates.push(template.to_owned());
        }
    }

    pub(crate) fn has_forgotten_template(&self, template: &Path) -> bool {
        self.forgotten_templates
            .iter()
            .any(|known| known == template)
    }

    pub(crate) fn remember_folder(&mut self, folder: PathBuf) {
        let folder = plain_folder(&folder);
        self.folders_by_recency = self.recency_with_folder_first(&folder);
        if !lists(&self.recent_folders, &folder) {
            self.recent_folders.insert(0, folder.clone());
        }
        self.remember_view(ViewedFolders::one(&folder));
    }

    pub(crate) fn remember_view(&mut self, viewed: ViewedFolders) {
        self.views_hidden_from_the_switcher
            .retain(|hidden| *hidden != viewed);
        self.views_by_recency.retain(|known| *known != viewed);
        self.views_by_recency.insert(0, viewed);
        self.views_by_recency.truncate(self.room_for_views());
    }

    pub(crate) fn views_most_recently_opened_first(&self) -> Vec<ViewedFolders> {
        let mut views: Vec<ViewedFolders> = (self.views_by_recency.iter())
            .filter(|viewed| self.can_show(viewed))
            .cloned()
            .collect();
        for folder in self.folders_most_recently_opened_first() {
            let single = ViewedFolders::one(&folder);
            if !views.contains(&single) {
                views.push(single);
            }
        }
        views
    }

    pub(crate) fn remove_from_the_switcher(&mut self, viewed: &ViewedFolders) {
        match viewed.is_a_set_of_folders() {
            true => self.views_by_recency.retain(|known| known != viewed),
            false => self.hide_from_the_switcher(viewed),
        }
    }

    fn hide_from_the_switcher(&mut self, viewed: &ViewedFolders) {
        if !self.hides_from_the_switcher(viewed) {
            self.views_hidden_from_the_switcher.push(viewed.clone());
        }
    }

    pub(crate) fn hides_from_the_switcher(&self, viewed: &ViewedFolders) -> bool {
        self.views_hidden_from_the_switcher.contains(viewed)
    }

    pub(crate) fn can_show(&self, viewed: &ViewedFolders) -> bool {
        match viewed {
            ViewedFolders::All => self.recent_folders.len() >= FEWEST_FOLDERS_FOR_ALL,
            ViewedFolders::These(set) => {
                !set.is_empty() && set.folders().iter().all(|folder| self.lists_folder(folder))
            }
        }
    }

    fn room_for_views(&self) -> usize {
        self.recent_folders.len() + VIEWS_KEPT_BEYOND_THE_LISTED_FOLDERS
    }

    fn insert_view_after(&mut self, earlier: &ViewedFolders, viewed: ViewedFolders) {
        if self.views_by_recency.contains(&viewed) {
            return;
        }
        let place = (self.views_by_recency.iter())
            .position(|known| known == earlier)
            .map_or(self.views_by_recency.len(), |position| position + 1);
        self.views_by_recency.insert(place, viewed);
    }

    pub(crate) fn lists_folder(&self, folder: &Path) -> bool {
        lists(&self.recent_folders, folder)
    }

    pub(crate) fn remember_subfolders(&mut self, parent: &Path, subfolders_by_name: &[PathBuf]) {
        let unlisted: Vec<PathBuf> = (subfolders_by_name.iter())
            .filter(|folder| !self.lists_folder(folder))
            .cloned()
            .collect();
        self.folders_by_recency = self.recency_with_unlisted_following(parent, subfolders_by_name);
        list_among_their_siblings(&mut self.recent_folders, parent, subfolders_by_name);
        let mut earlier = ViewedFolders::one(parent);
        for subfolder in unlisted {
            let viewed = ViewedFolders::one(&plain_folder(&subfolder));
            self.insert_view_after(&earlier, viewed.clone());
            earlier = viewed;
        }
    }

    pub(crate) fn forget_folder(&mut self, folder: &Path) {
        self.recent_folders
            .retain(|known| !same_folder(known, folder));
        self.folders_by_recency
            .retain(|known| !same_folder(known, folder));
        self.views_by_recency
            .retain(|known| !known.involves(folder));
        self.views_hidden_from_the_switcher
            .retain(|hidden| !hidden.involves(folder));
    }

    pub(crate) fn folders_most_recently_opened_first(&self) -> Vec<PathBuf> {
        let ranked_then_unranked = self.folders_by_recency.iter().chain(&self.recent_folders);
        without_duplicates(ranked_then_unranked.cloned())
            .into_iter()
            .filter(|folder| lists(&self.recent_folders, folder))
            .collect()
    }

    pub(crate) fn view_to_reopen(&self) -> Option<ViewedFolders> {
        self.views_most_recently_opened_first().into_iter().next()
    }

    fn recency_with_folder_first(&self, folder: &Path) -> Vec<PathBuf> {
        let mut by_recency = self.folders_most_recently_opened_first();
        by_recency.retain(|known| !same_folder(known, folder));
        by_recency.insert(0, folder.to_owned());
        by_recency
    }

    fn recency_with_unlisted_following(&self, parent: &Path, folders: &[PathBuf]) -> Vec<PathBuf> {
        let mut by_recency = self.folders_most_recently_opened_first();
        let after_the_parent =
            position_of(&by_recency, parent).map_or(by_recency.len(), |position| position + 1);
        let unlisted: Vec<PathBuf> = folders
            .iter()
            .filter(|folder| !self.lists_folder(folder))
            .map(|folder| plain_folder(folder))
            .collect();
        by_recency.splice(after_the_parent..after_the_parent, unlisted);
        by_recency
    }

    fn with_one_recency_order(mut self) -> Self {
        if let Some(last_opened) = self.retired_last_opened_folder.take() {
            self.folders_by_recency.insert(0, last_opened);
        }
        self
    }

    fn with_views_ranked_like_the_folders_when_none_were_kept(mut self) -> Self {
        if self.views_by_recency.is_empty() {
            self.views_by_recency = (self.folders_by_recency.iter())
                .map(|folder| ViewedFolders::These(FolderSet::one(folder)))
                .collect();
        }
        self
    }

    fn with_recent_folders_deduplicated(self) -> Self {
        Self {
            recent_folders: resolved_without_duplicates(self.recent_folders),
            folders_by_recency: resolved_without_duplicates(self.folders_by_recency),
            ..self
        }
    }
}

fn lists(folders: &[PathBuf], wanted: &Path) -> bool {
    position_of(folders, wanted).is_some()
}

fn position_of(folders: &[PathBuf], wanted: &Path) -> Option<usize> {
    folders
        .iter()
        .position(|folder| same_folder(folder, wanted))
}

fn list_among_their_siblings(listed: &mut Vec<PathBuf>, parent: &Path, subfolders: &[PathBuf]) {
    let mut previous = None;
    for subfolder in subfolders {
        let position = position_of(listed, subfolder).unwrap_or_else(|| {
            let free = match previous {
                Some(previous) => previous + 1,
                None => place_of_the_first_subfolder(listed, parent, subfolders),
            };
            listed.insert(free, plain_folder(subfolder));
            free
        });
        previous = Some(position);
    }
}

fn place_of_the_first_subfolder(
    listed: &[PathBuf],
    parent: &Path,
    subfolders: &[PathBuf],
) -> usize {
    let before_a_listed_sibling = subfolders
        .iter()
        .find_map(|subfolder| position_of(listed, subfolder));
    before_a_listed_sibling
        .or_else(|| position_of(listed, parent).map(|position| position + 1))
        .unwrap_or(listed.len())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct General {
    pub(crate) auto_advance: bool,
    pub(crate) show_crop: bool,
    pub(crate) show_focus_point: bool,
    pub(crate) show_focus_peaking: bool,
    pub(crate) sort: SortOrder,
    pub(crate) reverse_sort: bool,
    pub(crate) thumbnails_per_row: ThumbnailsPerRow,
    pub(crate) multiple_folders: MultipleFolders,
    pub(crate) file_name_truncation: NameTruncation,
    pub(crate) folder_name_truncation: NameTruncation,
    pub(crate) folders_in_switcher: SwitcherLimit,
    pub(crate) hidden_info_rows: HiddenInfoRows,
    pub(crate) show_cameras_in_sidebar: bool,
    pub(crate) show_filters_in_sidebar: bool,
}

impl Default for General {
    fn default() -> Self {
        Self {
            auto_advance: false,
            show_crop: true,
            show_focus_point: false,
            show_focus_peaking: false,
            sort: SortOrder::default(),
            reverse_sort: false,
            thumbnails_per_row: ThumbnailsPerRow::default(),
            multiple_folders: MultipleFolders::default(),
            file_name_truncation: NameTruncation::End,
            folder_name_truncation: NameTruncation::Start,
            folders_in_switcher: SwitcherLimit::default(),
            hidden_info_rows: HiddenInfoRows::default(),
            show_cameras_in_sidebar: true,
            show_filters_in_sidebar: false,
        }
    }
}

impl General {
    pub(crate) fn sorting(&self) -> Sorting {
        Sorting {
            order: self.sort,
            reversed: self.reverse_sort,
        }
    }

    pub(crate) fn truncation_of(&self, names: NameKind) -> NameTruncation {
        match names {
            NameKind::File => self.file_name_truncation,
            NameKind::Folder => self.folder_name_truncation,
        }
    }

    fn truncation_of_mut(&mut self, names: NameKind) -> &mut NameTruncation {
        match names {
            NameKind::File => &mut self.file_name_truncation,
            NameKind::Folder => &mut self.folder_name_truncation,
        }
    }

    pub(crate) fn truncate_names(&mut self, names: NameKind, truncation: NameTruncation) {
        *self.truncation_of_mut(names) = truncation;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NameKind {
    File,
    Folder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NameTruncation {
    End,
    Start,
    Middle,
}

impl NameTruncation {
    pub(crate) const ALL: [NameTruncation; 3] = [
        NameTruncation::End,
        NameTruncation::Start,
        NameTruncation::Middle,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            NameTruncation::End => "End",
            NameTruncation::Start => "Start",
            NameTruncation::Middle => "Middle",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MultipleFolders {
    #[default]
    Mixed,
    GroupedByFolder,
}

impl MultipleFolders {
    pub(crate) const ALL: [MultipleFolders; 2] =
        [MultipleFolders::Mixed, MultipleFolders::GroupedByFolder];

    pub(crate) fn name(self) -> &'static str {
        match self {
            MultipleFolders::Mixed => "Mixed",
            MultipleFolders::GroupedByFolder => "Grouped by folder",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct SwitcherLimit(u8);

impl SwitcherLimit {
    pub(crate) const FEWEST: u8 = 2;
    pub(crate) const MOST: u8 = 10;
    const DEFAULT: u8 = 5;

    pub(crate) fn new(views: usize) -> Option<Self> {
        let in_range = (usize::from(Self::FEWEST)..=usize::from(Self::MOST)).contains(&views);
        in_range.then_some(Self(views as u8))
    }

    pub(crate) fn typed(text: &str) -> Option<Self> {
        let digits = text.trim();
        let is_a_whole_number =
            !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit());
        if !is_a_whole_number {
            return None;
        }
        Self::new(digits.parse().ok()?)
    }

    pub(crate) fn most_views(self) -> usize {
        usize::from(self.0)
    }

    pub(crate) fn name(self) -> String {
        self.0.to_string()
    }

    pub(crate) fn slider_position(self) -> f32 {
        f32::from(self.0)
    }

    fn clamped(views: i64) -> Self {
        let fewest = i64::from(Self::FEWEST);
        let most = i64::from(Self::MOST);
        Self(views.clamp(fewest, most) as u8)
    }

    pub(crate) fn at_slider_position(position: f32) -> Self {
        let views = position
            .round()
            .clamp(f32::from(Self::FEWEST), f32::from(Self::MOST));
        Self(views as u8)
    }
}

impl Default for SwitcherLimit {
    fn default() -> Self {
        Self(Self::DEFAULT)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredSwitcherLimit {
    Count(i64),
    Named(String),
}

impl<'de> Deserialize<'de> for SwitcherLimit {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match StoredSwitcherLimit::deserialize(deserializer)? {
            StoredSwitcherLimit::Count(views) => Ok(Self::clamped(views)),
            StoredSwitcherLimit::Named(name) => limit_named_by_an_older_version(&name)
                .ok_or_else(|| serde::de::Error::custom(format!("unknown switcher limit {name}"))),
        }
    }
}

fn limit_named_by_an_older_version(name: &str) -> Option<SwitcherLimit> {
    let views = match name {
        "three" => 3,
        "five" => 5,
        "eight" => 8,
        "ten" | "fifteen" | "twenty" | "all" => 10,
        _ => return None,
    };
    SwitcherLimit::new(views)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Sorting {
    pub(crate) order: SortOrder,
    pub(crate) reversed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SortOrder {
    #[default]
    CaptureTime,
    Filename,
    Rating,
    Label,
    Tagged,
}

impl SortOrder {
    pub(crate) const ALL: [SortOrder; 5] = [
        SortOrder::CaptureTime,
        SortOrder::Filename,
        SortOrder::Rating,
        SortOrder::Label,
        SortOrder::Tagged,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            SortOrder::CaptureTime => "Capture time",
            SortOrder::Filename => "Filename",
            SortOrder::Rating => "Rating",
            SortOrder::Label => "Label",
            SortOrder::Tagged => "Tagged",
        }
    }

    pub(crate) fn next(self) -> SortOrder {
        let position = Self::ALL.iter().position(|&sort| sort == self);
        let following = position.map_or(0, |position| (position + 1) % Self::ALL.len());
        Self::ALL[following]
    }

    pub(crate) fn orders_by_marks(self) -> bool {
        matches!(
            self,
            SortOrder::Rating | SortOrder::Label | SortOrder::Tagged
        )
    }

    pub(crate) fn needs_capture_times(self) -> bool {
        self != SortOrder::Filename
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub(crate) struct ThumbnailsPerRow(f32);

impl ThumbnailsPerRow {
    pub(crate) const FEWEST: f32 = 2.0;
    pub(crate) const MOST: f32 = 6.0;

    pub(crate) fn new(per_row: f32) -> Self {
        match per_row.is_finite() {
            true => Self(per_row.clamp(Self::FEWEST, Self::MOST)),
            false => Self::default(),
        }
    }

    pub(crate) fn from_size_fraction(fraction: f32) -> Self {
        Self::new(Self::MOST * (Self::FEWEST / Self::MOST).powf(fraction.clamp(0.0, 1.0)))
    }

    pub(crate) fn size_fraction(self) -> f32 {
        (self.0 / Self::MOST).ln() / (Self::FEWEST / Self::MOST).ln()
    }

    pub(crate) fn count(self) -> f32 {
        self.0
    }

    pub(crate) fn one_fewer(self) -> Self {
        Self::new(self.0.ceil() - 1.0)
    }

    pub(crate) fn one_more(self) -> Self {
        Self::new(self.0.floor() + 1.0)
    }
}

impl Default for ThumbnailsPerRow {
    fn default() -> Self {
        Self(5.0)
    }
}

impl<'de> Deserialize<'de> for ThumbnailsPerRow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        f32::deserialize(deserializer).map(Self::new)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelEdge {
    Sidebar,
    Metadata,
    Filmstrip,
}

impl PanelEdge {
    pub(crate) fn default_length(self) -> f32 {
        match self {
            PanelEdge::Sidebar => size::SIDEBAR,
            PanelEdge::Metadata => size::INSPECTOR,
            PanelEdge::Filmstrip => size::STRIP,
        }
    }

    pub(crate) fn lengths(self) -> RangeInclusive<f32> {
        match self {
            PanelEdge::Sidebar => size::SIDEBAR_LENGTHS,
            PanelEdge::Metadata => size::INSPECTOR_LENGTHS,
            PanelEdge::Filmstrip => size::STRIP_LENGTHS,
        }
    }

    pub(crate) fn clamped(self, length: f32) -> f32 {
        let lengths = self.lengths();
        match length.is_finite() {
            true => length.clamp(*lengths.start(), *lengths.end()),
            false => self.default_length(),
        }
    }

    pub(crate) fn length_after_dragging(self, start: f32, (dx, dy): (f32, f32)) -> f32 {
        match self {
            PanelEdge::Sidebar => start + dx,
            PanelEdge::Metadata => start - dx,
            PanelEdge::Filmstrip => start - dy,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Panels {
    pub(crate) sidebar: bool,
    pub(crate) metadata: bool,
    sidebar_width: f32,
    metadata_width: f32,
    filmstrip_height: f32,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            sidebar: true,
            metadata: true,
            sidebar_width: PanelEdge::Sidebar.default_length(),
            metadata_width: PanelEdge::Metadata.default_length(),
            filmstrip_height: PanelEdge::Filmstrip.default_length(),
        }
    }
}

impl Panels {
    pub(crate) fn toggle_both(&mut self) {
        let show = !self.sidebar && !self.metadata;
        self.sidebar = show;
        self.metadata = show;
    }

    pub(crate) fn length_of(&self, edge: PanelEdge) -> f32 {
        let stored = match edge {
            PanelEdge::Sidebar => self.sidebar_width,
            PanelEdge::Metadata => self.metadata_width,
            PanelEdge::Filmstrip => self.filmstrip_height,
        };
        edge.clamped(stored)
    }

    pub(crate) fn set_length(&mut self, edge: PanelEdge, length: f32) {
        let length = edge.clamped(length);
        match edge {
            PanelEdge::Sidebar => self.sidebar_width = length,
            PanelEdge::Metadata => self.metadata_width = length,
            PanelEdge::Filmstrip => self.filmstrip_height = length,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct ExternalEditor {
    pub(crate) command: String,
    pub(crate) arguments: String,
    pub(crate) send: PairFile,
}

impl Default for ExternalEditor {
    fn default() -> Self {
        Self {
            command: String::new(),
            arguments: "{files}".into(),
            send: PairFile::Raw,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PairFile {
    #[default]
    Raw,
    Jpeg,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IngestFileTypes {
    #[default]
    All,
    Raw,
    Jpeg,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum IngestLocks {
    #[default]
    All,
    Locked,
    Unlocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct IngestDefaults {
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) destination: Option<PathBuf>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        with = "crate::saved_path::option"
    )]
    pub(crate) backup: Option<PathBuf>,
    pub(crate) folder_template: String,
    pub(crate) file_name_template: String,
    pub(crate) rename: bool,
    pub(crate) file_types: IngestFileTypes,
    pub(crate) locks: IngestLocks,
    pub(crate) rated_only: bool,
    pub(crate) skip_ingested: bool,
    pub(crate) copy_missing: bool,
    pub(crate) verify: bool,
    pub(crate) eject_when_done: bool,
    pub(crate) apply_template: bool,
    #[serde(
        rename = "template",
        skip_serializing,
        with = "crate::saved_path::option"
    )]
    pub(crate) retired_ingest_template: Option<PathBuf>,
}

impl Default for IngestDefaults {
    fn default() -> Self {
        Self {
            destination: None,
            backup: None,
            folder_template: String::new(),
            file_name_template: "{filename}".into(),
            rename: false,
            file_types: IngestFileTypes::default(),
            locks: IngestLocks::default(),
            rated_only: false,
            skip_ingested: true,
            copy_missing: true,
            verify: true,
            eject_when_done: false,
            apply_template: true,
            retired_ingest_template: None,
        }
    }
}

impl IngestDefaults {
    pub(crate) fn ingest_filters(&self) -> photorig_ingest::IngestFilters {
        photorig_ingest::IngestFilters {
            file_types: match self.file_types {
                IngestFileTypes::All => photorig_ingest::FileTypes::All,
                IngestFileTypes::Raw => photorig_ingest::FileTypes::Raw,
                IngestFileTypes::Jpeg => photorig_ingest::FileTypes::Jpeg,
            },
            lock: match self.locks {
                IngestLocks::All => photorig_ingest::LockFilter::All,
                IngestLocks::Locked => photorig_ingest::LockFilter::LockedOnly,
                IngestLocks::Unlocked => photorig_ingest::LockFilter::UnlockedOnly,
            },
            rated_only: self.rated_only,
            skip_ingested: self.skip_ingested,
            copy_missing: self.copy_missing,
        }
    }
}

impl Settings {
    pub(crate) fn ingest_template(&self) -> Option<&PathBuf> {
        self.metadata_template
            .as_ref()
            .filter(|_| self.ingest.apply_template)
    }
}

#[cfg(test)]
mod tests {
    use photorig_transfer::IfExists;

    use super::*;
    use crate::metadata::{CaptionStartRule, RuleKind};
    use crate::send::{GridPosition, PairedFiles, Transmit, Watermark, WatermarkMark};

    fn loaded_from(toml_text: &str) -> Settings {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        std::fs::write(&file, toml_text).unwrap();
        load(&file).unwrap()
    }

    #[test]
    fn settings_with_ordinary_paths_load_unchanged_and_save_the_same_bytes() {
        let mut settings = Settings::default();
        settings.ingest.destination = Some(PathBuf::from("/photos/ingest"));
        settings.ingest.backup = Some(PathBuf::from("/backup"));
        settings.metadata_template = Some(PathBuf::from("/templates/web.toml"));
        settings.code_replacement_files = vec![PathBuf::from("/codes.txt")];
        settings.remember_template(PathBuf::from("/templates/web.toml"));
        settings.remember_folder(PathBuf::from("/photos/derby"));
        let saved = settings.to_toml().unwrap();

        let reloaded = loaded_from(&saved);

        assert!(
            saved.contains("destination = \"/photos/ingest\""),
            "{saved}"
        );
        assert!(
            saved.contains("code_replacement_files = [\"/codes.txt\"]"),
            "{saved}"
        );
        assert_eq!(reloaded, settings);
        assert_eq!(reloaded.to_toml().unwrap(), saved);
    }

    #[cfg(unix)]
    #[test]
    fn paths_that_are_not_utf8_save_and_load_back_with_the_same_bytes() {
        use std::os::unix::ffi::OsStringExt;

        let awkward =
            |name: &[u8]| PathBuf::from(std::ffi::OsString::from_vec([b"/photos/", name].concat()));
        let mut settings = Settings::default();
        settings.ingest.destination = Some(awkward(b"caf\xe9"));
        settings.ingest.backup = Some(awkward(b"\xff\xfe"));
        settings.metadata_template = Some(awkward(b"template\xc3.toml"));
        settings.code_replacement_files = vec![awkward(b"codes\x80.txt"), PathBuf::from("/plain")];
        settings.remember_folder(awkward(b"derby\xe9"));
        settings.dialog_folders.folders = Some(awkward(b"last\xe9"));
        settings.uploads.options.insert(
            "agency".into(),
            SendOptions {
                upload_log_folder: Some(awkward(b"logs\xe9")),
                watermark: Some(Watermark {
                    mark: WatermarkMark::Logo {
                        file: awkward(b"logo\xe9.png"),
                    },
                    position: GridPosition::TopRight,
                    size_percent: 25,
                    opacity_percent: 70,
                }),
                ..SendOptions::default()
            },
        );

        let reloaded = loaded_from(&settings.to_toml().unwrap());

        assert_eq!(reloaded, settings);
    }

    #[test]
    fn a_size_limit_beyond_what_the_field_allows_is_clamped_on_loading() {
        let settings = loaded_from("[uploads.options.agency]\nsize_limit_megabytes = 1e30\n");

        let options = &settings.uploads.options["agency"];

        assert_eq!(options.size_limit_megabytes, Some(100.0));
        assert_eq!(options.size_limit_bytes(), Some(100_000_000));
    }

    #[test]
    fn send_options_survive_a_trip_through_settings_toml() {
        let mut settings = Settings::default();
        settings.uploads.options.insert(
            "agency".into(),
            SendOptions {
                if_exists: IfExists::RenameUniquely,
                transmit: Transmit::SavedAsJpeg,
                jpeg_quality: 82,
                size_limit_megabytes: Some(2.5),
                paired_files: PairedFiles::JpegOnly,
                voice_memos: true,
                apply_crop: false,
                convert_to_srgb: true,
                resize_long_edge: Some(2048),
                watermark: Some(Watermark {
                    mark: WatermarkMark::Logo {
                        file: PathBuf::from("/logos/agency.png"),
                    },
                    position: GridPosition::TopRight,
                    size_percent: 25,
                    opacity_percent: 70,
                }),
                metadata_template: Some(PathBuf::from("/templates/web.toml")),
                rename_template: "{filenamebase}-{seq:4}".into(),
                next_sequence: 41,
                save_copy: true,
                save_copy_folder: "/backup/sent".into(),
                upload_log_folder: Some(PathBuf::from("/logs")),
            },
        );

        let reloaded: Settings = toml::from_str(&settings.to_toml().unwrap()).unwrap();

        assert_eq!(reloaded, settings);
    }

    #[test]
    fn settings_saved_before_send_options_existed_load_with_their_defaults() {
        let settings: Settings = toml::from_str(
            "[uploads.options.agency]\nrename_template = \"{filenamebase}\"\nresize_long_edge = 1600\n",
        )
        .unwrap();

        let loaded = &settings.uploads.options["agency"];
        assert_eq!(loaded.resize_long_edge, Some(1600));
        assert_eq!(loaded.if_exists, IfExists::Replace);
        assert_eq!(loaded.transmit, Transmit::Original);
        assert_eq!(loaded.next_sequence, 1);
    }

    #[test]
    fn upload_options_default_to_no_resize() {
        assert_eq!(SendOptions::default().resize_long_edge, None);
        assert_eq!(SendOptions::default().watermark, None);
        let settings: Settings =
            toml::from_str("[uploads.options.agency]\nrename_template = \"{filenamebase}\"\n")
                .unwrap();
        assert_eq!(settings.uploads.options["agency"].resize_long_edge, None);
        assert!(Settings::default().uploads.options.is_empty());
    }

    #[test]
    fn the_startup_update_check_stays_unanswered_until_chosen_and_then_survives_a_reload() {
        let older: Settings = toml::from_str("[general]\nauto_advance = true\n").unwrap();
        assert_eq!(older.updates.check_at_startup, None);
        assert!(!older.to_toml().unwrap().contains("check_at_startup"));

        for answer in [true, false] {
            let mut settings = Settings::default();
            settings.updates.check_at_startup = Some(answer);
            let reloaded: Settings = toml::from_str(&settings.to_toml().unwrap()).unwrap();
            assert_eq!(reloaded.updates.check_at_startup, Some(answer));
        }
    }

    #[test]
    fn show_crop_is_on_by_default_and_for_settings_files_written_before_it_existed() {
        assert!(Settings::default().general.show_crop);
        let older: Settings = toml::from_str("[general]\nauto_advance = true\n").unwrap();
        assert!(older.general.show_crop);
        let switched_off: Settings = toml::from_str("[general]\nshow_crop = false\n").unwrap();
        assert!(!switched_off.general.show_crop);
    }

    #[test]
    fn the_focus_point_is_hidden_by_default_and_remembered_once_switched_on() {
        assert!(!Settings::default().general.show_focus_point);
        let older: Settings = toml::from_str("[general]\nshow_crop = false\n").unwrap();
        assert!(!older.general.show_focus_point);
        let switched_on: Settings = toml::from_str("[general]\nshow_focus_point = true\n").unwrap();
        assert!(switched_on.general.show_focus_point);
    }

    #[test]
    fn multiple_folders_are_stored_by_mode_name_and_default_to_mixed() {
        let mut settings = Settings::default();
        assert_eq!(settings.general.multiple_folders, MultipleFolders::Mixed);
        settings.general.multiple_folders = MultipleFolders::GroupedByFolder;

        assert!(
            (settings.to_toml().unwrap()).contains("multiple_folders = \"grouped_by_folder\""),
            "{}",
            settings.to_toml().unwrap()
        );
    }

    fn limit_read_from(stored: &str) -> SwitcherLimit {
        let settings: Settings =
            toml::from_str(&format!("[general]\nfolders_in_switcher = {stored}\n")).unwrap();
        settings.general.folders_in_switcher
    }

    #[test]
    fn the_switcher_shows_five_folders_by_default_and_for_settings_files_written_before_it_existed()
    {
        assert_eq!(
            Settings::default().general.folders_in_switcher.most_views(),
            5
        );
        let older: Settings = toml::from_str("[general]\nauto_advance = true\n").unwrap();
        assert_eq!(older.general.folders_in_switcher.most_views(), 5);
    }

    #[test]
    fn the_switcher_limit_is_stored_as_its_number() {
        let mut settings = Settings::default();
        settings.general.folders_in_switcher = SwitcherLimit::new(7).unwrap();

        let saved = settings.to_toml().unwrap();

        assert!(saved.contains("folders_in_switcher = 7"), "{saved}");
        assert_eq!(limit_read_from("7").most_views(), 7);
    }

    #[test]
    fn switcher_limits_stored_by_name_in_the_first_version_load_as_their_number() {
        assert_eq!(limit_read_from("\"three\"").most_views(), 3);
        assert_eq!(limit_read_from("\"five\"").most_views(), 5);
        assert_eq!(limit_read_from("\"eight\"").most_views(), 8);
        assert_eq!(limit_read_from("\"ten\"").most_views(), 10);
    }

    #[test]
    fn switcher_limits_above_the_cap_stored_in_the_first_version_load_as_ten() {
        assert_eq!(limit_read_from("\"fifteen\"").most_views(), 10);
        assert_eq!(limit_read_from("\"twenty\"").most_views(), 10);
        assert_eq!(limit_read_from("\"all\"").most_views(), 10);
    }

    #[test]
    fn a_stored_number_outside_two_to_ten_is_pulled_into_that_range() {
        assert_eq!(limit_read_from("1").most_views(), 2);
        assert_eq!(limit_read_from("35").most_views(), 10);
    }

    #[test]
    fn only_whole_numbers_from_two_to_ten_are_accepted_when_typed() {
        for accepted in ["2", "5", "10", " 7 "] {
            assert!(SwitcherLimit::typed(accepted).is_some(), "{accepted}");
        }
        for refused in [
            "", "0", "1", "11", "35", "all", "All", "5x", "-3", "+4", "2.5",
        ] {
            assert_eq!(SwitcherLimit::typed(refused), None, "{refused}");
        }
    }

    #[test]
    fn file_names_keep_their_end_and_folder_names_their_start_by_default() {
        let older: Settings = toml::from_str("[general]\nmultiple_folders = \"mixed\"\n").unwrap();

        assert_eq!(older.general.file_name_truncation, NameTruncation::End);
        assert_eq!(older.general.folder_name_truncation, NameTruncation::Start);
    }

    #[test]
    fn name_truncation_is_stored_by_the_kept_part() {
        let mut settings = Settings::default();
        settings.general.file_name_truncation = NameTruncation::Middle;
        settings.general.folder_name_truncation = NameTruncation::End;

        let saved = settings.to_toml().unwrap();

        assert!(
            saved.contains("file_name_truncation = \"middle\""),
            "{saved}"
        );
        assert!(
            saved.contains("folder_name_truncation = \"end\""),
            "{saved}"
        );
    }

    #[test]
    fn settings_round_trip_through_toml() {
        let mut settings = Settings::default();
        settings.general.auto_advance = true;
        settings.general.sort = SortOrder::Filename;
        settings.general.thumbnails_per_row = ThumbnailsPerRow::new(3.5);
        settings.general.multiple_folders = MultipleFolders::GroupedByFolder;
        settings.general.file_name_truncation = NameTruncation::Start;
        settings.general.folder_name_truncation = NameTruncation::Middle;
        settings.panels.sidebar = false;
        settings.editor.command = "/usr/bin/darktable".into();
        settings.editor.send = PairFile::Jpeg;
        settings.remember_folder("/photos/match day".into());
        settings.code_replacement_files = vec!["/codes.txt".into()];
        settings.metadata_template = Some("/template.toml".into());
        settings.ingest.destination = Some("/photos".into());
        settings.ingest.verify = false;
        settings.ingest.eject_when_done = true;
        settings.ingest.folder_template = "{date}".into();
        settings.ingest.rename = true;
        settings.ingest.file_types = IngestFileTypes::Raw;
        settings.ingest.locks = IngestLocks::Unlocked;
        settings.ingest.rated_only = true;
        settings.ingest.skip_ingested = false;
        settings.ingest.copy_missing = false;

        let read_back: Settings = toml::from_str(&settings.to_toml().unwrap()).unwrap();

        assert_eq!(read_back, settings);
    }

    #[test]
    fn ingest_verifies_unless_a_saved_choice_says_otherwise() {
        let verifies = |toml_text| toml::from_str::<Settings>(toml_text).unwrap().ingest.verify;

        assert!(verifies("[ingest]\nrename = true\n"));
        assert!(!verifies("[ingest]\nverify = false\n"));
    }

    #[test]
    fn missing_entries_fall_back_to_defaults_and_sizes_are_clamped() {
        let settings: Settings = toml::from_str("[general]\nthumbnails_per_row = 40.0\n").unwrap();

        assert_eq!(settings.general.thumbnails_per_row.count(), 6.0);
        assert!(!settings.general.reverse_sort);
        assert_eq!(settings.panels, Panels::default());
        assert_eq!(settings.editor.arguments, "{files}");
    }

    #[test]
    fn reads_the_metadata_keys_and_ignores_the_rest() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(
            &path,
            "theme = \"dark\"\ncode_replacement_files = [\"/codes.txt\"]\n",
        )
        .unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(
            settings.code_replacement_files,
            [PathBuf::from("/codes.txt")]
        );
        assert_eq!(settings.metadata_template, None);
    }

    #[test]
    fn a_settings_file_without_caption_start_rules_skips_a_leading_date() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, "code_replacement_files = []\n").unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(settings.caption_start, CaptionStartRules::default());
        assert_eq!(settings.caption_start.caret_position("20261201 Fans"), 9);
    }

    #[test]
    fn caption_start_rules_round_trip_and_match_once_read_back() {
        let settings = Settings {
            caption_start: CaptionStartRules::new([
                CaptionStartRule::new(RuleKind::Pattern, r"\d{4} 'x'"),
                CaptionStartRule::new(RuleKind::Text, "EXCLUSIVE:"),
                CaptionStartRule::new(RuleKind::Pattern, "("),
            ]),
            ..Settings::default()
        };

        let read_back: Settings = toml::from_str(&settings.to_toml().unwrap()).unwrap();

        assert_eq!(read_back, settings);
        assert_eq!(
            read_back.caption_start.caret_position("EXCLUSIVE: Fans"),
            11
        );
    }

    #[test]
    fn removing_every_caption_start_rule_is_saved_as_an_empty_list() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        let settings = Settings {
            caption_start: CaptionStartRules::new([]),
            ..Settings::default()
        };

        std::fs::write(&path, settings.to_toml().unwrap()).unwrap();
        let read_back = load(&path).unwrap();

        assert!(settings.to_toml().unwrap().contains("caption_start = []"));
        assert_eq!(read_back.caption_start, CaptionStartRules::new([]));
    }

    #[test]
    fn the_ingest_template_wins_over_the_metadata_template_when_both_are_in_the_file() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(
            &path,
            "metadata_template = \"/templates/sidebar.toml\"\n[ingest]\ntemplate = \"/templates/ingest.toml\"\n",
        )
        .unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(
            settings.metadata_template,
            Some(PathBuf::from("/templates/ingest.toml"))
        );
        assert_eq!(
            settings.to_toml().unwrap().matches("ingest.toml").count(),
            1
        );
        assert_eq!(
            settings.ingest_template(),
            settings.metadata_template.as_ref()
        );
    }

    #[test]
    fn the_ingest_template_alone_becomes_the_metadata_template() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(&path, "[ingest]\ntemplate = \"/templates/ingest.toml\"\n").unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(
            settings.metadata_template,
            Some(PathBuf::from("/templates/ingest.toml"))
        );
    }

    #[test]
    fn the_size_fraction_runs_from_six_per_row_to_two() {
        assert_eq!(ThumbnailsPerRow::from_size_fraction(0.0).count(), 6.0);
        assert!((ThumbnailsPerRow::from_size_fraction(1.0).count() - 2.0).abs() < 1e-5);
        assert!((ThumbnailsPerRow::new(2.0).size_fraction() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn key_steps_land_on_whole_thumbnails_per_row() {
        let between = ThumbnailsPerRow::new(3.4);

        assert_eq!(between.one_fewer().count(), 3.0);
        assert_eq!(between.one_more().count(), 4.0);
        assert_eq!(ThumbnailsPerRow::new(2.0).one_fewer().count(), 2.0);
        assert_eq!(ThumbnailsPerRow::new(6.0).one_more().count(), 6.0);
    }

    #[test]
    fn remembers_each_folder_once_newest_first() {
        let mut settings = Settings::default();

        for folder in ["/a", "/b", "/a"] {
            settings.remember_folder(folder.into());
        }

        assert_eq!(
            settings.recent_folders,
            [PathBuf::from("/b"), PathBuf::from("/a")]
        );
    }

    #[test]
    fn reopens_the_folder_remembered_last_even_when_it_was_already_listed() {
        let mut settings = Settings::default();

        for folder in ["/a", "/b", "/a"] {
            settings.remember_folder(folder.into());
        }

        assert_eq!(
            settings.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/a")))
        );
    }

    #[test]
    fn forgetting_the_folder_remembered_last_falls_back_to_the_newest_listed_one() {
        let mut settings = Settings::default();
        for folder in ["/a", "/b", "/c", "/a"] {
            settings.remember_folder(folder.into());
        }

        settings.forget_folder(Path::new("/a"));

        assert_eq!(
            settings.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/c")))
        );
    }

    #[test]
    fn ranks_folders_by_when_they_were_opened_and_keeps_the_listed_order() {
        let mut settings = Settings::default();

        for folder in ["/a", "/b", "/c", "/a"] {
            settings.remember_folder(folder.into());
        }

        assert_eq!(
            settings.folders_most_recently_opened_first(),
            ["/a", "/c", "/b"].map(PathBuf::from)
        );
        assert_eq!(
            settings.recent_folders,
            ["/c", "/b", "/a"].map(PathBuf::from)
        );
    }

    #[test]
    fn no_folder_drops_off_however_many_are_opened() {
        let mut settings = Settings::default();

        for number in 0..30 {
            settings.remember_folder(format!("/{number}").into());
        }

        assert_eq!(settings.recent_folders.len(), 30);
        assert_eq!(settings.folders_most_recently_opened_first().len(), 30);
        assert!(settings.lists_folder(Path::new("/0")));
        assert_eq!(
            settings.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/29")))
        );
    }

    fn remembering_subfolders(opened: &[&str], parent: &str, subfolders: &[&str]) -> Settings {
        let mut settings = Settings::default();
        for folder in opened {
            settings.remember_folder(folder.into());
        }
        let subfolders: Vec<PathBuf> = subfolders.iter().map(PathBuf::from).collect();
        settings.remember_subfolders(Path::new(parent), &subfolders);
        settings
    }

    #[test]
    fn subfolders_are_listed_after_their_folder_and_rank_just_below_it() {
        let settings = remembering_subfolders(&["/old", "/p"], "/p", &["/p/a", "/p/b"]);

        let expected = ["/p", "/p/a", "/p/b", "/old"].map(PathBuf::from);
        assert_eq!(settings.recent_folders, expected);
        assert_eq!(settings.folders_most_recently_opened_first(), expected);
        assert_eq!(
            settings.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/p")))
        );
    }

    #[test]
    fn a_listed_subfolder_stays_put_and_its_new_siblings_are_listed_around_it() {
        let settings = remembering_subfolders(&["/p", "/p/b"], "/p", &["/p/a", "/p/b", "/p/c"]);

        assert_eq!(
            settings.recent_folders,
            ["/p/a", "/p/b", "/p/c", "/p"].map(PathBuf::from)
        );
        assert_eq!(
            settings.view_to_reopen(),
            Some(ViewedFolders::one(Path::new("/p/b")))
        );
    }

    #[test]
    fn a_large_tree_is_listed_whole_and_later_folders_join_it() {
        let subfolders: Vec<String> = (0..40).map(|number| format!("/p/{number:02}")).collect();
        let subfolders: Vec<&str> = subfolders.iter().map(String::as_str).collect();
        let mut settings = remembering_subfolders(&["/old", "/p"], "/p", &subfolders);

        settings.remember_folder("/new".into());

        assert_eq!(settings.recent_folders.len(), subfolders.len() + 3);
        assert!(settings.lists_folder(Path::new("/old")));
        assert!(settings.lists_folder(Path::new("/p/39")));
    }

    #[test]
    fn a_saved_last_opened_folder_ranks_first() {
        let folder = tempfile::tempdir().unwrap();
        let a = folder.path().join("a");
        let b = folder.path().join("b");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(
            &path,
            format!("recent_folders = [{b:?}, {a:?}]\nlast_opened_folder = {a:?}\n"),
        )
        .unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(
            settings.folders_most_recently_opened_first(),
            [a, b].map(|folder| crate::state::canonical(&folder))
        );
        assert!(!settings.to_toml().unwrap().contains("last_opened_folder"));
    }

    #[test]
    fn a_folder_removed_from_the_switcher_stays_hidden_until_it_is_viewed_again() {
        let mut settings = Settings::default();
        settings.remember_folder("/a".into());
        settings.remember_folder("/b".into());
        let first = ViewedFolders::one(Path::new("/a"));

        settings.remove_from_the_switcher(&first);
        let hidden_before_viewing = settings.hides_from_the_switcher(&first);
        settings.remember_folder("/a".into());

        assert!(hidden_before_viewing);
        assert!(!settings.hides_from_the_switcher(&first));
        assert!(settings.lists_folder(Path::new("/a")));
    }

    #[test]
    fn all_removed_from_the_switcher_stays_hidden_until_it_is_viewed_again() {
        let mut settings = Settings::default();
        settings.remember_folder("/a".into());
        settings.remember_folder("/b".into());
        settings.remember_view(ViewedFolders::All);

        settings.remove_from_the_switcher(&ViewedFolders::All);
        let hidden_before_viewing = settings.hides_from_the_switcher(&ViewedFolders::All);
        settings.remember_view(ViewedFolders::All);

        assert!(hidden_before_viewing);
        assert!(!settings.hides_from_the_switcher(&ViewedFolders::All));
    }

    #[test]
    fn a_set_removed_from_the_switcher_leaves_the_history_but_not_the_folders() {
        let mut settings = Settings::default();
        settings.remember_folder("/a".into());
        settings.remember_folder("/b".into());
        let both = ViewedFolders::These(FolderSet::of(["/a", "/b"].map(PathBuf::from)));
        settings.remember_view(both.clone());

        settings.remove_from_the_switcher(&both);

        assert!(!settings.views_most_recently_opened_first().contains(&both));
        assert!(!settings.hides_from_the_switcher(&both));
        assert_eq!(settings.recent_folders.len(), 2);
    }

    #[test]
    fn remembering_a_folder_by_another_spelling_keeps_it_once() {
        let mut settings = Settings::default();

        for folder in [r"C:\x", r"\\?\C:\x", r"c:\x\"] {
            settings.remember_folder(folder.into());
        }

        assert_eq!(settings.recent_folders, [PathBuf::from(r"C:\x")]);
    }

    #[test]
    fn forgetting_a_folder_matches_any_spelling_of_it() {
        let mut settings = Settings::default();
        settings.remember_folder(r"C:\x".into());
        settings.remember_folder(r"C:\y".into());

        settings.forget_folder(Path::new(r"\\?\c:\X\"));

        assert_eq!(settings.recent_folders, [PathBuf::from(r"C:\y")]);
    }

    #[test]
    fn loading_settings_collapses_a_recent_list_with_duplicate_spellings() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.toml");
        std::fs::write(
            &path,
            "recent_folders = ['\\\\?\\C:\\x', 'C:\\x', 'c:\\x\\', 'D:\\y']\n",
        )
        .unwrap();

        let settings = load(&path).unwrap();

        assert_eq!(
            settings.recent_folders,
            [PathBuf::from(r"C:\x"), PathBuf::from(r"D:\y")]
        );
    }

    #[test]
    fn panel_sizes_round_trip_and_wild_values_are_pulled_into_range() {
        let mut panels = Panels::default();
        panels.set_length(PanelEdge::Sidebar, 300.0);
        panels.set_length(PanelEdge::Metadata, 5000.0);
        panels.set_length(PanelEdge::Filmstrip, -3.0);

        let read_back: Panels = toml::from_str(&toml::to_string(&panels).unwrap()).unwrap();

        assert_eq!(read_back.length_of(PanelEdge::Sidebar), 300.0);
        assert_eq!(
            read_back.length_of(PanelEdge::Metadata),
            *PanelEdge::Metadata.lengths().end()
        );
        assert_eq!(
            read_back.length_of(PanelEdge::Filmstrip),
            *PanelEdge::Filmstrip.lengths().start()
        );
        let hand_edited: Panels =
            toml::from_str("sidebar_width = 1.0\nmetadata_width = nan\n").unwrap();
        assert_eq!(
            hand_edited.length_of(PanelEdge::Sidebar),
            *PanelEdge::Sidebar.lengths().start()
        );
        assert_eq!(
            hand_edited.length_of(PanelEdge::Metadata),
            PanelEdge::Metadata.default_length()
        );
    }

    fn panels_after_loading(toml_text: &str) -> Panels {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("settings.toml");
        std::fs::write(&file, toml_text).unwrap();
        load(&file).unwrap().panels
    }

    #[test]
    fn a_filmstrip_left_at_the_old_default_moves_to_the_new_default_on_loading() {
        let panels = panels_after_loading("[panels]\nfilmstrip_height = 122.0\n");

        assert_eq!(
            panels.length_of(PanelEdge::Filmstrip),
            PanelEdge::Filmstrip.default_length()
        );
    }

    #[test]
    fn a_filmstrip_height_inside_the_new_range_loads_unchanged() {
        for height in [49.0, 100.0, 150.0, 320.0] {
            let panels = panels_after_loading(&format!("[panels]\nfilmstrip_height = {height}\n"));

            assert_eq!(panels.length_of(PanelEdge::Filmstrip), height);
        }
    }

    #[test]
    fn a_filmstrip_height_outside_the_new_range_is_clamped_on_loading() {
        let too_small = panels_after_loading("[panels]\nfilmstrip_height = 10.0\n");
        let too_large = panels_after_loading("[panels]\nfilmstrip_height = 900.0\n");

        assert_eq!(
            too_small.length_of(PanelEdge::Filmstrip),
            *PanelEdge::Filmstrip.lengths().start()
        );
        assert_eq!(
            too_large.length_of(PanelEdge::Filmstrip),
            *PanelEdge::Filmstrip.lengths().end()
        );
    }

    #[test]
    fn settings_without_a_filmstrip_height_start_at_the_new_default() {
        let panels = panels_after_loading("[panels]\nsidebar = false\n");

        assert_eq!(panels.length_of(PanelEdge::Filmstrip), size::STRIP);
    }

    #[test]
    fn dragging_grows_a_sidebar_to_the_right_and_the_others_toward_the_pointer() {
        assert_eq!(
            PanelEdge::Sidebar.length_after_dragging(200.0, (30.0, 5.0)),
            230.0
        );
        assert_eq!(
            PanelEdge::Metadata.length_after_dragging(300.0, (30.0, 5.0)),
            270.0
        );
        assert_eq!(
            PanelEdge::Filmstrip.length_after_dragging(120.0, (30.0, -40.0)),
            160.0
        );
    }

    #[test]
    fn the_copy_fields_start_as_every_field_toggle_in_order_and_round_trip() {
        let mut fields = CopyFields::default();
        assert!(
            FieldName::ALL
                .into_iter()
                .all(|field| fields.contains(field))
        );

        fields.toggle(FieldName::Headline);
        fields.toggle(FieldName::City);
        fields.toggle(FieldName::Headline);
        let settings = Settings {
            copy_fields: CopyFields::none(),
            ..Settings::default()
        };
        let read_back: Settings = toml::from_str(&settings.to_toml().unwrap()).unwrap();

        assert!(fields.contains(FieldName::Headline) && !fields.contains(FieldName::City));
        assert_eq!(read_back.copy_fields, CopyFields::none());
        assert_eq!(read_back.copy_fields.selection(), FieldSelection::default());
        let everything = Settings::default().to_toml().unwrap();
        let first_key = everything.split("copy_added_fields").next().unwrap();
        assert!(first_key.contains("persons_shown") && !first_key.contains("alt_text"));
        let before_the_second_key: Settings =
            toml::from_str(&first_key.replace("persons_shown", "headline")).unwrap();
        assert!(
            !before_the_second_key
                .copy_fields
                .contains(FieldName::AltText)
        );
        let had_everything: Settings = toml::from_str(first_key).unwrap();
        assert_eq!(had_everything.copy_fields, CopyFields::all());
    }

    #[test]
    fn remembers_each_template_once_newest_first_up_to_eight() {
        let mut settings = Settings::default();

        for number in 0..10 {
            settings.remember_template(format!("/t/{number}.toml").into());
        }
        settings.remember_template("/t/5.toml".into());

        assert_eq!(settings.recent_templates.len(), 8);
        assert_eq!(settings.recent_templates[0], PathBuf::from("/t/5.toml"));
        assert_eq!(settings.recent_templates[1], PathBuf::from("/t/9.toml"));
    }

    #[test]
    fn a_forgotten_template_leaves_the_recent_ones_until_it_is_remembered_again() {
        let mut settings = Settings::default();
        settings.remember_template("/t/a.toml".into());
        settings.remember_template("/t/b.toml".into());

        settings.forget_template(Path::new("/t/a.toml"));
        let read_back: Settings = toml::from_str(&settings.to_toml().unwrap()).unwrap();

        assert_eq!(read_back.recent_templates, [PathBuf::from("/t/b.toml")]);
        assert!(read_back.has_forgotten_template(Path::new("/t/a.toml")));
        settings.remember_template("/t/a.toml".into());
        assert!(!settings.has_forgotten_template(Path::new("/t/a.toml")));
    }
}
