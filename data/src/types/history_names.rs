//! What the names of a song say, for `history_match`: folded for comparing, the
//! artists one by one, and which version of the song a title speaks of.

use std::borrow::Cow;

use crate::types::lyrics::normalize::{casefold, reduce};

/// Artist and title, folded for comparing.
pub(super) type Name = (String, String);

/// Words that tell one version of a song from another.
const VERSION_WORDS: [&str; 25] = [
    "acapella",
    "acoustic",
    "alternate",
    "bootleg",
    "cover",
    "cut",
    "demo",
    "dub",
    "edit",
    "extended",
    "instrumental",
    "karaoke",
    "live",
    "mix",
    "orchestral",
    "remix",
    "reprise",
    "rework",
    "rmx",
    "session",
    "sessions",
    "take",
    "unplugged",
    "version",
    "vip",
];

/// Notes in a title that name the plain song.
const PLAIN_NOTES: [&str; 6] = [
    "album mix",
    "album version",
    "lp version",
    "original",
    "original mix",
    "original version",
];

/// Words of a note that name nobody: "live at the ..." and "live in the ..."
/// are not alike for their "the".
const SMALL_WORDS: [&str; 10] = ["a", "and", "at", "by", "from", "in", "of", "on", "s", "the"];

/// "Live" in other languages, folded.
const LIVE_ABROAD: [&str; 14] = [
    "ao vivo",
    "dal vivo",
    "em concerto",
    "en concert",
    "en concierto",
    "en directo",
    "en public",
    "en vivo",
    "in concert",
    "in concerto",
    "na zywo",
    "концерт",
    "концертная",
    "лайв",
];

/// The same in scripts that leave no space between words.
const LIVE_UNSPACED: [&str; 5] = ["ライブ", "ライヴ", "라이브", "演唱会", "演唱會"];

/// Words before a closing "live" that make it a verb: "Where We Live".
const LIVE_IS_A_VERB: [&str; 14] = [
    "and", "dont", "i", "let", "long", "must", "not", "or", "people", "they", "to", "us", "we",
    "you",
];

/// Names of movements, dances and cues: one composer has many of each.
const WORK_PARTS: [&str; 43] = [
    "adagietto",
    "adagio",
    "allegretto",
    "allegro",
    "allemande",
    "andante",
    "andantino",
    "aria",
    "bourree",
    "chorale",
    "courante",
    "epilogue",
    "etude",
    "finale",
    "fuga",
    "fugue",
    "gavotte",
    "gigue",
    "intermezzo",
    "larghetto",
    "largo",
    "lento",
    "mazurka",
    "menuet",
    "menuetto",
    "minuet",
    "moderato",
    "nocturne",
    "overture",
    "postlude",
    "prelude",
    "presto",
    "prologue",
    "recitative",
    "rondo",
    "sarabande",
    "scherzo",
    "theme",
    "toccata",
    "variation",
    "variations",
    "vivace",
    "waltz",
];

/// What stands beside them and still names no work: "Allegro ma non troppo",
/// "Main Title", "Prelude in E flat minor". Numbers and single letters do too.
const PART_WORDS: [&str; 44] = [
    "alla",
    "and",
    "assai",
    "brio",
    "cantabile",
    "closing",
    "con",
    "credits",
    "da",
    "di",
    "dur",
    "ed",
    "end",
    "espressivo",
    "flat",
    "fuoco",
    "grazioso",
    "in",
    "ma",
    "maestoso",
    "main",
    "major",
    "meno",
    "minor",
    "moll",
    "molto",
    "mosso",
    "moto",
    "no",
    "non",
    "nr",
    "opening",
    "part",
    "piu",
    "poco",
    "quasi",
    "sharp",
    "sostenuto",
    "spirito",
    "tempo",
    "the",
    "title",
    "titles",
    "troppo",
];

/// Titles many songs of one artist have.
const NO_TITLES: [&str; 5] = ["untitled", "intro", "outro", "interlude", "skit"];

/// Which version of a song a title speaks of: nothing for the plain one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Version {
    /// "live", "mix"; sorted, each once.
    kinds: Vec<&'static str>,
    /// Whose or where: "harbour" of "(Harbour Mix)".
    names: Vec<String>,
}

impl Version {
    pub fn of(title: &str) -> Self {
        let mut version = Self::default();
        for (text, is_note) in pieces(&title.to_lowercase()) {
            let folded = with_live_in_english(fold(text), is_note);
            if is_note && is_plain_note(&folded) {
                continue;
            }
            let kinds: Vec<_> = folded.split(' ').filter_map(version_word).collect();
            if is_note && !kinds.is_empty() {
                let names = folded.split(' ').filter(|word| {
                    version_word(word).is_none() && !SMALL_WORDS.contains(word) && !word.is_empty()
                });
                version.names.extend(names.map(str::to_owned));
            }
            version.kinds.extend(kinds);
        }
        version.kinds.sort_unstable();
        version.kinds.dedup();
        version
    }

