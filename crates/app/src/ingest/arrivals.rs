use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cull_core::{CardId, ImageId, ImageRecord};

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
}

#[derive(Debug, Default)]
pub(crate) struct Arrivals {
    in_listing_order: Vec<Arrival>,
    positions: HashMap<ArrivalKey, usize>,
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

    pub(crate) fn get_mut(&mut self, key: ArrivalKey) -> Option<&mut Arrival> {
        let position = *self.positions.get(&key)?;
        self.in_listing_order.get_mut(position)
    }

    pub(crate) fn bound_for<'a>(
        &'a self,
        destination: &'a Path,
    ) -> impl Iterator<Item = &'a Arrival> {
        self.in_listing_order
            .iter()
            .filter(move |arrival| arrival.destination == destination)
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
        }
    }

    #[test]
    fn listing_a_card_again_replaces_what_was_known_about_its_photos() {
        let mut arrivals = Arrivals::default();
        arrivals.list(copying(1, 10));
        arrivals.withdraw_those_still_copying(CardId(1));

        arrivals.list(copying(1, 10));

        let states: Vec<ArrivalState> = arrivals
            .bound_for(Path::new("/photos"))
            .map(|arrival| arrival.state.clone())
            .collect();
        assert_eq!(states, [ArrivalState::Copying]);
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
