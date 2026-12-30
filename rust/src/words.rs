//! The app's text in the chosen language. Each language has two files with the same text on the
//! same line as in the English one: the Android app's, and `rust/lang` for what only the PC says.
//! Arabic is left out, as egui cannot lay out right-to-left text.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::OnceLock;

macro_rules! language {
    ($code:literal, $name:literal) => {
        Language {
            code: $code,
            name: $name,
            files: [
                include_str!(concat!("../../android/app/src/main/assets/lang/", $code, ".txt")),
                include_str!(concat!("../lang/", $code, ".txt")),
            ],
        }
    };
}

pub struct Language {
    pub code: &'static str,
    /// As its own readers write it.
    pub name: &'static str,
    files: [&'static str; 2],
}

pub const LANGUAGES: [Language; 15] = [
    language!("en", "English"),
    language!("ta", "தமிழ்"),
    language!("hi", "हिन्दी"),
    language!("te", "తెలుగు"),
    language!("ml", "മലയാളം"),
    language!("kn", "ಕನ್ನಡ"),
    language!("bn", "বাংলা"),
    language!("es", "Español"),
    language!("fr", "Français"),
    language!("de", "Deutsch"),
    language!("pt", "Português"),
    language!("ru", "Русский"),
    language!("zh", "中文"),
    language!("ja", "日本語"),
    language!("id", "Bahasa Indonesia"),
];

thread_local! {
    /// Only the window's thread asks for translated text.
    static CHOSEN: Cell<usize> = const { Cell::new(0) };
}

/// Takes a language's code. An unknown one changes nothing.
pub fn choose(code: &str) {
    if let Some(index) = LANGUAGES.iter().position(|language| language.code == code) {
        CHOSEN.set(index);
    }
}

pub fn chosen() -> &'static Language {
    &LANGUAGES[CHOSEN.get()]
}

/// English text to each language's, in the order of `LANGUAGES`.
fn tables() -> &'static [HashMap<&'static str, String>] {
    static TABLES: OnceLock<Vec<HashMap<&'static str, String>>> = OnceLock::new();
    TABLES.get_or_init(|| {
        let english = &LANGUAGES[0].files;
        LANGUAGES
            .iter()
            .map(|language| {
                english
                    .iter()
                    .zip(language.files)
                    .flat_map(|(from, to)| from.lines().zip(to.lines()))
                    // A file holds one text on each line, so a break inside one is written "\n".
                    .map(|(from, to)| (from, to.replace("\\n", "\n")))
                    .collect()
            })
            .collect()
    })
}

/// `english` in the chosen language. Text with no translation stays as it is.
pub fn tr(english: &str) -> &str {
    if CHOSEN.get() == 0 {
        return english;
    }
    // The files write a line break as two characters.
    let found = if english.contains('\n') {
        tables()[CHOSEN.get()].get(english.replace('\n', "\\n").as_str())
    } else {
        tables()[CHOSEN.get()].get(english)
    };
    found.map_or(english, String::as_str)
}

/// `english` in the chosen language, with each {} filled in turn.
pub fn fill(english: &str, values: &[&str]) -> String {
    let mut parts = tr(english).split("{}");
    let mut text = parts.next().unwrap_or_default().to_string();
    let mut values = values.iter();
    for part in parts {
        text.push_str(values.next().copied().unwrap_or("{}"));
        text.push_str(part);
    }
    text
}

/// A download's "4 min 51 sec left", as `engine::time_left` writes it, in the chosen language.
pub fn time_left(left: &str) -> String {
    let numbers: Vec<&str> =
        left.split(' ').filter(|word| word.parse::<u64>().is_ok()).collect();
    match numbers.len() {
        1 => fill("{} sec left", &numbers),
        2 if left.contains(" h ") => fill("{} h {} min left", &numbers),
        2 => fill("{} min {} sec left", &numbers),
        _ => left.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_line() {
        for language in &LANGUAGES {
            for (english, own) in LANGUAGES[0].files.iter().zip(language.files) {
                assert_eq!(english.lines().count(), own.lines().count(), "{}", language.code);
                for (from, to) in english.lines().zip(own.lines()) {
                    assert!(!to.trim().is_empty(), "{}: {from}", language.code);
                    let gaps = |text: &str| text.matches("{}").count();
                    assert_eq!(gaps(from), gaps(to), "{}: {from}", language.code);
                }
            }
        }
    }

    #[test]
    fn translates_and_fills() {
        assert_eq!(tr("Paste"), "Paste");
        choose("ta");
        assert_eq!(tr("Downloads"), "பட்டியல்");
        assert_eq!(tr("not in the list"), "not in the list");
        assert_eq!(fill("{} items", &["3"]), "3 உருப்படிகள்");
        assert!(tr("Instagram stories need a login.\n\nSign in to Instagram in Firefox, then choose \"firefox\" under Login. Or choose \"cookies.txt file\".").contains('\n'));
        assert_ne!(time_left("4 min 51 sec left"), "4 min 51 sec left");
        choose("en");
        assert_eq!(time_left("1 h 5 min left"), "1 h 5 min left");
        assert_eq!(time_left("12 sec left"), "12 sec left");
    }
}
