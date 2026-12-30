//! Type-ahead: typing at a list jumps to the row whose name starts with the word.
//!
//! The same rules as Azur Files' listing, plus the one Explorer has that it does
//! not: pressing one letter repeatedly steps through the rows starting with it,
//! without waiting for the word to time out in between.

use egui::Ui;
use std::borrow::Cow;

/// Seconds between two keystrokes past which the second starts a new word.
const GAP: f64 = 1.0;

/// The word being typed, and when its last letter arrived.
#[derive(Default)]
pub struct TypeAhead {
    /// Lower-cased.
    word: String,
    at: f64,
}

impl TypeAhead {
    /// Add one character and answer the row to jump to, if any matches.
    ///
    /// `current` is the selected row, and the search wraps past the last one.
    pub fn push<'a>(
        &mut self,
        ch: char,
        now: f64,
        current: Option<usize>,
        n_rows: usize,
        name_of: impl Fn(usize) -> Option<Cow<'a, str>>,
    ) -> Option<usize> {
        let fresh = self.word.is_empty() || now - self.at > GAP;
        if fresh {
            self.word.clear();
            // No name starts with a space, so one can only be inside a word.
            if ch == ' ' {
                return None;
            }
        }
        self.at = now;
        self.word.extend(ch.to_lowercase());

        let find = |prefix: &str, start: usize| {
            (0..n_rows)
                .map(|offset| (start + offset) % n_rows)
                .find(|&r| name_of(r).is_some_and(|name| starts_with(&name, prefix)))
        };
        let here = current.unwrap_or(0);
        let next = current.map_or(0, |r| r + 1);

        // A fresh word looks past the current row, so a letter typed again later
        // moves on. One that extends the word starts from the current row, which is
        // kept for as long as it still matches.
        find(&self.word, if fresh { next } else { here }).or_else(|| {
            // Nothing is called "sss": that is `s` pressed three times.
            let mut letters = self.word.chars();
            let first = letters.next()?;
            (!fresh && letters.all(|c| c == first))
                .then(|| find(first.encode_utf8(&mut [0; 4]), next))
                .flatten()
        })
    }
}

/// Whether `name` starts with `prefix`, which is already lower-case.
fn starts_with(name: &str, prefix: &str) -> bool {
    let mut name = name.chars().flat_map(char::to_lowercase);
    prefix.chars().all(|c| name.next() == Some(c))
}

/// The text typed at the list this frame, and the frame's time.
///
/// `None` while a widget holds focus -- the filter box, a dialog's button -- or a
/// menu is open, whose subject must not change under it; and for a shortcut's letter.
pub fn typed(ui: &Ui) -> Option<(String, f64)> {
    let (text, now) = ui.input(|i| {
        let mut text = String::new();
        if !i.modifiers.ctrl && !i.modifiers.command && !i.modifiers.alt {
            for event in &i.events {
                if let egui::Event::Text(t) = event {
                    text.push_str(t);
                }
            }
        }
        (text, i.time)
    });
    let ctx = ui.ctx();
    (!text.is_empty()
        && ctx.memory(|m| m.focused().is_none())
        && !egui::Popup::is_any_open(ctx))
    .then_some((text, now))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = [
        "chrome.exe",
        "Search Host",
        "services.exe",
        "svchost.exe",
        "\u{c9}diteur",
        "System",
    ];

    /// Type `text` with `step` seconds between letters, following the selection.
    fn walk(text: &str, step: f64, from: Option<usize>) -> Option<usize> {
        let mut ta = TypeAhead::default();
        let mut row = from;
        for (n, ch) in text.chars().enumerate() {
            let now = 10.0 + n as f64 * step;
            row = ta
                .push(ch, now, row, NAMES.len(), |r| Some(NAMES[r].into()))
                .or(row);
        }
        row
    }

    #[test]
    fn finds_the_name_whatever_its_case() {
        assert_eq!(walk("sy", 0.1, None), Some(5));
        assert_eq!(walk("SER", 0.1, None), Some(2));
        assert_eq!(walk("\u{e9}d", 0.1, None), Some(4));
        assert_eq!(walk("search h", 0.1, None), Some(1), "a space inside a word");
    }

    #[test]
    fn keeps_the_row_while_it_still_matches() {
        assert_eq!(walk("s", 0.1, Some(1)), Some(2));
        assert_eq!(walk("se", 0.1, Some(1)), Some(2));
    }

    /// Quickly or slowly, one letter pressed again moves on, and wraps.
    #[test]
    fn a_repeated_letter_steps_through_its_matches() {
        for step in [0.1, 5.0] {
            assert_eq!(walk("s", step, None), Some(1));
            assert_eq!(walk("ss", step, None), Some(2));
            assert_eq!(walk("ssss", step, None), Some(5));
            assert_eq!(walk("sssss", step, None), Some(1));
        }
    }

    #[test]
    fn a_pause_starts_a_new_word() {
        assert_eq!(walk("sc", 5.0, None), Some(0));
        assert_eq!(walk("sc", 0.1, None), Some(1), "nothing starts with sc");
    }

    #[test]
    fn stays_put_when_nothing_matches() {
        assert_eq!(walk("x", 0.1, Some(3)), Some(3));
        assert_eq!(walk(" ", 0.1, Some(3)), Some(3));
        let none = TypeAhead::default().push('a', 0.0, None, 0, |_| None);
        assert_eq!(none, None, "an empty list");
    }

    /// The events reach it, and a shortcut or a focused field keeps its letters.
    #[test]
    fn reads_only_what_is_typed_at_the_list() {
        let read = |modifiers, focus: bool| {
            let ctx = egui::Context::default();
            let input = egui::RawInput {
                modifiers,
                events: vec![egui::Event::Text("s".to_owned())],
                ..Default::default()
            };
            let mut out = None;
            let _ = ctx.run_ui(input, |ui| {
                if focus {
                    ui.memory_mut(|m| m.request_focus(egui::Id::new("filter")));
                }
                out = typed(ui).map(|(text, _)| text);
            });
            out
        };
        assert_eq!(read(egui::Modifiers::NONE, false).as_deref(), Some("s"));
        assert_eq!(read(egui::Modifiers::SHIFT, false).as_deref(), Some("s"));
        assert_eq!(read(egui::Modifiers::CTRL, false), None);
        assert_eq!(read(egui::Modifiers::ALT, false), None);
        assert_eq!(read(egui::Modifiers::NONE, true), None);
    }
}
