//! Applying the merges to a text.

use super::vocabulary::Vocabulary;
use std::{cmp::Reverse, collections::BinaryHeap};

/// Marks a position that was merged into its left neighbour.
const DEAD: u32 = u32::MAX;
/// Marks "no neighbour".
const NONE: usize = usize::MAX;

/// The ids of `bytes` after all merges.
///
/// The merges are applied in their order, and one merge is applied to all its places from
/// left to right, without overlap: with the merge `(a, a)`, the run `aaa` becomes
/// `(aa) a`. That is exactly what the training did to its text.
///
/// The positions are kept in a doubly linked list and the next merge to apply in a heap
/// ordered by (merge number, position), so a text of `n` bytes takes `O(n log n)` however
/// many merges there are, and one long word is as cheap as many short ones.
pub(crate) fn encode_bytes(vocabulary: &Vocabulary, bytes: &[u8]) -> Vec<u32> {
    let mut ids: Vec<u32> = bytes.iter().map(|&byte| u32::from(byte)).collect();
    crate::work::add(bytes.len());
    if ids.len() < 2 || vocabulary.has_no_merges() {
        return ids;
    }
    let length = ids.len();
    let mut previous: Vec<usize> = (0..length).map(|index| index.wrapping_sub(1)).collect();
    let mut next: Vec<usize> = (1..=length).collect();
    next[length - 1] = NONE;

    let mut queue: BinaryHeap<Reverse<(u32, usize)>> = ids
        .windows(2)
        .enumerate()
        .filter_map(|(position, pair)| {
            Some(Reverse((vocabulary.merged(pair[0], pair[1])?, position)))
        })
        .collect();

    while let Some(Reverse((merged, position))) = queue.pop() {
        crate::work::add(1);
        let right = next[position];
        // An entry is stale when its position was merged away or its pair changed.
        if ids[position] == DEAD
            || right == NONE
            || vocabulary.merged(ids[position], ids[right]) != Some(merged)
        {
            continue;
        }
        ids[position] = merged;
        ids[right] = DEAD;
        let after = next[right];
        next[position] = after;
        if after != NONE {
            previous[after] = position;
            if let Some(found) = vocabulary.merged(merged, ids[after]) {
                queue.push(Reverse((found, position)));
            }
        }
        let before = previous[position];
        if before != NONE
            && let Some(found) = vocabulary.merged(ids[before], merged)
        {
            queue.push(Reverse((found, before)));
        }
    }
    ids.retain(|&id| id != DEAD);
    ids
}
