use rune_kit::NumberFieldState;

const DEFAULT_LONG_EDGE: f64 = 2048.0;

#[derive(Debug, Clone)]
pub(crate) struct ResizeChoice {
    pub(crate) enabled: bool,
    pub(crate) long_edge: NumberFieldState,
}

impl ResizeChoice {
    pub(crate) fn off() -> Self {
        Self {
            enabled: false,
            long_edge: NumberFieldState::empty(),
        }
    }

    pub(crate) fn remembered(saved_long_edge: Option<u32>) -> Self {
        match saved_long_edge {
            Some(long_edge) => Self {
                enabled: true,
                long_edge: NumberFieldState::new(Some(f64::from(long_edge))),
            },
            None => Self::off(),
        }
    }

    pub(crate) fn toggle(&mut self) {
        self.enabled = !self.enabled;
        if self.enabled && self.long_edge.as_i64().is_none() {
            self.long_edge.set_value(Some(DEFAULT_LONG_EDGE));
        }
    }

    pub(crate) fn pixels(&self) -> Option<u32> {
        let long_edge = self.long_edge.as_i64()?;
        let chosen = u32::try_from(long_edge).ok()?;
        (self.enabled && chosen > 0).then_some(chosen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_choice_resizes_nothing() {
        assert_eq!(ResizeChoice::off().pixels(), None);
    }

    #[test]
    fn switching_it_on_proposes_a_long_edge() {
        let mut choice = ResizeChoice::off();

        choice.toggle();

        assert_eq!(choice.pixels(), Some(2048));
    }

    #[test]
    fn switching_it_off_again_keeps_the_typed_edge_but_resizes_nothing() {
        let mut choice = ResizeChoice::remembered(Some(1600));

        choice.toggle();

        assert_eq!(choice.pixels(), None);
        choice.toggle();
        assert_eq!(choice.pixels(), Some(1600));
    }

    #[test]
    fn a_remembered_edge_switches_resizing_on() {
        assert_eq!(ResizeChoice::remembered(Some(1280)).pixels(), Some(1280));
        assert_eq!(ResizeChoice::remembered(None).pixels(), None);
    }
}
