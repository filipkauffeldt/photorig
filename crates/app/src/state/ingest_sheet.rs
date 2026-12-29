use std::path::{Path, PathBuf};

use photorig_core::CardId;
use photorig_ingest::{Card, CardSurvey, IngestHistory, media_left_on_card, survey_card};
use rune::{TextEdit, Tx};

use super::{DialogPlace, Overlay, State, ViewMode, canonical, titled};
use crate::ingest::{
    AmountToCopy, CardOrigin, CardRun, IngestFileTypes, IngestForm, IngestLocks, IngestMessage,
    IngestOrder, IngestState, Media, OrderError, amount_to_copy, measure_free_space_in_background,
    media_mounted_at,
};
use crate::problem::Problem;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IngestPath {
    Destination,
    Backup,
    Template,
}

impl State {
    pub(crate) fn open_ingest_sheet(&mut self) {
        self.commit_open_field();
        self.reload_code_tables();
        self.reset_ingest_form();
        self.ingest.problem = None;
        self.ingest.watch_volumes_once();
        self.overlay.top = Overlay::Ingest;
        self.survey_cards_on_the_sheet();
        self.measure_free_space_of_chosen_folders();
    }

    pub(crate) fn reset_ingest_form(&mut self) {
        let options = &self.ingest.options;
        self.ingest.form = IngestForm {
            folder_template: TextEdit::new(&options.folder_template),
            file_name_template: TextEdit::new(&options.file_name_template),
        };
    }

