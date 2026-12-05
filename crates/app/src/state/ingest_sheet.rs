use std::path::{Path, PathBuf};

use cull_core::CardId;
use cull_ingest::{Card, CardSurvey, survey_card};
use rune::{FileDialogOptions, TextEdit, Tx};

use super::{Overlay, State, ViewMode, canonical};
use crate::ingest::{
    AmountToCopy, CardOrigin, CardRun, IngestForm, IngestMessage, IngestOrder, Media, OrderError,
    amount_to_copy, measure_free_space_in_background, media_mounted_at,
};
use crate::problem::Problem;
use crate::settings::{IngestFileTypes, IngestLocks};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IngestPath {
    Destination,
    Backup,
    Template,
}

impl State {
    pub(crate) fn open_ingest_sheet(&mut self) {
        self.commit_open_field();
        self.reset_ingest_form();
        self.ingest.problem = None;
        self.ingest.watch_volumes_once();
        self.overlay = Overlay::Ingest;
        self.survey_cards_on_the_sheet();
        self.measure_free_space_of_chosen_folders();
    }

    pub(crate) fn reset_ingest_form(&mut self) {
        let defaults = &self.settings.ingest;
        self.ingest.form = IngestForm {
            folder_template: TextEdit::new(&defaults.folder_template),
            file_name_template: TextEdit::new(&defaults.file_name_template),
        };
    }

    pub(crate) fn save_typed_ingest_templates(&mut self) {
        self.settings.ingest.folder_template = self.ingest.form.folder_template.text.clone();
        self.settings.ingest.file_name_template = self.ingest.form.file_name_template.text.clone();
        self.save_ingest_settings();
    }

    pub(crate) fn set_ingest_path(&mut self, which: IngestPath, path: Option<PathBuf>) {
        match which {
            IngestPath::Destination => {
                self.settings.ingest.destination = path;
                self.survey_cards_on_the_sheet();
            }
            IngestPath::Backup => self.settings.ingest.backup = path,
            IngestPath::Template => return self.set_active_template_from_ingest(path),
        }
        self.save_ingest_settings();
        self.measure_free_space_of_chosen_folders();
    }

    fn set_active_template_from_ingest(&mut self, path: Option<PathBuf>) {
        self.settings.ingest.apply_template |= path.is_some();
        if let Some(chosen) = &path {
            self.settings.remember_template(chosen.clone());
        }
        self.set_metadata_template(path);
        self.ingest.problem = None;
    }

    pub(crate) fn toggle_ingest_verify(&mut self) {
        self.settings.ingest.verify = !self.settings.ingest.verify;
        self.save_ingest_settings();
    }

    pub(crate) fn toggle_ingest_template(&mut self) {
        self.settings.ingest.apply_template = !self.settings.ingest.apply_template;
        self.save_ingest_settings();
    }

    pub(crate) fn toggle_ingest_rename(&mut self) {
        self.settings.ingest.rename = !self.settings.ingest.rename;
        self.save_ingest_settings();
    }

    pub(crate) fn toggle_ingest_skip(&mut self) {
        self.settings.ingest.skip_ingested = !self.settings.ingest.skip_ingested;
        self.save_ingest_settings();
    }

    pub(crate) fn set_ingest_file_types(&mut self, file_types: IngestFileTypes) {
        if self.ingest_settings_are_locked() {
            return;
        }
        self.settings.ingest.file_types = file_types;
        self.save_ingest_settings();
    }

    pub(crate) fn set_ingest_locks(&mut self, locks: IngestLocks) {
        if self.ingest_settings_are_locked() {
            return;
        }
        self.settings.ingest.locks = locks;
        self.save_ingest_settings();
    }

    fn save_ingest_settings(&mut self) {
        self.ingest.problem = None;
        self.save_settings();
    }

    pub(crate) fn choose_ingest_path(&mut self, which: IngestPath, transaction: &mut Tx) {
        let chosen = move |state: &mut State, chosen: Option<PathBuf>| {
            state.set_ingest_path(which, chosen.or_else(|| state.ingest_path(which)));
        };
        match which {
            IngestPath::Destination => ask_for_folder("Destination", transaction, chosen),
            IngestPath::Backup => ask_for_folder("Backup", transaction, chosen),
            IngestPath::Template => ask_for_file("Metadata template", transaction, chosen),
        }
    }

