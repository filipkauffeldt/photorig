use rune::{Chord, ChordKey, ChordMod, Key, KeyEvent, Tx};

pub(crate) fn chord_from_event(event: &KeyEvent, transaction: &Tx) -> Option<Chord> {
    let key = chord_key(&event.key, transaction.key_base())?;
    let mods = event.mods;
    let held = [
        (mods.cmd, ChordMod::Primary),
        (mods.ctrl && !mods.cmd, ChordMod::Ctrl),
        (mods.alt, ChordMod::Alt),
        (mods.shift, ChordMod::Shift),
        (mods.logo && !mods.cmd, ChordMod::Super),
    ];
    Some(
        held.into_iter()
            .filter(|(is_held, _)| *is_held)
            .fold(Chord::new(key), |chord, (_, modifier)| chord.with(modifier)),
    )
}

fn chord_key(key: &Key, unshifted: Option<char>) -> Option<ChordKey> {
    let named = match key {
        Key::Text(text) => {
            let mut characters = text.chars();
            let (Some(character), None) = (characters.next(), characters.next()) else {
                return None;
            };
            ChordKey::Char(unshifted.unwrap_or(character))
        }
        Key::Command(character) => ChordKey::Char(unshifted.unwrap_or(*character)),
        Key::Function(number) => ChordKey::Function(*number),
        Key::Enter => ChordKey::Enter,
        Key::Tab => ChordKey::Tab,
        Key::Escape => ChordKey::Escape,
        Key::Backspace => ChordKey::Backspace,
        Key::Delete => ChordKey::Delete,
        Key::Insert => ChordKey::Insert,
        Key::Home => ChordKey::Home,
        Key::End => ChordKey::End,
        Key::PageUp => ChordKey::PageUp,
        Key::PageDown => ChordKey::PageDown,
        Key::Left => ChordKey::Left,
        Key::Right => ChordKey::Right,
        Key::Up => ChordKey::Up,
        Key::Down => ChordKey::Down,
        _ => return None,
    };
    Some(named)
}
