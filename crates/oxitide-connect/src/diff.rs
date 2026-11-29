//! The queue mirror's diff (spec §5.3, TC-D1): what to write to the cloud
//! queue so it holds the engine's TIDAL items in the engine's order.
//!
//! Pure: items are compared by [`Key`], the TIDAL track id and its
//! occurrence (the n-th time that track appears), so a queue with the same
//! track twice still diffs item by item. The plan keeps the longest run of
//! items already in order, moves the others after their new predecessor,
//! inserts the new ones in pages of at most [`PAGE`], and removes what the
//! engine no longer has **last**, so the cloud queue never goes empty in
//! between and the device's current item survives until the end of the plan.
//! Operations name items by key; the mirror looks up their cloud ids when it
//! sends them, since an insert's ids are known only once it is answered.

use std::collections::{HashMap, HashSet};

/// A TIDAL item: its track id and occurrence.
pub(crate) type Key = (u64, u32);

/// The most items one insert carries (the queue API's limit).
pub(crate) const PAGE: usize = oxitide_tidal::connect_queue::MAX_ITEMS_PER_REQUEST;

/// Where an insert goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// After this item (`PUT items` with `mode: append` and its `item_id`).
    After(Key),
    /// Before this item (`mode: prepend` with its `item_id`).
    Before(Key),
    /// At the end of the queue (`mode: append`, no `item_id`).
    End,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DiffOp {
    /// `PATCH items {after, ids}`: `keys` in this order, right after
    /// `after` (`None`: at the front).
    Move { keys: Vec<Key>, after: Option<Key> },
    /// `PUT items`: at most [`PAGE`] new items, in this order.
    Insert { keys: Vec<Key>, place: Place },
    /// `DELETE items/{uid}`.
    Remove { key: Key },
}

/// Keys for a list of track ids: each id with the number of times it came
/// before.
pub(crate) fn keys(tracks: impl IntoIterator<Item = u64>) -> Vec<Key> {
    let mut seen: HashMap<u64, u32> = HashMap::new();
    tracks
        .into_iter()
        .map(|track| {
            let n = seen.entry(track).or_insert(0);
            let key = (track, *n);
            *n += 1;
            key
        })
        .collect()
}

