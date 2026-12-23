use std::collections::HashMap;
use std::path::{Path, PathBuf};

use photorig_core::{CardId, ImageId, ImageRecord};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ArrivalKey {
    pub(crate) card: CardId,
    pub(crate) photo: ImageId,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ArrivalState {
    Copying,
    Failed,
    Withdrawn,
    Landed(Box<ImageRecord>),
}

#[derive(Debug, Clone)]
pub(crate) struct Arrival {
    pub(crate) key: ArrivalKey,
    pub(crate) source: PathBuf,
    pub(crate) destination: PathBuf,
    pub(crate) state: ArrivalState,
    pub(crate) partner: Option<PathBuf>,
}

impl Arrival {
    fn is_shown_in(&self, folder: &Path) -> bool {
        match &self.state {
            ArrivalState::Landed(record) => record.path.parent() == Some(folder),
            ArrivalState::Copying | ArrivalState::Failed => self.destination == folder,
            ArrivalState::Withdrawn => false,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Arrivals {
    in_listing_order: Vec<Arrival>,
    positions: HashMap<ArrivalKey, usize>,
    landed_at: HashMap<PathBuf, Vec<usize>>,
}

impl Arrivals {
    pub(crate) fn list(&mut self, arrival: Arrival) {
        match self.positions.get(&arrival.key) {
            Some(&position) => self.in_listing_order[position] = arrival,
            None => {
                self.positions
                    .insert(arrival.key, self.in_listing_order.len());
                self.in_listing_order.push(arrival);
            }
        }
    }

    pub(crate) fn land(&mut self, key: ArrivalKey, record: ImageRecord) -> Option<&Arrival> {
        let position = *self.positions.get(&key)?;
        let arrival = self.in_listing_order.get_mut(position)?;
        self.landed_at
            .entry(record.path.clone())
            .or_default()
            .push(position);
        arrival.state = ArrivalState::Landed(Box::new(record));
        Some(arrival)
    }

    pub(crate) fn note_partner(&mut self, key: ArrivalKey, partner: PathBuf) {
        if let Some(arrival) = self.get_mut(key) {
            arrival.partner = Some(partner);
        }
    }

    pub(crate) fn landed_before(&self, key: ArrivalKey, file: &Path) -> Option<&ImageRecord> {
        (self.landed_at.get(file).into_iter().flatten()).find_map(|&position| {
            let arrival = &self.in_listing_order[position];
            match &arrival.state {
                ArrivalState::Landed(record) if arrival.key != key => Some(&**record),
                _ => None,
            }
        })
    }

    // What landed as one half alone is shown by the pair from now on.
    pub(crate) fn withdraw_other_halves(&mut self, key: ArrivalKey, pair: &ImageRecord) {
        let files = [Some(&pair.path), pair.companion.as_ref()];
        for file in files.into_iter().flatten() {
            for &position in self.landed_at.get(file).into_iter().flatten() {
                let arrival = &mut self.in_listing_order[position];
                let landed_there = matches!(
                    &arrival.state,
                    ArrivalState::Landed(record) if record.path == *file
                );
                if arrival.key != key && landed_there {
                    arrival.state = ArrivalState::Withdrawn;
                }
            }
        }
    }

    pub(crate) fn get(&self, key: ArrivalKey) -> Option<&Arrival> {
        let position = *self.positions.get(&key)?;
        self.in_listing_order.get(position)
    }

    pub(crate) fn get_mut(&mut self, key: ArrivalKey) -> Option<&mut Arrival> {
        let position = *self.positions.get(&key)?;
        self.in_listing_order.get_mut(position)
    }

    pub(crate) fn shown_in<'a>(&'a self, folder: &'a Path) -> impl Iterator<Item = &'a Arrival> {
        self.in_listing_order
            .iter()
            .filter(move |arrival| arrival.is_shown_in(folder))
    }

    pub(crate) fn withdraw_those_still_copying(&mut self, card: CardId) -> Vec<ArrivalKey> {
        let unfinished = self
            .in_listing_order
            .iter_mut()
            .filter(|arrival| arrival.key.card == card && arrival.state == ArrivalState::Copying);
        unfinished
            .map(|arrival| {
                arrival.state = ArrivalState::Withdrawn;
                arrival.key
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copying(card: u32, photo: u64) -> Arrival {
        Arrival {
            key: ArrivalKey {
                card: CardId(card),
                photo: ImageId(photo),
            },
            source: format!("/card/{photo}.NEF").into(),
            destination: "/photos".into(),
            state: ArrivalState::Copying,
            partner: None,
        }
    }

    #[test]
    fn listing_a_card_again_replaces_what_was_known_about_its_photos() {
        let mut arrivals = Arrivals::default();
        arrivals.list(copying(1, 10));
        arrivals.withdraw_those_still_copying(CardId(1));

        arrivals.list(copying(1, 10));

        let states: Vec<ArrivalState> = arrivals
            .shown_in(Path::new("/photos"))
            .map(|arrival| arrival.state.clone())
            .collect();
        assert_eq!(states, [ArrivalState::Copying]);
    }

    #[test]
    fn a_landed_photo_is_shown_only_in_the_folder_that_received_it() {
        let mut arrivals = Arrivals::default();
        arrivals.list(copying(1, 10));
        let landed = ImageRecord {
            path: "/photos/2026-12-01/10.NEF".into(),
            ..crate::state::tests::record_named("/photos/2026-12-01/10.NEF")
        };
        arrivals.get_mut(copying(1, 10).key).unwrap().state =
            ArrivalState::Landed(Box::new(landed));

        let in_destination = arrivals.shown_in(Path::new("/photos")).count();
        let in_day_folder = arrivals.shown_in(Path::new("/photos/2026-12-01")).count();

        assert_eq!((in_destination, in_day_folder), (0, 1));
    }

    #[test]
    fn withdraws_only_the_unfinished_photos_of_that_card() {
        let mut arrivals = Arrivals::default();
        arrivals.list(copying(1, 10));
        arrivals.list(copying(2, 20));

        let withdrawn = arrivals.withdraw_those_still_copying(CardId(1));

        assert_eq!(withdrawn, [copying(1, 10).key]);
    }
}
