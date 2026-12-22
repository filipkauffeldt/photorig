use rune::{ElementInfo, Tx};

use super::{SettingsTab, State};
use crate::settings::SwitcherLimit;
use crate::stop_geometry::{
    Arrow, PageStep, Stop, first_stop, nearest_on_the_same_or_an_earlier_row, step_from,
};

pub(crate) const SETTINGS_PAGE: &str = "settings-page";
pub(crate) const CLOSE_SETTINGS: &str = "close-settings";
pub(crate) const SWITCHER_LIMIT_SLIDER: &str = "switcher-limit-slider";
pub(crate) const SWITCHER_LIMIT_BOX: &str = "switcher-limit";
const TYPING_ROLES: [&str; 2] = ["textbox", "spinbutton"];

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum SettingsKeys {
    #[default]
    InTheTabs,
    On(String),
}

pub(crate) fn typing_key(stop: &str) -> String {
    format!("{stop}-typing")
}

impl State {
    pub(crate) fn slider_takes_the_arrow(&self, arrow: Arrow, transaction: &Tx) -> bool {
        let on_the_slider = transaction.focused() == Some(SWITCHER_LIMIT_SLIDER);
        let limit = self.settings.general.folders_in_switcher.most_views();
        match arrow {
            Arrow::Left => on_the_slider && limit > usize::from(SwitcherLimit::FEWEST),
            Arrow::Right => on_the_slider && limit < usize::from(SwitcherLimit::MOST),
            Arrow::Up | Arrow::Down => false,
        }
    }

    pub(crate) fn move_the_settings_keys(&mut self, arrow: Arrow, transaction: &mut Tx) {
        transaction.read_elements(move |state: &mut State, elements, transaction| {
            let stops = page_stops(elements);
            state.move_the_settings_keys_between(&stops, arrow, transaction);
        });
    }

    pub(crate) fn stop_typing_in_settings(&mut self, transaction: &mut Tx) -> bool {
        let Some(SettingsKeys::On(stop)) = self.settings_keys() else {
            return false;
        };
        let ring = transaction.focus_visible();
        transaction.read_elements(move |_: &mut State, elements, transaction| {
            match rect_of(elements, &stop) {
                Some(_) => transaction.focus(stop, ring),
                None => transaction.blur(),
            }
        });
        true
    }

    pub(crate) fn keep_the_settings_keys_through_a_press(&mut self, transaction: &mut Tx) {
        let Some(SettingsKeys::On(pressed)) = self.settings_keys() else {
            return;
        };
        if transaction.focused() != Some(pressed.as_str()) {
            return;
        }
        transaction.read_elements(move |_: &mut State, before, transaction| {
            let Some(place) = rect_of(before, &pressed) else {
                return;
            };
            transaction.read_elements(move |state: &mut State, after, transaction| {
                let stops = page_stops(after);
                let still_there = stops.iter().any(|stop| stop.key == pressed);
                if !still_there {
                    state.give_the_keys_to_the_stop_nearest(place, &stops, transaction);
                }
            });
        });
    }

    fn move_the_settings_keys_between(
        &mut self,
        stops: &[Stop],
        arrow: Arrow,
        transaction: &mut Tx,
    ) {
        let Some(shown) = self.shown_settings_tab() else {
            return;
        };
        let on_a_page_stop = match self.settings_keys() {
            Some(SettingsKeys::On(key)) if stops.iter().any(|stop| stop.key == key) => Some(key),
            _ => None,
        };
        match on_a_page_stop {
            Some(current) => {
                self.step_through_the_page(shown, stops, &current, arrow, transaction);
            }
            None => self.step_through_the_tabs(shown, stops, arrow, transaction),
        }
    }

    fn settings_keys(&self) -> Option<SettingsKeys> {
        self.overlay
            .settings_window()
            .map(|window| window.keys.clone())
    }

    fn keep_the_settings_keys_on(&mut self, keys: SettingsKeys) {
        if let Some(window) = self.overlay.settings_window_mut() {
            window.keys = keys;
        }
    }

