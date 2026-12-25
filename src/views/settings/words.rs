//! The visualizer's choices in people's words. Their rows carry the words
//! config.toml takes (`bottom_band`), and their help texts are also the
//! comments above those keys there, where the word to type is what matters. On
//! screen both read "Bottom Band".

use std::borrow::Cow;

use super::items::SettingValue;

/// Whether `word` is one config.toml takes rather than a label. The app's own
/// name (a choice of MilkDrop's presets) is written this way everywhere.
fn is_config_word(word: &str) -> bool {
    word != "nokkvi"
        && word.starts_with(|c: char| c.is_ascii_lowercase())
        && word
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A choice as its badge reads: `bottom_band` is "Bottom Band", and a choice
/// that is a label already stays as it is.
pub(super) fn choice_words(choice: &str) -> Cow<'_, str> {
    if !is_config_word(choice) {
        return Cow::Borrowed(choice);
    }
    let words: Vec<String> = choice
        .split('_')
        .map(|word| {
            let mut letters = word.chars();
            letters.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + letters.as_str()
            })
        })
        .collect();
    Cow::Owned(words.join(" "))
}

/// The words the badges of a row with this value stand for, as a help text
/// names them.
pub(super) fn choices_of(value: &SettingValue) -> &[&'static str] {
    match value {
        SettingValue::Enum { options, .. } => options,
        SettingValue::Bool(_) => &["on", "off"],
        _ => &[],
    }
}

/// A help text on screen: the config words in it as their badges read. Those
/// are the ones with an underscore anywhere, and `options` where a line
/// explains them ("static / wave: fixed gradient").
pub(super) fn help_words<'a>(help: &'a str, options: &[&str]) -> Cow<'a, str> {
    if options.iter().all(|option| !is_config_word(option)) && !help.contains('_') {
        return Cow::Borrowed(help);
    }
    let line_words = |line: &str| -> String {
        let explained = line.split_once(": ").filter(|(head, _)| {
            head.split(" / ")
                .all(|word| options.contains(&word) && is_config_word(word))
        });
        let (head, rest) = explained.unwrap_or(("", line));
        let mut out: Vec<String> = Vec::new();
        for word in head.split(" / ").filter(|word| !word.is_empty()) {
            out.push(choice_words(word).into_owned());
        }
        let mut text = out.join(" / ");
        if explained.is_some() {
            text.push_str(": ");
        }
        for (at, word) in rest.split(' ').enumerate() {
            if at > 0 {
                text.push(' ');
            }
            let bare = word.trim_end_matches([':', '.', ',']);
            if bare.contains('_') && is_config_word(bare) {
                text.push_str(&choice_words(bare));
                text.push_str(&word[bare.len()..]);
            } else {
                text.push_str(word);
            }
        }
        text
    };
    Cow::Owned(
        help.split('\n')
            .map(line_words)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_word_reads_as_a_label_and_a_label_stays() {
        assert_eq!(choice_words("bottom_band"), "Bottom Band");
        assert_eq!(choice_words("static"), "Static");
        assert_eq!(choice_words("Mini Player"), "Mini Player");
        assert_eq!(choice_words("ReplayGain (Track)"), "ReplayGain (Track)");
    }

    #[test]
    fn a_help_text_reads_as_its_badges() {
        assert_eq!(
            help_words(
                "Where it is drawn\nbottom_band: a band\nstatic / wave: fixed; wave stretches",
                &["bottom_band", "static", "wave"]
            ),
            "Where it is drawn\nBottom Band: a band\nStatic / Wave: fixed; wave stretches"
        );
        assert_eq!(
            help_words(
                "% of the card with Placement on now_playing_card: high",
                &[]
            ),
            "% of the card with Placement on Now Playing Card: high"
        );
        assert_eq!(help_words("Low is soft", &["Low", "High"]), "Low is soft");
    }

    /// No row of Settings shows a word only config.toml knows, in its badges
    /// or its help.
    #[test]
    fn no_row_shows_a_config_word() {
        for item in crate::views::settings::search_coverage_tests::all_rows() {
            let options = choices_of(&item.value);
            for option in options
                .iter()
                .filter(|_| !matches!(item.value, SettingValue::Bool(_)))
            {
                let shown = choice_words(option);
                assert!(!is_config_word(&shown), "{}: {shown}", item.key);
            }
            let help = item.subtitle.as_deref().unwrap_or_default();
            let help = help_words(help, options);
            for line in help.lines() {
                let head = line.split_once(": ").map_or("", |(head, _)| head);
                assert!(
                    head.split(" / ")
                        .all(|word| !(options.contains(&word) && is_config_word(word))),
                    "{}: {line}",
                    item.key
                );
            }
            for word in help.split([' ', '/', '\n']) {
                let bare = word.trim_end_matches([':', '.', ',']);
                assert!(
                    !(bare.contains('_') && is_config_word(bare)),
                    "{}: {help}",
                    item.key
                );
            }
        }
    }
}
