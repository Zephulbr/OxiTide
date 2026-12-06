//! Loose keys for matching a local name or title against a service's (V2-D44).
//!
//! Grouping (`group.rs`) keeps names that differ on purpose apart; matching does the
//! opposite, because a service spells the same artist or album its own way: accents,
//! punctuation, a leading "The", "&" for "and", a "(Remastered 2011)" after a title.
//! These keys only ever confirm a candidate the service already returned for a search;
//! they never group anything in the index.

use unicode_normalization::char::is_combining_mark;
use unicode_normalization::UnicodeNormalization;

/// Words after a dash or in brackets that name an edition, not the album.
const EDITION_WORDS: &[&str] = &[
    "remaster",
    "remastered",
    "deluxe",
    "edition",
    "version",
    "anniversary",
    "expanded",
    "bonus",
    "mono",
    "stereo",
    "reissue",
    "special",
];

/// A name as compared across services: lowercase, accents and punctuation dropped,
/// "&" read as "and", a leading "the" dropped, single spaces. `None`-like inputs (only
/// punctuation) give an empty key, which matches nothing.
pub fn match_key(name: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for character in name
        .nfd()
        .filter(|character| !is_combining_mark(*character))
    {
        if character == '&' || character == '+' {
            push_word(&mut words, &mut word);
            words.push("and".to_owned());
        } else if character.is_alphanumeric() {
            word.extend(character.to_lowercase());
        } else if character.is_whitespace() || matches!(character, '-' | '_' | '/' | ',') {
            push_word(&mut words, &mut word);
        }
        // Any other mark (an apostrophe, a period, brackets) is dropped inside a word:
        // "AC/DC" splits, "Guns N' Roses" keeps "n", "R.E.M." becomes "rem".
    }
    push_word(&mut words, &mut word);
    if words.len() > 1 && words[0] == "the" {
        words.remove(0);
    }
    words.join(" ")
}

fn push_word(words: &mut Vec<String>, word: &mut String) {
    if !word.is_empty() {
        words.push(std::mem::take(word));
    }
}

/// An album title as compared across services: [`match_key`] of the title without
/// trailing bracketed parts ("(Remastered)", "[Deluxe Edition]") and without a
/// " - 2011 Remaster" style suffix. A title that is nothing but brackets keeps them.
pub fn title_key(title: &str) -> String {
    let mut text = title.trim();
    loop {
        let trimmed = strip_trailing_group(text).unwrap_or(text).trim_end();
        let trimmed = strip_edition_suffix(trimmed).unwrap_or(trimmed).trim_end();
        if trimmed == text || trimmed.is_empty() {
            break;
        }
        text = trimmed;
    }
    match_key(text)
}

/// `text` without its last `(…)` or `[…]` group, when it ends with one that does not
/// start the text.
fn strip_trailing_group(text: &str) -> Option<&str> {
    let close = text.chars().last()?;
    let open = match close {
        ')' => '(',
        ']' => '[',
        _ => return None,
    };
    let start = text.rfind(open)?;
    (start > 0).then(|| &text[..start])
}

/// `text` without a " - …" suffix whose words name an edition.
fn strip_edition_suffix(text: &str) -> Option<&str> {
    let (head, tail) = text.rsplit_once(" - ")?;
    let tail = tail.to_lowercase();
    let names_edition = tail
        .split(|character: char| !character.is_alphanumeric())
        .any(|word| EDITION_WORDS.contains(&word));
    (names_edition && !head.trim().is_empty()).then_some(head)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_match_across_spellings() {
        assert_eq!(match_key("Blue Öyster Cult"), match_key("blue oyster cult"));
        assert_eq!(match_key("The Beatles"), match_key("Beatles"));
        assert_eq!(match_key("Simon & Garfunkel"), "simon and garfunkel");
        assert_eq!(match_key("Guns N' Roses"), "guns n roses");
        assert_eq!(match_key("R.E.M."), "rem");
        assert_eq!(match_key("AC/DC"), "ac dc");
        assert_eq!(match_key("  Motörhead "), "motorhead");
        assert_eq!(
            match_key("The The"),
            "the",
            "a name that is only 'the' keeps it"
        );
        assert_eq!(match_key("!!!"), "");
        assert_ne!(match_key("Kansas"), match_key("Kansas City"));
    }

    #[test]
    fn titles_drop_their_edition() {
        assert_eq!(title_key("Rumours (Remastered 2004)"), "rumours");
        assert_eq!(title_key("Rumours [Deluxe Edition] (Live)"), "rumours");
        assert_eq!(
            title_key("Hotel California - 2013 Remaster"),
            "hotel california"
        );
        assert_eq!(
            title_key("Live - In Concert"),
            "live in concert",
            "a dash suffix that names no edition stays"
        );
        assert_eq!(
            title_key("(What's the Story) Morning Glory?"),
            "whats the story morning glory"
        );
        assert_eq!(
            title_key("(I)"),
            "i",
            "a title that is only brackets keeps them"
        );
        assert_eq!(title_key("4"), "4");
    }
}
