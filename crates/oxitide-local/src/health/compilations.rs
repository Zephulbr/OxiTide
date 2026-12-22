//! Albums that look like compilations and are not marked as one: a hint, not an issue
//! ([`IssueKind::is_hint`]), since only the title says so. The year of a compilation is the
//! year it came out, not its songs', so the decade mixes leave marked ones out.

use super::analyze::{build_fix, make, Group};
use super::load::File;
use super::names::loose;
use super::{FixChange, FixKind, Issue, IssueKind, Set};
use crate::tags::normalize_name;

/// A title says "compilation" with one of these, as whole words of its loose key (no
/// accents, no punctuation, lower case).
const PHRASES: [&str; 22] = [
    "greatest hits",
    "best of",
    "very best",
    "smash hits",
    "the hits",
    "anthology",
    "the essential",
    "the definitive collection",
    "lo mejor de",
    "grandes exitos",
    "o melhor de",
    "grandes sucessos",
    "il meglio di",
    "grandi successi",
    "le meilleur de",
    "plus grands succes",
    "das beste",
    "großten hits",
    "groessten hits",
    "najwieksze przeboje",
    "лучшие песни",
    "лучшее",
];
/// The same in languages that put no spaces between words.
const INSIDE: [&str; 3] = ["ベスト", "精选", "精選"];

/// Fewer tracks than this is a single or an EP whose title only sounds like one (`Best of You`).
const MIN_TRACKS: u32 = 5;

/// Whether an album title reads like a compilation's.
pub(super) fn reads_like_one(title: &str) -> bool {
    // The key drops a leading "The", which some of the phrases start with.
    let the = if normalize_name(title).starts_with("the ") {
        " the"
    } else {
        ""
    };
    let key = format!("{the} {} ", loose(title));
    PHRASES
        .iter()
        .any(|phrase| key.contains(&format!(" {phrase} ")))
        || INSIDE.iter().any(|word| title.contains(word))
}

/// The hint for one album: the files of it that are not marked, and the change that marks them.
pub(super) fn check(group: &Group<'_>, issues: &mut Vec<Issue>) {
    // The files say how long the album is even when only a few of its tracks are here.
    let longest = group
        .files
        .iter()
        .flat_map(|file| [file.track_total, file.track_number])
        .flatten()
        .max()
        .unwrap_or(0);
    let tracks = u32::try_from(group.files.len()).unwrap_or(u32::MAX);
    if tracks.max(longest) < MIN_TRACKS || !reads_like_one(&group.label) {
        return;
    }
    let unmarked: Vec<&File> = group
        .files
        .iter()
        .copied()
        .filter(|file| !file.compilation)
        .collect();
    let fix = build_fix(
        FixKind::MarkCompilation,
        None,
        unmarked.iter().map(|file| {
            (
                *file,
                FixChange {
                    compilation: Some(Set::Set(true)),
                    ..FixChange::default()
                },
            )
        }),
    );
    // With nothing to write (all marked, or none can be edited) there is nothing to hint at.
    if fix.is_some() {
        issues.push(make(
            IssueKind::MaybeCompilation,
            group,
            &unmarked,
            Vec::new(),
            fix,
        ));
    }
}