/// The operations that turn `cloud` into `target`. Both lists hold
/// distinct keys.
pub(crate) fn diff(cloud: &[Key], target: &[Key]) -> Vec<DiffOp> {
    let in_target: HashMap<Key, usize> = target.iter().enumerate().map(|(i, k)| (*k, i)).collect();
    let in_cloud: HashSet<Key> = cloud.iter().copied().collect();

    // The common items in cloud order, as target positions; the longest
    // increasing run of them stays where it is.
    let common: Vec<Key> = cloud
        .iter()
        .copied()
        .filter(|k| in_target.contains_key(k))
        .collect();
    let positions: Vec<usize> = common.iter().map(|k| in_target[k]).collect();
    let kept: HashSet<Key> = longest_increasing(&positions)
        .into_iter()
        .map(|i| common[i])
        .collect();

    let mut ops = Vec::new();

    // Moves, in target order: each run of out-of-place items goes after the
    // common item before it. A kept item ends a run; new items do not (they
    // are inserted between the moved ones afterwards).
    let mut last_common: Option<Key> = None;
    let mut run: Option<(Vec<Key>, Option<Key>)> = None;
    for key in target {
        if !in_cloud.contains(key) {
            continue;
        }
        if kept.contains(key) {
            if let Some((keys, after)) = run.take() {
                ops.push(DiffOp::Move { keys, after });
            }
        } else {
            match run.as_mut() {
                Some((keys, _)) => keys.push(*key),
                None => run = Some((vec![*key], last_common)),
            }
        }
        last_common = Some(*key);
    }
    if let Some((keys, after)) = run.take() {
        ops.push(DiffOp::Move { keys, after });
    }

    // Inserts: each run of new items after the item before it (or, at the
    // front, before the first common item), in pages.
    let mut i = 0;
    while i < target.len() {
        if in_cloud.contains(&target[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < target.len() && !in_cloud.contains(&target[i]) {
            i += 1;
        }
        let new = &target[start..i];
        let mut place = match start {
            0 => target[i..]
                .iter()
                .find(|k| in_cloud.contains(k))
                .map_or(Place::End, |k| Place::Before(*k)),
            _ => Place::After(target[start - 1]),
        };
        for page in new.chunks(PAGE) {
            ops.push(DiffOp::Insert {
                keys: page.to_vec(),
                place: place.clone(),
            });
            place = Place::After(*page.last().expect("chunks are not empty"));
        }
    }

    // Removals last.
    for key in cloud {
        if !in_target.contains_key(key) {
            ops.push(DiffOp::Remove { key: *key });
        }
    }
    ops
}

/// Indexes into `seq` of one longest strictly increasing subsequence.
fn longest_increasing(seq: &[usize]) -> Vec<usize> {
    // `tails[l]`: the index of the smallest tail of an increasing run of
    // length l + 1; `back[i]`: the index before i in its run.
    let mut tails: Vec<usize> = Vec::new();
    let mut back: Vec<Option<usize>> = vec![None; seq.len()];
    for (i, value) in seq.iter().enumerate() {
        let at = tails.partition_point(|&t| seq[t] < *value);
        back[i] = at.checked_sub(1).map(|p| tails[p]);
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut out = Vec::with_capacity(tails.len());
    let mut next = tails.last().copied();
    while let Some(i) = next {
        out.push(i);
        next = back[i];
    }
    out.reverse();
    out
}

/// Applies `op` to a list of keys as the queue API would (the mirror's copy
/// does the same with cloud ids). False when an anchor is missing.
pub(crate) fn apply(list: &mut Vec<Key>, op: &DiffOp) -> bool {
    match op {
        DiffOp::Move { keys, after } => {
            list.retain(|k| !keys.contains(k));
            let at = match after {
                None => 0,
                Some(after) => match list.iter().position(|k| k == after) {
                    Some(p) => p + 1,
                    None => return false,
                },
            };
            list.splice(at..at, keys.iter().copied());
        }
        DiffOp::Insert { keys, place } => {
            let at = match place {
                Place::End => list.len(),
                Place::After(k) => match list.iter().position(|x| x == k) {
                    Some(p) => p + 1,
                    None => return false,
                },
                Place::Before(k) => match list.iter().position(|x| x == k) {
                    Some(p) => p,
                    None => return false,
                },
            };
            list.splice(at..at, keys.iter().copied());
        }
        DiffOp::Remove { key } => {
            let before = list.len();
            list.retain(|k| k != key);
            if list.len() == before {
                return false;
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(cloud: &[u64], target: &[u64]) -> (Vec<DiffOp>, Vec<Key>) {
        let cloud = keys(cloud.iter().copied());
        let target = keys(target.iter().copied());
        let ops = diff(&cloud, &target);
        let mut list = cloud.clone();
        for op in &ops {
            assert!(apply(&mut list, op), "{op:?} on {list:?}");
        }
        assert_eq!(list, target, "ops {ops:?}");
        (ops, list)
    }

    #[test]
    fn keys_count_occurrences() {
        assert_eq!(keys([5, 6, 5, 5]), vec![(5, 0), (6, 0), (5, 1), (5, 2)]);
    }

    #[test]
    fn no_change_is_no_operation() {
        assert!(run(&[1, 2, 3], &[1, 2, 3]).0.is_empty());
        assert!(run(&[], &[]).0.is_empty());
    }

    #[test]
    fn an_append_goes_after_the_last_item() {
        let (ops, _) = run(&[1, 2], &[1, 2, 3, 4]);
        assert_eq!(
            ops,
            vec![DiffOp::Insert {
                keys: vec![(3, 0), (4, 0)],
                place: Place::After((2, 0))
            }]
        );
    }

    #[test]
    fn play_next_inserts_after_the_current_item() {
        let (ops, _) = run(&[1, 2, 3], &[1, 9, 2, 3]);
        assert_eq!(
            ops,
            vec![DiffOp::Insert {
                keys: vec![(9, 0)],
                place: Place::After((1, 0))
            }]
        );
    }

    #[test]
    fn an_insert_at_the_front_goes_before_the_first_item() {
        let (ops, _) = run(&[1, 2], &[7, 8, 1, 2]);
        assert_eq!(
            ops,
            vec![DiffOp::Insert {
                keys: vec![(7, 0), (8, 0)],
                place: Place::Before((1, 0))
            }]
        );
    }

    #[test]
    fn a_removal_is_one_delete() {
        let (ops, _) = run(&[1, 2, 3], &[1, 3]);
        assert_eq!(ops, vec![DiffOp::Remove { key: (2, 0) }]);
    }

    #[test]
    fn a_reorder_is_one_move() {
        let (ops, _) = run(&[1, 2, 3, 4], &[1, 4, 2, 3]);
        assert_eq!(
            ops,
            vec![DiffOp::Move {
                keys: vec![(4, 0)],
                after: Some((1, 0))
            }]
        );
        let (ops, _) = run(&[1, 2, 3, 4], &[4, 1, 2, 3]);
        assert_eq!(
            ops,
            vec![DiffOp::Move {
                keys: vec![(4, 0)],
                after: None
            }]
        );
    }

    #[test]
    fn a_moved_run_is_one_move() {
        let (ops, _) = run(&[1, 2, 3, 4, 5], &[1, 4, 5, 2, 3]);
        assert_eq!(ops.len(), 1, "{ops:?}");
    }

    #[test]
    fn duplicates_diff_item_by_item() {
        let (ops, _) = run(&[5, 6, 5], &[5, 6, 5, 5]);
        assert_eq!(
            ops,
            vec![DiffOp::Insert {
                keys: vec![(5, 2)],
                place: Place::After((5, 1))
            }]
        );
        run(&[5, 5, 6], &[6, 5]);
    }

    #[test]
    fn a_replaced_queue_inserts_before_it_removes() {
        let (ops, _) = run(&[1, 2], &[3, 4]);
        assert!(matches!(
            ops[0],
            DiffOp::Insert {
                place: Place::End,
                ..
            }
        ));
        assert!(matches!(ops[1], DiffOp::Remove { .. }));
        assert!(matches!(ops[2], DiffOp::Remove { .. }));
    }

    #[test]
    fn long_inserts_are_paged_and_chained() {
        let target: Vec<u64> = (1..=250).collect();
        let (ops, _) = run(&[1], &target);
        assert_eq!(ops.len(), 3);
        let DiffOp::Insert { keys, place } = &ops[1] else {
            panic!("{ops:?}")
        };
        assert_eq!(keys.len(), 100);
        assert_eq!(*place, Place::After((101, 0)));
        let DiffOp::Insert { keys, .. } = &ops[2] else {
            panic!()
        };
        assert_eq!(keys.len(), 49);
    }

    #[test]
    fn shuffle_on_and_off_round_trips() {
        let original: Vec<u64> = (1..=20).collect();
        let shuffled = [
            3, 17, 1, 9, 20, 5, 12, 2, 8, 19, 4, 11, 7, 16, 6, 14, 10, 18, 13, 15,
        ];
        run(&original, &shuffled);
        run(&shuffled, &original);
    }

    /// A small deterministic generator (no dependency for one test).
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self, below: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((self.0 >> 33) as usize) % below.max(1)
        }
    }

    #[test]
    fn random_lists_always_reach_the_target() {
        let mut rng = Lcg(0x0817_1de0);
        for _ in 0..2_000 {
            let cloud: Vec<u64> = (0..rng.next(30)).map(|_| rng.next(12) as u64).collect();
            let target: Vec<u64> = (0..rng.next(30)).map(|_| rng.next(12) as u64).collect();
            run(&cloud, &target);
        }
    }

    #[test]
    fn the_longest_increasing_run_is_found() {
        let seq = [3, 1, 4, 1, 5, 9, 2, 6];
        let picked: Vec<usize> = longest_increasing(&seq)
            .into_iter()
            .map(|i| seq[i])
            .collect();
        assert_eq!(picked.len(), 4);
        assert!(picked.windows(2).all(|w| w[0] < w[1]));
        assert!(longest_increasing(&[]).is_empty());
    }
}