    fn ingest_path(&self, which: IngestPath) -> Option<PathBuf> {
        let defaults = &self.settings.ingest;
        match which {
            IngestPath::Destination => defaults.destination.clone(),
            IngestPath::Backup => defaults.backup.clone(),
            IngestPath::Template => self.settings.metadata_template.clone(),
        }
    }

    pub(crate) fn choose_card_folder(&mut self, transaction: &mut Tx) {
        ask_for_folder("Add folder", transaction, |state, chosen| {
            if let Some(folder) = chosen {
                state.add_card_folder(&folder);
            }
        });
    }

    pub(crate) fn add_card_folder(&mut self, folder: &Path) {
        match Card::open(folder) {
            Ok(card) => self.offer_card(card, Media::Folder, CardOrigin::AddedFolder),
            Err(error) => self.report_problem("Cannot add folder", &error),
        }
    }

    pub(crate) fn remove_card_folder(&mut self, card: CardId) {
        self.ingest.available.remove_added_folder(card);
    }

    pub(super) fn offer_card(&mut self, card: Card, media: Media, origin: CardOrigin) {
        if !self.ingest.available.add(card.clone(), media, origin) {
            return;
        }
        self.survey_card_in_background(&card);
    }

    pub(crate) fn refresh_cards(&mut self) {
        self.survey_cards_on_the_sheet();
        self.detect_cards_in_background();
    }