    /// Whether the two can't be of one recording: one is live and the other
    /// isn't, or each is somebody else's mix.
    pub fn contradicts(&self, other: &Self) -> bool {
        let strangers = !self.names.is_empty()
            && !other.names.is_empty()
            && !self.names.iter().any(|name| other.names.contains(name));
        self.kinds != other.kinds || strangers
    }

    /// Whether it is a live take.
    pub fn is_live(&self) -> bool {
        self.kinds.contains(&"live")
    }

    /// Whether it says whose or where.
    pub fn is_named(&self) -> bool {
        !self.names.is_empty()
    }

    /// The words to search a named version by: "harbour mix".
    pub fn search_words(&self) -> Option<String> {
        (!self.names.is_empty()).then(|| self.names.join(" "))
    }
}

/// `folded` with "live" for what another language calls it.
fn with_live_in_english(folded: String, is_note: bool) -> String {
    let abroad = LIVE_ABROAD.iter().chain(&LIVE_UNSPACED);
    if !abroad.into_iter().any(|live| folded.contains(live)) {
        return folded;
    }
    let spaced = |text: &str| format!(" {text} ");
    let mut text = spaced(&folded);
    for live in LIVE_ABROAD {
        if text.contains(&spaced(live)) {
            text = text.replace(&spaced(live), " live ");
        }
    }
    if is_note {
        for live in LIVE_UNSPACED {
            if text.contains(live) {
                text = text.replace(live, " live ");
            }
        }
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whether an album's name says that it was recorded live: "Live at the Pier",
/// "Pier (Live)", "Unplugged", "Ao Vivo". Not "Live Through This" and "Where We
/// Live".
pub(super) fn is_live_album(album: &str) -> bool {
    let folded = with_live_in_english(fold(album), true);
    let words: Vec<_> = folded.split(' ').collect();
    if words.contains(&"unplugged") {
        return true;
    }
    if !words.contains(&"live") {
        return false;
    }
    if fold(album) != folded {
        // Another language's, which is no verb.
        return true;
    }
    let lower = album.to_lowercase();
    let in_a_note = (pieces(&lower).into_iter())
        .any(|(text, is_note)| is_note && fold(text).split(' ').any(|word| word == "live"));
    in_a_note
        || words.iter().enumerate().any(|(at, word)| {
            let (before, after) = (&words[..at], &words[at + 1..]);
            *word == "live"
                && match after {
                    [] => before.last().is_none_or(|it| !LIVE_IS_A_VERB.contains(it)),
                    ["at" | "from" | "in", _, ..]
                    | ["album" | "ep" | "recordings" | "session" | "sessions", ..] => true,
                    numbers => (numbers.iter()).all(|it| it.chars().all(char::is_numeric)),
                }
        })
}

/// Whether many works of one artist have a part of this title: "I. Allegro",
/// "Main Title", "Prelude in C minor". Only its album, length or recording id
/// tells which one it is.
pub(crate) fn names_a_part(title: &str) -> bool {
    let folded = fold(title);
    let words = || folded.split(' ');
    let is_cue = || {
        words().any(|word| matches!(word, "title" | "titles" | "credits"))
            && words().any(|word| matches!(word, "closing" | "end" | "main" | "opening"))
    };
    let is_number = |word: &str| {
        word.chars().count() == 1
            || word.chars().all(char::is_numeric)
            || word.chars().all(|c| "ivx".contains(c))
    };
    (words().any(|word| WORK_PARTS.contains(&word)) || is_cue())
        && words()
            .all(|word| WORK_PARTS.contains(&word) || PART_WORDS.contains(&word) || is_number(word))
}

/// Whether the album tells which recording this is, where no length does: a
/// part of a work, or a song of a concert.
pub(crate) fn is_told_by_album(title: &str, album: &str) -> bool {
    names_a_part(title) || is_live_album(album)
}

/// `word` as [`VERSION_WORDS`] has it, with the words for a mix as one.
fn version_word(word: &str) -> Option<&'static str> {
    let word = VERSION_WORDS.iter().find(|known| **known == word)?;
    Some(match *word {
        "remix" | "rmx" => "mix",
        "sessions" => "session",
        word => word,
    })
}

/// A note of the plain song: an "(Album Version)", or a remaster of it.
fn is_plain_note(folded: &str) -> bool {
    let is_remaster = || {
        let mut words = folded.split(' ');
        words.any(|word| word.starts_with("remaster"))
            && !(folded.split(' '))
                .filter_map(version_word)
                .any(|kind| !matches!(kind, "version" | "mix" | "edit"))
    };
    PLAIN_NOTES.contains(&folded) || is_remaster()
}

/// `title` cut into its own words and its notes (`true`): what is in brackets
/// after the start, and what follows the last " - ".
fn pieces(title: &str) -> Vec<(&str, bool)> {
    let mut pieces = Vec::new();
    let mut rest = title;
    while let Some(open) = rest.find(['(', '[']) {
        let close = if rest[open..].starts_with('(') {
            ')'
        } else {
            ']'
        };
        let Some(length) = rest[open..].find(close) else {
            break;
        };
        let is_note = open > 0 || !pieces.is_empty();
        pieces.push((&rest[..open], false));
        pieces.push((&rest[open + 1..open + length], is_note));
        rest = &rest[open + length + 1..];
    }
    match rest.rsplit_once(" - ") {
        Some((before, note)) => pieces.extend([(before, false), (note, true)]),
        None => pieces.push((rest, false)),
    }
    pieces.retain(|(text, _)| !text.trim().is_empty());
    pieces
}

/// Case, accents, punctuation and `&` folded away. A name of punctuation alone
/// ("()", "!!!") keeps it, or every such name would be the same one. So does the
/// sign of a key: a prelude in C# is not the one in C.
pub(super) fn fold(text: &str) -> String {
    let text = &*with_key_signs(text);
    let reduced = if text.is_ascii() {
        reduce(text)
    } else {
        reduce(&without_accents(text))
    };
    if reduced.is_empty() {
        casefold(text.trim())
    } else {
        reduced
    }
}

/// "C sharp" for "C#" and "C♯", "E flat" for "E♭": after a letter that is a note
/// and a word of its own. In "B#tch" the sign stands for a letter.
fn with_key_signs(text: &str) -> Cow<'_, str> {
    if !text.contains(['#', '♯', '♭']) {
        return Cow::Borrowed(text);
    }
    let mut written = String::with_capacity(text.len() + 8);
    // Whether the letter before is a note, and whether a word is running.
    let (mut is_note, mut in_word) = (false, false);
    for (at, letter) in text.char_indices() {
        let mut after = text[at + letter.len_utf8()..].chars();
        // "C#m" is a key too.
        let is_end =
            |next: Option<char>| next.is_none_or(|c| c.is_whitespace() || "()[],.;:/-".contains(c));
        let next = after.next();
        let is_sign = is_note && (is_end(next) || next == Some('m') && is_end(after.next()));
        match letter {
            '#' | '♯' if is_sign => written.push_str(" sharp "),
            '♭' if is_sign => written.push_str(" flat "),
            letter => written.push(letter),
        }
        is_note = !in_word && matches!(letter.to_ascii_lowercase(), 'a'..='h');
        in_word = letter.is_alphanumeric();
    }
    Cow::Owned(written)
}

