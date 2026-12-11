//! Editions: `Director's Cut`, `Extended`, `IMAX`, `Special Edition`.

use crate::parser::name::Word;

/// What a named version of a film is called.
const NOUNS: &[&str] = &["cut", "edition", "version"];

/// Said of the film's length, its rating, its picture or who cut it. Names drop the noun after
/// these.
const WITHOUT_NOUN: &[&str] = &[
    "2in1",
    "3in1",
    "4in1",
    "collectors",
    "despecialized",
    "directors",
    "extended",
    "fanedit",
    "imax",
    "recut",
    "remastered",
    "restored",
    "theatrical",
    "ultimate",
    "uncensored",
    "uncut",
    "unrated",
];

/// Ordinary title words that a noun turns into an edition.
const WITH_NOUN: &[&str] = &[
    "assembly",
    "diamond",
    "final",
    "hunter",
    "imperial",
    "rekall",
    "rogue",
    "signature",
    "special",
];

fn plain(word: &Word<'_>) -> String {
    (word.text.chars())
        .filter(|c| !matches!(c, '\'' | '’'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// `45th` or a bare `100`. One digit or four are never an anniversary.
fn is_anniversary_number(word: &str) -> bool {
    let digits = word.strip_suffix("th").unwrap_or(word);
    matches!(digits.len(), 2 | 3) && digits.bytes().all(|b| b.is_ascii_digit())
}

/// How many words name one edition at the start of `words`, a noun after it not counted unless
/// the edition needs it.
fn named(words: &[Word<'_>]) -> usize {
    let Some(first) = words.first().map(plain) else {
        return 0;
    };
    let next = words.get(1).map(plain).unwrap_or_default();
    if WITHOUT_NOUN.contains(&first.as_str()) {
        return 1;
    }
    let two = match next.as_str() {
        "anniversary" => is_anniversary_number(&first),
        "edit" => first == "fan",
        "matte" => first == "open",
        noun => NOUNS.contains(&noun) && WITH_NOUN.contains(&first.as_str()),
    };
    if two { 2 } else { 0 }
}

/// How many words starting at `words[0]` form an edition; 0 when none does. Editions that
/// follow each other are one: `Extended Theatrical Cut IMAX`.
pub(crate) fn run_len(words: &[Word<'_>]) -> usize {
    let mut len = 0;
    loop {
        let rest = &words[len..];
        let noun = || (rest.first()).is_some_and(|word| NOUNS.contains(&plain(word).as_str()));
        let step = match named(rest) {
            0 if len > 0 && noun() => 1,
            step => step,
        };
        if step == 0 {
            return len;
        }
        len += step;
    }
}

/// The first edition among `words`, the ones after the title, as written with separators turned
/// into spaces.
pub(crate) fn find(name: &str, words: &[Word<'_>]) -> Option<String> {
    (0..words.len()).find_map(|at| {
        let len = run_len(&words[at..]);
        let last = words[at..].get(len.checked_sub(1)?)?;
        Some(name[words[at].start..last.end].replace(['.', '_'], " "))
    })
}