    fn detect_cards_in_background(&mut self) {
        let post = self.ingest.inbox.post();
        let detect_cards = std::thread::Builder::new()
            .name("card-detect".into())
            .spawn(move || match cull_ingest::detect_cards() {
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

    fn survey_cards_on_the_sheet(&mut self) {
        for card in self.cards_free_to_survey() {
            self.survey_card_in_background(&card);
        }
    }

    pub(super) fn survey_finished_card_if_on_the_open_sheet(&mut self, card: CardId) {
        if self.overlay != Overlay::Ingest {
            return;
        }
        let finished = self.cards_free_to_survey();
        if let Some(finished) = finished.iter().find(|known| known.id() == card) {
            self.survey_card_in_background(finished);
        }
    }

    fn cards_free_to_survey(&self) -> Vec<Card> {
        self.ingest
            .available
            .all()
            .iter()
            .map(|known| known.card.clone())
            .filter(|card| {
                !self.ingest.is_copying(card.id()) && !self.ingest.ejecting.contains(&card.id())
            })
            .collect()
    }

    fn survey_card_in_background(&mut self, card: &Card) {
        let destination = self.settings.ingest.destination.clone();
        let history = self.ingest.history_of(destination.as_deref());
        let post = self.ingest.inbox.post();
        let card = card.clone();
        let surveying = std::thread::Builder::new()
            .name("card-survey".into())
            .spawn(move || match survey_card(&card, history.as_ref()) {
                Ok(survey) => post.send(IngestMessage::CardSurveyed {
                    card: card.id(),
                    destination,
                    survey,
                }),
                Err(error) => eprintln!("card survey: {}", error),
            });
        if let Err(error) = surveying {
            eprintln!("card survey: {error}");
        }
    }

    pub(super) fn record_survey_for(
        &mut self,
        card: CardId,
        destination: Option<&Path>,
        survey: CardSurvey,
    ) {
        if self.settings.ingest.destination.as_deref() == destination {
            self.ingest.available.record_survey(card, survey);
        }
    }

    fn measure_free_space_of_chosen_folders(&self) {
        let chosen = &self.settings.ingest;
        for folder in chosen.destination.iter().chain(&chosen.backup) {
            measure_free_space_in_background(
                folder.clone(),
                self.ingest.free_space_reading(),
                self.ingest.inbox.post(),
            );
        }
    }

    pub(crate) fn amount_to_copy(&self) -> Option<AmountToCopy> {
        let filters = self.settings.ingest.ingest_filters();
        amount_to_copy(self.ingest.sources_to_copy(), &filters)
    }

    pub(crate) fn cards_to_ingest(&self) -> Vec<Card> {
        self.ingest
            .sources_to_copy()
            .map(|known| known.card.clone())
            .collect()
    }

    pub(crate) fn order_for_new_cards(&self) -> Result<IngestOrder, OrderError> {
        match self.ingest.running_order() {
            Some(running) => Ok(running.clone()),
            None => IngestOrder::from_settings(&self.settings),
        }
    }

    pub(crate) fn ingest_settings_are_locked(&self) -> bool {
        self.ingest.running_order().is_some()
    }

    pub(crate) fn ingest_sheet_problem(&self) -> Option<Problem> {
        let from_settings = match self.order_for_new_cards() {
            Ok(_) | Err(OrderError::NoDestination) => None,
            Err(error) => Some(error.problem()),
        };
        self.ingest.problem.clone().or(from_settings)
    }

    pub(crate) fn can_start_ingest(&self) -> bool {
        self.order_for_new_cards().is_ok() && !self.cards_to_ingest().is_empty()
    }

    pub(crate) fn start_ingest(&mut self, transaction: &mut Tx) {
        let cards = self.cards_to_ingest();
        if cards.is_empty() {
            return;
        }
        if let Err(error) = self.try_start_ingest(cards, transaction) {
            self.ingest.problem = Some(error.problem());
        }
    }

    fn try_start_ingest(
        &mut self,
        cards: Vec<Card>,
        transaction: &mut Tx,
    ) -> Result<(), OrderError> {
        let order = prepare_destination(self.order_for_new_cards()?, &cards)?;
        order.load_metadata_template()?;
        self.ingest.engine()?;
        self.ingest.remember_session_order(order.clone());
        self.close_overlay();
        self.show_ingest_destination(&order.destination, transaction);
        self.begin_card_runs(&order, &cards);
        self.ingest.engine()?.ingest(order, cards);
        Ok(())
    }

    fn show_ingest_destination(&mut self, destination: &Path, transaction: &mut Tx) {
        if self.folder.path.as_deref() != Some(destination) {
            self.open_folder(destination, transaction);
        }
        if self.view_mode != ViewMode::Grid {
            self.return_to_grid(transaction);
        }
        self.ingest.follows_arrivals = true;
    }

    fn begin_card_runs(&mut self, order: &IngestOrder, cards: &[Card]) {
        self.ingest.runs.retain(CardRun::is_copying);
        for card in cards {
            let media = self
                .ingest
                .available
                .media_of(card.id())
                .unwrap_or(Media::Card);
            self.ingest
                .runs
                .push(CardRun::starting(card.id(), card.label(), media));
            self.ingest
                .destination_of_card
                .insert(card.id(), order.destination.clone());
        }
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

fn resolved_as_far_as_it_exists(folder: &Path) -> PathBuf {
    folder
        .ancestors()
        .find_map(|ancestor| {
            let real = cull_core::path::canonicalize(ancestor).ok()?;
            Some(real.join(folder.strip_prefix(ancestor).ok()?))
        })
        .unwrap_or_else(|| folder.to_owned())
}

fn ask_for_folder(
    title: &str,
    transaction: &mut Tx,
    use_choice: impl FnOnce(&mut State, Option<PathBuf>) + 'static,
) {
    transaction.open_folder(
        dialog_titled(title),
        |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(choice) => use_choice(state, choice),
                Err(error) => state.report_problem("Folder dialog failed", &error),
            }
        },
    );
}

fn ask_for_file(
    title: &str,
    transaction: &mut Tx,
    use_choice: impl FnOnce(&mut State, Option<PathBuf>) + 'static,
) {
    transaction.open_file(
        dialog_titled(title),
        |state: &mut State, chosen, transaction| {
            transaction.instant();
            match chosen {
                Ok(choice) => use_choice(state, choice),
                Err(error) => state.report_problem("File dialog failed", &error),
            }
        },
    );
}

fn dialog_titled(title: &str) -> FileDialogOptions {
    FileDialogOptions {
        title: title.into(),
        ..FileDialogOptions::default()
    }
}