pub(super) fn name(artist: &str, title: &str) -> Name {
    (fold(artist), fold(title))
}

/// The title past guests and notes of the plain song.
pub(super) fn plain_title(title: &str) -> String {
    let title = without_guests(title);
    let kept: Vec<_> = pieces(&title)
        .into_iter()
        .filter(|(text, is_note)| !(*is_note && is_plain_note(&fold(text))))
        .map(|(text, _)| text)
        .collect();
    kept.join(" ")
}

/// [`plain_title`] past accents, punctuation and spaces.
pub(super) fn loose_title(title: &str) -> String {
    squash(&plain_title(title))
}

/// The folded words of `title` itself, and its notes: "day night" and "harbour
/// mix".
pub(super) fn own_words(title: &str) -> (Vec<String>, Vec<String>) {
    let title = without_guests(title);
    let (mut own, mut notes) = (Vec::new(), Vec::new());
    for (text, is_note) in pieces(&title) {
        let folded = fold(text);
        if !is_note {
            own.extend(folded.split_whitespace().map(str::to_owned));
        } else if !is_plain_note(&folded) {
            notes.push(folded);
        }
    }
    (own, notes)
}

/// Folded and without spaces, for names written "XY 5a" and "Xy5a".
fn squash(text: &str) -> String {
    let mut folded = fold(text);
    folded.retain(|c| c != ' ');
    folded
}

/// Whether this title names no song: an artist has several of them.
pub(super) fn names_no_song(loose_title: &str) -> bool {
    NO_TITLES.contains(&loose_title)
}

