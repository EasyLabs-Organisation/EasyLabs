//! Which name may be meant by one that is not known.

/// The number of edits that turn `left` into `right`: a letter more, a letter less, another
/// letter, or two neighbours that changed places, as they do in hurried typing.
fn distance(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut before: Vec<usize> = Vec::new();
    let mut previous: Vec<usize> = (0..=right.len()).collect();
    for (row, a) in left.iter().enumerate() {
        let mut current = vec![row + 1];
        for (column, b) in right.iter().enumerate() {
            let replace = previous[column] + usize::from(a != b);
            let insert = current[column] + 1;
            let delete = previous[column + 1] + 1;
            let mut edits = replace.min(insert).min(delete);
            if row > 0 && column > 0 && left[row - 1] == *b && right[column - 1] == *a {
                edits = edits.min(before[column - 1] + 1);
            }
            current.push(edits);
        }
        before = std::mem::replace(&mut previous, current);
    }
    previous[right.len()]
}

/// The candidate closest to `name`, if one is close enough to be a likely misspelling: at
/// most one edit for short names, a third of the length for longer ones. A name of one letter
/// resembles nothing. Of equally close candidates the first counts.
pub fn closest_name<'a>(
    name: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let length = name.chars().count();
    if length < 2 {
        return None;
    }
    let allowed = (length / 3).max(1);
    candidates
        .into_iter()
        .filter(|candidate| *candidate != name)
        .map(|candidate| (distance(name, candidate), candidate))
        .filter(|(edits, _)| *edits <= allowed)
        .min_by_key(|(edits, _)| *edits)
        .map(|(_, candidate)| candidate)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_names_are_found_and_far_ones_are_not() {
        assert_eq!(distance("scal", "scale"), 1);
        assert_eq!(distance("velocty", "velocity"), 1);
        assert_eq!(distance("maen", "mean"), 1);
        assert_eq!(distance("abc", "cab"), 2);
        assert_eq!(distance("", "ab"), 2);
        let closest =
            |name, candidates: &[&'static str]| closest_name(name, candidates.iter().copied());
        assert_eq!(closest("scal", &["sqrt", "scale", "sum"]), Some("scale"));
        assert_eq!(closest("fm", &["fn", "for"]), Some("fn"));
        assert_eq!(closest("maen", &["max", "mean", "min"]), Some("mean"));
        assert_eq!(closest("banana", &["scale", "sum"]), None);
        assert_eq!(closest("grad", &["grad"]), None);
        assert_eq!(closest("y", &["x"]), None);
    }
}
