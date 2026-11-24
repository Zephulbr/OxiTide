//! Track numbers: missing ones, duplicates on a disc, and *Number in order*.
//!
//! The order is disc, then the number a file has, then its file name (digits read as
//! numbers, so `2 - b` comes before `10 - a`), then its path. A file with no disc number
//! is on disc 1.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::analyze::{build_fix, make, Group};
use super::load::File;
use super::{FixChange, FixKind, Issue, IssueKind, Set};

/// The largest track number a file can hold (MP4 stores it in 16 bits).
const MAX_NUMBER: u32 = 65_535;

pub(super) fn check(group: &Group<'_>, issues: &mut Vec<Issue>) {
    let mut discs: BTreeMap<u32, Vec<&File>> = BTreeMap::new();
    for file in &group.files {
        discs.entry(file.disc()).or_default().push(file);
    }

    let missing: Vec<&File> = group
        .files
        .iter()
        .copied()
        .filter(|file| file.track_number.is_none())
        .collect();

    // Files that share a number with another file of their disc, and those discs.
    let mut duplicates: Vec<&File> = Vec::new();
    let mut duplicate_discs: BTreeSet<u32> = BTreeSet::new();
    for (disc, files) in &discs {
        let mut counts: HashMap<u32, usize> = HashMap::new();
        for number in files.iter().filter_map(|file| file.track_number) {
            *counts.entry(number).or_default() += 1;
        }
        for file in files {
            if file
                .track_number
                .is_some_and(|number| counts.get(&number).copied().unwrap_or(0) > 1)
            {
                duplicates.push(file);
                duplicate_discs.insert(*disc);
            }
        }
    }

    if !missing.is_empty() {
        // A disc that also has duplicates is numbered whole; otherwise the files with
        // no number get the numbers after the last one, and no number that is there
        // moves (a disc with a gap in it keeps its gap).
        let wanted: BTreeSet<u32> = missing.iter().map(|file| file.disc()).collect();
        let mut plan: Vec<(&File, u32)> = Vec::new();
        for disc in &wanted {
            let files = &discs[disc];
            plan.extend(if duplicate_discs.contains(disc) {
                renumber(files)
            } else {
                append(files)
            });
        }
        issues.push(make(
            IssueKind::MissingTrackNumber,
            group,
            &missing,
            Vec::new(),
            numbering_fix(plan),
        ));
    }
    if !duplicates.is_empty() {
        let mut plan: Vec<(&File, u32)> = Vec::new();
        for disc in &duplicate_discs {
            plan.extend(renumber(&discs[disc]));
        }
        issues.push(make(
            IssueKind::DuplicateTrackNumber,
            group,
            &duplicates,
            Vec::new(),
            numbering_fix(plan),
        ));
    }
}

/// The fix for a plan, unless one of its numbers is one the editor would refuse: above
/// the format's limit, or above the file's own track total (a number never passes its
/// total). Then the album is fixed in the editor, where the totals can be looked at.
fn numbering_fix(plan: Vec<(&File, u32)>) -> Option<super::Fix> {
    if plan.iter().any(|(file, number)| {
        *number > MAX_NUMBER || file.track_total.is_some_and(|total| *number > total)
    }) {
        return None;
    }
    build_fix(
        FixKind::NumberInOrder,
        None,
        plan.into_iter().map(|(file, number)| {
            (
                file,
                FixChange {
                    track_number: Some(Set::Set(number)),
                    ..FixChange::default()
                },
            )
        }),
    )
}

/// Every file of a disc numbered 1.. in order; only the files whose number changes.
fn renumber<'a>(files: &[&'a File]) -> Vec<(&'a File, u32)> {
    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| {
        a.track_number
            .is_none()
            .cmp(&b.track_number.is_none())
            .then(a.track_number.cmp(&b.track_number))
            .then_with(|| natural(a.file_name(), b.file_name()))
            .then_with(|| a.path.cmp(&b.path))
    });
    sorted
        .into_iter()
        .zip(1_u32..)
        .filter(|(file, number)| file.track_number != Some(*number))
        .collect()
}

/// The files with no number, in file-name order, numbered after the highest number of
/// the disc.
fn append<'a>(files: &[&'a File]) -> Vec<(&'a File, u32)> {
    let last = files
        .iter()
        .filter_map(|file| file.track_number)
        .max()
        .unwrap_or(0);
    let mut unnumbered: Vec<&File> = files
        .iter()
        .copied()
        .filter(|file| file.track_number.is_none())
        .collect();
    unnumbered
        .sort_by(|a, b| natural(a.file_name(), b.file_name()).then_with(|| a.path.cmp(&b.path)));
    unnumbered
        .into_iter()
        .zip(last.saturating_add(1)..)
        .collect()
}

/// File names in the order a person reads them: case is ignored and a run of digits
/// counts as one number.
pub(super) fn natural(a: &str, b: &str) -> Ordering {
    let mut a = a.chars().peekable();
    let mut b = b.chars().peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let left = digits(&mut a);
                let right = digits(&mut b);
                let left = left.trim_start_matches('0');
                let right = right.trim_start_matches('0');
                let order = left.len().cmp(&right.len()).then_with(|| left.cmp(right));
                if order != Ordering::Equal {
                    return order;
                }
            }
            (Some(x), Some(y)) => {
                let order = x.to_lowercase().cmp(y.to_lowercase());
                if order != Ordering::Equal {
                    return order;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn digits(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> String {
    let mut run = String::new();
    while let Some(c) = chars.peek().copied().filter(char::is_ascii_digit) {
        run.push(c);
        chars.next();
    }
    run
}