/// The artists a credit names, each folded: the whole of it first, since "Salt
/// & Paper" can be one band.
pub(super) fn artists(credit: &str) -> Vec<String> {
    let key = |artist: &str| squash(artist.strip_prefix("the ").unwrap_or(artist));
    let lower = credit.to_lowercase();
    let mut artists = vec![key(&lower)];
    for artist in credited(&lower) {
        let artist = key(artist);
        if !artist.is_empty() && !artists.contains(&artist) {
            artists.push(artist);
        }
    }
    artists
}

/// The guests a title names, each as [`artists`] has them.
pub(super) fn guests(title: &str) -> Vec<String> {
    let lower = title.to_lowercase();
    let guests = ["feat. ", "ft. ", "featuring "]
        .iter()
        .find_map(|marker| lower.split_once(marker))
        // Not the end of a word: "Left. Right".
        .filter(|(title, _)| title.ends_with([' ', '(', '[']))
        .map(|(_, guests)| guests.split([')', ']']).next().unwrap_or(guests));
    guests.map(artists).unwrap_or_default()
}

/// The first artist of a credit, in lowercase.
pub(super) fn first_artist(credit: &str) -> String {
    let lower = credit.to_lowercase();
    credited(&lower).next().unwrap_or(&lower).to_owned()
}

fn credited(credit: &str) -> impl Iterator<Item = &str> {
    const BETWEEN: [&str; 12] = [
        " • ",
        " feat. ",
        " feat ",
        " featuring ",
        " ft. ",
        " ft ",
        " with ",
        " vs. ",
        " vs ",
        " x ",
        " & ",
        " + ",
    ];
    let mut credits = vec![credit];
    for between in BETWEEN {
        credits = credits.iter().flat_map(|c| c.split(between)).collect();
    }
    credits
        .into_iter()
        .flat_map(|credit| credit.split(['/', ',', ';']))
        .map(str::trim)
        .filter(|artist| !artist.is_empty())
}

/// `title` in lowercase without its guests: a "(feat. ...)" in brackets, or a
/// bare "feat. ..." up to the end. Whatever else is in brackets stays, since a
/// live take is another recording.
fn without_guests(title: &str) -> String {
    const BRACKETED: [(&str, char); 4] =
        [("(feat", ')'), ("(ft", ')'), ("[feat", ']'), ("[ft", ']')];
    const BARE: [&str; 3] = [" feat. ", " ft. ", " featuring "];
    let lower = title.to_lowercase();
    let bracketed = BRACKETED.iter().find_map(|&(open, close)| {
        // At the start it is the title itself.
        let from = lower.find(open).filter(|&at| at > 0)?;
        let to = from + lower[from..].find(close)? + close.len_utf8();
        Some(format!("{}{}", &lower[..from], &lower[to..]))
    });
    if let Some(title) = bracketed {
        return title;
    }
    let bare = BARE
        .iter()
        .filter_map(|marker| lower.find(marker))
        .filter(|&at| at > 0 && !lower[at..].contains(['(', '[']))
        .min();
    match bare {
        Some(at) => lower[..at].to_owned(),
        None => lower,
    }
}