    pub(crate) fn save_typed_ingest_templates(&mut self) {
        self.ingest.options.folder_template = self.ingest.form.folder_template.text.clone();
        self.ingest.options.file_name_template = self.ingest.form.file_name_template.text.clone();
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn set_ingest_path(&mut self, which: IngestPath, path: Option<PathBuf>) {
        match which {
            IngestPath::Destination => {
                self.ingest.options.destination = path;
                self.survey_cards_on_the_sheet();
            }
            IngestPath::Backup => {
                self.ingest.options.backup = path;
                self.survey_cards_on_the_sheet();
            }
            IngestPath::Template => return self.set_active_template_from_ingest(path),
        }
        self.clear_the_problem_and_save_the_options();
        self.measure_free_space_of_chosen_folders();
    }

    fn set_active_template_from_ingest(&mut self, path: Option<PathBuf>) {
        self.ingest.options.apply_template |= path.is_some();
        self.save_ingest_options();
        if let Some(chosen) = &path {
            self.metadata_tools
                .recent_templates
                .remember(chosen.clone());
            self.save_recent_templates();
        }
        self.set_metadata_template(path);
        self.ingest.problem = None;
    }

    pub(crate) fn toggle_ingest_verify(&mut self) {
        self.ingest.options.verify = !self.ingest.options.verify;
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn toggle_ingest_template(&mut self) {
        self.ingest.options.apply_template = !self.ingest.options.apply_template;
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn toggle_ingest_rename(&mut self) {
        self.ingest.options.rename = !self.ingest.options.rename;
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn toggle_ingest_rated_only(&mut self) {
        self.ingest.options.rated_only = !self.ingest.options.rated_only;
        self.clear_the_problem_and_save_the_options();
        if self.ingest.options.rated_only {
            self.survey_cards_on_the_sheet();
        }
    }

    pub(crate) fn toggle_ingest_skip(&mut self) {
        self.ingest.options.skip_ingested = !self.ingest.options.skip_ingested;
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn toggle_ingest_copy_missing(&mut self) {
        self.ingest.options.copy_missing = !self.ingest.options.copy_missing;
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn set_ingest_file_types(&mut self, file_types: IngestFileTypes) {
        if self.ingest.settings_are_locked() {
            return;
        }
        self.ingest.options.file_types = file_types;
        self.clear_the_problem_and_save_the_options();
    }

    pub(crate) fn set_ingest_locks(&mut self, locks: IngestLocks) {
        if self.ingest.settings_are_locked() {
            return;
        }
        self.ingest.options.locks = locks;
        self.clear_the_problem_and_save_the_options();
    }

    fn clear_the_problem_and_save_the_options(&mut self) {
        self.ingest.problem = None;
        self.save_ingest_options();
    }

    pub(crate) fn choose_ingest_path(&mut self, which: IngestPath, transaction: &mut Tx) {
        let chosen = move |state: &mut State, chosen: PathBuf, _: &mut Tx| {
            state.set_ingest_path(which, Some(chosen));
        };
        match which {
            IngestPath::Destination => {
                self.ask_for_folder(DialogPlace::Folders, "Destination", transaction, chosen)
            }
            IngestPath::Backup => {
                self.ask_for_folder(DialogPlace::Folders, "Backup", transaction, chosen)
            }
            IngestPath::Template => self.ask_for_file(
                DialogPlace::SetupFiles,
                titled("Metadata template"),
                transaction,
                chosen,
            ),
        }
    }

    pub(crate) fn choose_card_folder(&mut self, transaction: &mut Tx) {
        self.ask_for_folder(
            DialogPlace::Folders,
            "Add folder",
            transaction,
            |state, folder, _| state.add_card_folder(&folder),
        );
    }

    pub(crate) fn add_card_folder(&mut self, folder: &Path) {
        match Card::open(folder) {
            Ok(card) => self.offer_card(card, Media::Folder, CardOrigin::AddedFolder),
            Err(error) => self.notices.report_problem("Cannot add folder", &error),
        }
    }

    pub(crate) fn remove_card_folder(&mut self, card: CardId) {
        self.ingest.available.remove_added_folder(card);
        self.stop_watching(card);
    }

    pub(super) fn offer_card(&mut self, card: Card, media: Media, origin: CardOrigin) {
        if !self.ingest.available.add(card.clone(), media, origin) {
            return;
        }
        self.survey_card_in_background(&card);
    }

    pub(crate) fn refresh_cards(&mut self) {
        self.survey_cards_on_the_sheet();
        self.ingest.detect_cards_in_background();
    }

    fn survey_cards_on_the_sheet(&mut self) {
        for card in self.ingest.cards_free_to_survey() {
            self.survey_card_in_background(&card);
        }
    }

    pub(super) fn survey_finished_card_if_on_the_open_sheet(&mut self, card: CardId) {
        if !matches!(self.overlay.top, Overlay::Ingest) {
            return;
        }
        let finished = self.ingest.cards_free_to_survey();
        if let Some(finished) = finished.iter().find(|known| known.id() == card) {
            self.survey_card_in_background(finished);
        }
    }

    fn survey_card_in_background(&mut self, card: &Card) {
        let history = self.ingest.history();
        let filters = self.ingest.options.ingest_filters();
        let post = self.ingest.inbox.post();
        let known = self.ingest.available.find(card.id());
        let is_left_on_card_counted = known.is_some_and(|known| known.left_on_card.is_some());
        let card = card.clone();
        let surveying = std::thread::Builder::new()
            .name("card-survey".into())
            .spawn(move || {
                match survey_card(&card, history.as_ref(), &filters) {
                    Ok(survey) => post.send(IngestMessage::CardSurveyed {
                        card: card.id(),
                        history,
                        survey,
                    }),
                    Err(error) => eprintln!("card survey: {}", error),
                }
                // Counted after the survey is posted, so a large volume never holds it back.
                if !is_left_on_card_counted {
                    post.send(IngestMessage::LeftOnCardCounted {
                        card: card.id(),
                        left: media_left_on_card(card.root()),
                    });
                }
            });
        if let Err(error) = surveying {
            eprintln!("card survey: {error}");
        }
    }

    pub(super) fn record_survey_for(
        &mut self,
        card: CardId,
        surveyed_against: Option<IngestHistory>,
        survey: CardSurvey,
    ) {
        let filters = self.ingest.options.ingest_filters();
        if self.ingest.history() == surveyed_against && survey.covers(&filters) {
            self.ingest.available.record_survey(card, survey);
        }
    }

    fn measure_free_space_of_chosen_folders(&self) {
        let chosen = &self.ingest.options;
        for folder in chosen.destination.iter().chain(&chosen.backup) {
            measure_free_space_in_background(
                folder.clone(),
                self.ingest.free_space_reading(),
                self.ingest.inbox.post(),
            );
        }
    }

    pub(crate) fn start_ingest(&mut self, transaction: &mut Tx) {
        let cards = self.ingest.cards_to_ingest();
        let folders = self.ingest.card_folders_to_watch();
        if cards.is_empty() && folders.is_empty() {
            return;
        }
        if let Err(error) = self.try_start_ingest(cards, folders, transaction) {
            self.ingest.problem = Some(error.problem());
        }
    }

    fn try_start_ingest(
        &mut self,
        cards: Vec<Card>,
        folders: Vec<Card>,
        transaction: &mut Tx,
    ) -> Result<(), OrderError> {
        let order = self.ingest.order_for_new_cards(
            self.metadata_tools.active_template_file.as_deref(),
            &self.settings.code_replacement_files,
        )?;
        self.ingest.refuse_overlapping_watches(&order, &folders)?;
        let order = prepare_destination(order, &cards)?;
        order.load_metadata_template()?;
        if !folders.is_empty() {
            create_backup(&order)?;
        }
        self.read_joined_halves_as_they_arrive()?;
        // What the other halves of its shots are named with when they are auto-sent.
        self.reload_code_tables();
        let watched_order = order.clone().for_watching();
        let started = self.ingest.start_watching(&watched_order, &folders);
        self.save_the_watches_of(&folders);
        started?;
        self.ingest.remember_session_order(order.clone());
        self.close_overlay();
        self.show_ingest_destination(&order.destination, transaction);
        self.ingest.begin_card_runs(&order, &cards);
        if !cards.is_empty() {
            self.ingest.engine()?.ingest(order, cards);
        }
        Ok(())
    }

    pub(super) fn read_joined_halves_as_they_arrive(&mut self) -> Result<(), OrderError> {
        if self.library_is_empty() {
            self.read_metadata_from_files();
        }
        let read = self.metadata.join_reader();
        self.ingest.engine()?.read_joined_halves_with(read);
        Ok(())
    }

    fn show_ingest_destination(&mut self, destination: &Path, transaction: &mut Tx) {
        if !self.folder.holds(destination) {
            self.open_folder(destination, transaction);
            self.finish_listing_folders(transaction);
        }
        if self.browsing.view_mode() != ViewMode::Grid {
            self.return_to_grid(transaction);
        }
        self.browsing.follow_arrivals();
    }
}

impl IngestState {
    pub(crate) fn can_start(
        &self,
        active_template: Option<&Path>,
        code_replacement_files: &[PathBuf],
    ) -> bool {
        self.order_for_new_cards(active_template, code_replacement_files)
            .is_ok()
            && !(self.cards_to_ingest().is_empty() && self.card_folders_to_watch().is_empty())
    }

    fn detect_cards_in_background(&mut self) {
        let post = self.inbox.post();
        let detect_cards = std::thread::Builder::new()
            .name("card-detect".into())
            .spawn(move || match photorig_ingest::detect_cards() {
                Ok(cards) => {
                    for card in cards {
                        post.send(IngestMessage::VolumeAppeared {
                            media: media_mounted_at(card.root()),
                            card,
                        });
                    }
                }
                Err(error) => {
                    eprintln!("card detection: {}", crate::error::describe(&error));
                }
            });
        if let Err(error) = detect_cards {
            eprintln!("card detection: {error}");
        }
    }

    fn cards_free_to_survey(&self) -> Vec<Card> {
        self.available
            .all()
            .iter()
            .map(|known| known.card.clone())
            .filter(|card| {
                !self.is_copying(card.id())
                    && !self.ejecting.contains(&card.id())
                    && self.watched_folder(card.id()).is_none()
            })
            .collect()
    }

    pub(crate) fn cards_to_ingest(&self) -> Vec<Card> {
        self.sources_to_copy()
            .map(|known| known.card.clone())
            .collect()
    }

    pub(crate) fn settings_are_locked(&self) -> bool {
        self.running_order().is_some()
    }

    fn begin_card_runs(&mut self, order: &IngestOrder, cards: &[Card]) {
        self.runs.retain(CardRun::is_copying);
        for card in cards {
            let media = self.available.media_of(card.id()).unwrap_or(Media::Card);
            self.runs
                .push(CardRun::starting(card.id(), card.label(), media));
            self.destination_of_card
                .insert(card.id(), order.destination.clone());
        }
    }

    pub(crate) fn amount_to_copy(&self) -> Option<AmountToCopy> {
        let filters = self.options.ingest_filters();
        amount_to_copy(self.sources_to_copy(), &filters)
    }

    pub(crate) fn order_for_new_cards(
        &self,
        active_template: Option<&Path>,
        code_replacement_files: &[PathBuf],
    ) -> Result<IngestOrder, OrderError> {
        match self.running_order() {
            Some(running) => Ok(running.clone()),
            None => {
                IngestOrder::from_choices(&self.options, active_template, code_replacement_files)
            }
        }
    }

    pub(crate) fn sheet_problem(
        &self,
        active_template: Option<&Path>,
        code_replacement_files: &[PathBuf],
    ) -> Option<Problem> {
        let from_choices = match self.order_for_new_cards(active_template, code_replacement_files) {
            Ok(_) | Err(OrderError::NoDestination) => None,
            Err(error) => Some(error.problem()),
        };
        let unchecked = || self.unchecked_copies_problem();
        self.problem.clone().or(from_choices).or_else(unchecked)
    }

    fn unchecked_copies_problem(&self) -> Option<Problem> {
        let filters = self.options.ingest_filters();
        let failure = self
            .sources_to_copy()
            .find_map(|source| source.check_failure(&filters))?;
        Some(Problem::new(
            "Cannot check ingested files",
            failure.to_owned(),
        ))
    }
}

fn prepare_destination(order: IngestOrder, cards: &[Card]) -> Result<IngestOrder, OrderError> {
    let is_on_a_card = |folder: &Path| {
        let resolved = resolved_as_far_as_it_exists(folder);
        cards.iter().any(|card| resolved.starts_with(card.root()))
    };
    if is_on_a_card(&order.destination) || order.backup.as_deref().is_some_and(is_on_a_card) {
        return Err(OrderError::DestinationOnCard);
    }
    std::fs::create_dir_all(&order.destination).map_err(OrderError::CreateDestination)?;
    Ok(IngestOrder {
        destination: canonical(&order.destination),
        ..order
    })
}

fn create_backup(order: &IngestOrder) -> Result<(), OrderError> {
    let Some(backup) = &order.backup else {
        return Ok(());
    };
    std::fs::create_dir_all(backup).map_err(OrderError::CreateBackup)?;
    match canonical(backup) == order.destination {
        true => Err(OrderError::BackupIsDestination),
        false => Ok(()),
    }
}

fn resolved_as_far_as_it_exists(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find_map(|ancestor| {
            let real = photorig_core::path::canonicalize(ancestor).ok()?;
            Some(real.join(folder.strip_prefix(ancestor).ok()?))
        })
        .unwrap_or_else(|| folder.to_owned())
}