    fn shown_settings_tab(&self) -> Option<SettingsTab> {
        self.overlay.settings_window().map(|window| window.tab)
    }

    fn step_through_the_tabs(
        &mut self,
        shown: SettingsTab,
        stops: &[Stop],
        arrow: Arrow,
        transaction: &mut Tx,
    ) {
        match arrow {
            Arrow::Up => self.give_the_keys_to_the_tab(shown.previous(), transaction),
            Arrow::Down => self.give_the_keys_to_the_tab(shown.next(), transaction),
            Arrow::Left => self.give_the_keys_to_the_tab(shown, transaction),
            Arrow::Right => match first_setting(stops) {
                Some(key) => self.give_the_keys_to(&key, transaction),
                None => self.give_the_keys_to_the_tab(shown, transaction),
            },
        }
    }

    fn step_through_the_page(
        &mut self,
        shown: SettingsTab,
        stops: &[Stop],
        current: &str,
        arrow: Arrow,
        transaction: &mut Tx,
    ) {
        match step_from(stops, current, arrow) {
            PageStep::To(key) => self.give_the_keys_to(&key, transaction),
            PageStep::BackToTheTabs => self.give_the_keys_to_the_tab(shown, transaction),
            PageStep::Stay => self.give_the_keys_to(current, transaction),
        }
    }

    fn give_the_keys_to_the_stop_nearest(
        &mut self,
        place: [f32; 4],
        stops: &[Stop],
        transaction: &mut Tx,
    ) {
        match nearest_on_the_same_or_an_earlier_row(stops, place) {
            Some(stop) => self.give_the_keys_to(&stop.key, transaction),
            None => self.give_the_keys_to_the_shown_tab(transaction),
        }
    }

    fn give_the_keys_to_the_shown_tab(&mut self, transaction: &mut Tx) {
        if let Some(shown) = self.shown_settings_tab() {
            self.give_the_keys_to_the_tab(shown, transaction);
        }
    }

    fn give_the_keys_to_the_tab(&mut self, tab: SettingsTab, transaction: &mut Tx) {
        if self.shown_settings_tab() != Some(tab) {
            self.show_settings_tab(tab);
        }
        self.keep_the_settings_keys_on(SettingsKeys::InTheTabs);
        transaction.focus(tab.key(), true);
    }

    fn give_the_keys_to(&mut self, key: &str, transaction: &mut Tx) {
        self.keep_the_settings_keys_on(SettingsKeys::On(key.to_owned()));
        transaction.focus(key, true);
        transaction.scroll_into_view(key);
    }
}

fn first_setting(stops: &[Stop]) -> Option<String> {
    let settings: Vec<Stop> = stops
        .iter()
        .filter(|stop| stop.key != CLOSE_SETTINGS)
        .cloned()
        .collect();
    first_stop(&settings)
        .or_else(|| first_stop(stops))
        .map(|stop| stop.key.clone())
}

fn page_stops(elements: &[ElementInfo]) -> Vec<Stop> {
    let Some(page) = elements
        .iter()
        .find(|element| element.key.as_deref() == Some(SETTINGS_PAGE))
    else {
        return Vec::new();
    };
    let inside_the_page = format!("{}/", page.path);
    elements
        .iter()
        .filter(|element| is_a_stop(element) && element.path.starts_with(&inside_the_page))
        .filter_map(|element| {
            let key = element.key.clone()?;
            Some(Stop {
                key,
                rect: element.rect,
            })
        })
        .collect()
}

fn is_a_stop(element: &ElementInfo) -> bool {
    element.focusable && !element.exiting && !element.inert && !TYPING_ROLES.contains(&element.role)
}

fn rect_of(elements: &[ElementInfo], key: &str) -> Option<[f32; 4]> {
    elements
        .iter()
        .find(|element| element.key.as_deref() == Some(key) && !element.exiting)
        .map(|element| element.rect)
}