/// `text` in lowercase with plain letters for accented ones, as Navidrome's own
/// search folds them. Other scripts stay as they are.
fn without_accents(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for letter in text.chars().flat_map(char::to_lowercase) {
        match letter {
            // An accent of its own, after its letter.
            '\u{300}'..='\u{36f}' => {}
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' | 'ǎ' | 'ạ' | 'ả' | 'ấ' | 'ầ'
            | 'ẩ' | 'ẫ' | 'ậ' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' => plain.push('a'),
            'æ' => plain.push_str("ae"),
            'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => plain.push('c'),
            'ď' | 'đ' | 'ð' => plain.push('d'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' | 'ẹ' | 'ẻ' | 'ẽ' | 'ế' | 'ề'
            | 'ể' | 'ễ' | 'ệ' => plain.push('e'),
            'ĝ' | 'ğ' | 'ġ' | 'ģ' => plain.push('g'),
            'ĥ' | 'ħ' => plain.push('h'),
            'ì' | 'í' | 'î' | 'ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ı' | 'ỉ' | 'ị' => {
                plain.push('i');
            }
            'ĵ' => plain.push('j'),
            'ķ' => plain.push('k'),
            'ĺ' | 'ļ' | 'ľ' | 'ŀ' | 'ł' => plain.push('l'),
            'ñ' | 'ń' | 'ņ' | 'ň' => plain.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ŏ' | 'ő' | 'ơ' | 'ọ' | 'ỏ' | 'ố' | 'ồ'
            | 'ổ' | 'ỗ' | 'ộ' | 'ớ' | 'ờ' | 'ở' | 'ỡ' | 'ợ' => plain.push('o'),
            'œ' => plain.push_str("oe"),
            'ŕ' | 'ŗ' | 'ř' => plain.push('r'),
            'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => plain.push('s'),
            'ß' => plain.push_str("ss"),
            'ţ' | 'ť' | 'ŧ' | 'ț' => plain.push('t'),
            'þ' => plain.push_str("th"),
            'ù' | 'ú' | 'û' | 'ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ư' | 'ụ' | 'ủ' | 'ứ'
            | 'ừ' | 'ử' | 'ữ' | 'ự' => plain.push('u'),
            'ŵ' => plain.push('w'),
            'ý' | 'ÿ' | 'ŷ' | 'ỳ' | 'ỵ' | 'ỷ' | 'ỹ' => plain.push('y'),
            'ź' | 'ż' | 'ž' => plain.push('z'),
            letter => plain.push(letter),
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_told_by_the_words_for_one() {
        let same = |a, b| !Version::of(a).contradicts(&Version::of(b));
        for (a, b) in [
            ("Tide", "Tide (Album Version)"),
            ("Tide", "Tide - 2009 Remaster"),
            ("Tide", "Tide (Remastered Version)"),
            ("Tide", "Tide (feat. Somebody)"),
            ("Tide (North Remix)", "Tide [North Mix]"),
            ("Tide - Live", "Tide (Live at the Pier)"),
            ("Live Tide", "The Live Tide"),
        ] {
            assert!(same(a, b) && same(b, a), "{a} / {b}");
        }
        for (a, b) in [
            ("Tide", "Tide (Live)"),
            ("Tide", "Tide - Acoustic"),
            ("Tide (Live)", "Tide (North Remix)"),
            ("Tide (South Remix)", "Tide (North Remix)"),
            ("Tide (Live at the Pier)", "Tide (Live at the Mill)"),
            ("Tide", "Tide (Live / Remastered)"),
        ] {
            assert!(!same(a, b) && !same(b, a), "{a} / {b}");
        }
    }

    #[test]
    fn loose_titles_look_past_spaces_guests_and_plain_notes() {
        for title in [
            "XY 5a",
            "Xy5a",
            "XY 5a (feat. B)",
            "XY 5a (Original Mix)",
            "XY 5a [2011 Remaster]",
        ] {
            assert_eq!(loose_title(title), "xy5a", "{title}");
        }
        assert_eq!(loose_title("XY 5a (Live)"), "xy5alive");
        assert_eq!(loose_title("(Aside)"), "aside");
        assert_eq!(loose_title("Unclosed (note"), "unclosednote");
    }

    #[test]
    fn folding_drops_case_accents_and_punctuation() {
        for text in ["Sít Þøkk & Straße!", "Si\u{301}t ÞØKK and strasse"] {
            assert_eq!(fold(text), "sit thokk and strasse");
        }
        assert_eq!(fold("砂原 Лес"), "砂原 лес");
        assert_eq!(fold("?!"), "?!");
    }

    #[test]
    fn a_credit_is_read_whole_and_artist_by_artist() {
        assert_eq!(artists("The Examples"), ["examples"]);
        assert_eq!(
            artists("A One & B Two feat. C/D, The E • F"),
            ["aoneandbtwofeatcdtheef", "aone", "btwo", "c", "d", "e", "f"]
        );
        assert_eq!(first_artist("A One & B Two"), "a one");
        assert_eq!(
            guests("Tide (feat. B Two & C) [Live]"),
            ["btwoandc", "btwo", "c"]
        );
        assert!(guests("Left. Right").is_empty());
    }

    /// A sign is a key's only where its word ends: elsewhere it stands for a
    /// letter.
    #[test]
    fn a_sign_within_a_word_is_no_key() {
        assert_eq!(fold("H#*k It"), fold("H**k It"));
        assert_eq!(fold("B#rn"), fold("B*rn"));
        for (with_sign, in_words) in [
            ("Etude in C#", "Etude in C sharp"),
            ("Waltz (C#)", "Waltz (C sharp)"),
            ("Prelude in F# minor", "Prelude in F sharp minor"),
            ("Nocturne in E\u{266d}, No. 2", "Nocturne in E flat, No. 2"),
        ] {
            assert_eq!(fold(with_sign), fold(in_words));
        }
        assert_ne!(fold("Prelude in C#m"), fold("Prelude in Cm"));
    }
}
