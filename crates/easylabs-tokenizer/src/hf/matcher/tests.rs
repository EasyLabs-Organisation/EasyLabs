//! The matcher against the cases of the library and against the direct reading of its rule.

use super::*;

fn token(content: &str, lstrip: bool, rstrip: bool, special: bool) -> HfAddedToken {
    HfAddedToken {
        id: 0,
        content: content.to_owned(),
        single_word: false,
        lstrip,
        rstrip,
        normalized: false,
        special,
    }
}

fn cut(tokens: &[HfAddedToken], text: &str, skip_special: bool) -> Vec<(Option<usize>, String)> {
    let matcher = Matcher::new(
        tokens
            .iter()
            .enumerate()
            .map(|(i, t)| (t.content.as_str(), i)),
    )
    .unwrap();
    matcher
        .split(text, tokens, |t| skip_special && t.special)
        .into_iter()
        .map(|(index, start, end)| (index, text[start..end].to_owned()))
        .collect()
}

#[test]
fn the_leftmost_then_the_longest_match_wins() {
    let tokens = [
        token("ab", false, false, true),
        token("abc", false, false, true),
        token("bcd", false, false, true),
    ];
    assert_eq!(
        cut(&tokens, "xabcd", false),
        [
            (None, "x".to_owned()),
            (Some(1), "abc".to_owned()),
            (None, "d".to_owned())
        ]
    );
}

#[test]
fn a_skipped_match_still_takes_its_place() {
    let tokens = [
        token("<a>", false, false, true),
        token("a", false, false, false),
    ];
    assert_eq!(
        cut(&tokens, "<a>a", true),
        [(None, "<a>".to_owned()), (Some(1), "a".to_owned())]
    );
}

#[test]
fn strip_flags_take_the_white_space_around() {
    let tokens = [token("<m>", true, true, true)];
    assert_eq!(
        cut(&tokens, "a \t<m>\n b", false),
        [
            (None, "a".to_owned()),
            (Some(0), " \t<m>\n ".to_owned()),
            (None, "b".to_owned())
        ]
    );
    assert!(Matcher::new([("x", 0), ("x", 1)]).is_err());
    assert!(Matcher::new([("", 0)]).is_err());
}

/// The rule read directly, as `find_matches` of the library states it: at each place from
/// the left, the longest token that starts there; the search goes on after its end, and
/// after the white space it took on its right.
fn direct(
    tokens: &[HfAddedToken],
    text: &str,
    skip_special: bool,
) -> Vec<(Option<usize>, usize, usize)> {
    let bytes = text.as_bytes();
    let mut pieces = Vec::new();
    let (mut search, mut done) = (0, 0);
    while search < bytes.len() {
        let best = tokens
            .iter()
            .enumerate()
            .filter(|(_, token)| bytes[search..].starts_with(token.content.as_bytes()))
            .max_by_key(|(_, token)| token.content.len());
        let Some((index, token)) = best else {
            search += 1;
            continue;
        };
        let (mut start, mut stop) = (search, search + token.content.len());
        search = stop;
        if skip_special && token.special {
            continue;
        }
        if token.lstrip {
            start = text[..start].trim_end_matches(is_space).len().max(done);
        }
        if token.rstrip {
            stop += text[stop..].len() - text[stop..].trim_start_matches(is_space).len();
            search = stop;
        }
        if done < start {
            pieces.push((None, done, start));
        }
        pieces.push((Some(index), start, stop));
        done = stop;
    }
    if done < text.len() {
        pieces.push((None, done, text.len()));
    }
    pieces
}

#[test]
fn the_automaton_agrees_with_the_rule_read_directly() {
    // Small alphabets make overlaps, prefixes, suffixes and white space frequent.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let alphabet = ['a', 'b', ' ', '\n', 'é', '<', '>'];
    for round in 0..400 {
        let mut tokens: Vec<HfAddedToken> = Vec::new();
        for _ in 0..1 + next(5) {
            let content: String = (0..1 + next(4))
                .map(|_| alphabet[next(alphabet.len())])
                .collect();
            if tokens.iter().any(|token| token.content == content) {
                continue;
            }
            tokens.push(token(&content, next(3) == 0, next(3) == 0, next(2) == 0));
        }
        let text: String = (0..next(40))
            .map(|_| alphabet[next(alphabet.len())])
            .collect();
        let matcher = Matcher::new(
            tokens
                .iter()
                .enumerate()
                .map(|(i, t)| (t.content.as_str(), i)),
        )
        .unwrap();
        for skip_special in [false, true] {
            assert_eq!(
                matcher.split(&text, &tokens, |t| skip_special && t.special),
                direct(&tokens, &text, skip_special),
                "round {round}: {tokens:?} in {text:?}"
            );
        }
    }
}

#[test]
fn every_byte_is_in_exactly_one_piece_in_order() {
    // The case where a token is found in the white space another token took on its right.
    let tokens = [
        token("<a>", false, true, true),
        token("\t", false, false, false),
    ];
    assert_eq!(
        cut(&tokens, "<a>\t b", false),
        [(Some(0), "<a>\t ".to_owned()), (None, "b".to_owned())]
    );

    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |bound: usize| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state % bound as u64) as usize
    };
    let alphabet = ['a', ' ', '\t', '\n', 'é', '<', '>'];
    for round in 0..2_000 {
        let mut tokens: Vec<HfAddedToken> = Vec::new();
        for _ in 0..1 + next(5) {
            let content: String = (0..1 + next(3))
                .map(|_| alphabet[next(alphabet.len())])
                .collect();
            if tokens.iter().any(|token| token.content == content) {
                continue;
            }
            tokens.push(token(&content, next(2) == 0, next(2) == 0, next(2) == 0));
        }
        let text: String = (0..next(30))
            .map(|_| alphabet[next(alphabet.len())])
            .collect();
        let matcher = Matcher::new(
            tokens
                .iter()
                .enumerate()
                .map(|(i, t)| (t.content.as_str(), i)),
        )
        .unwrap();
        for skip_special in [false, true] {
            let pieces = matcher.split(&text, &tokens, |t| skip_special && t.special);
            let mut at = 0;
            for &(index, start, end) in &pieces {
                assert_eq!(
                    start, at,
                    "round {round}: {tokens:?} in {text:?}: {pieces:?}"
                );
                assert!(start < end, "round {round}: an empty piece in {pieces:?}");
                if let Some(index) = index {
                    // A token piece holds the token, with white space around it only.
                    let piece = &text[start..end];
                    let content = &tokens[index].content;
                    let found = piece.find(content.as_str());
                    assert!(found.is_some(), "round {round}: {piece:?} for {content:?}");
                }
                at = end;
            }
            assert_eq!(
                at,
                text.len(),
                "round {round}: {tokens:?} in {text:?}: {pieces:?}"
            );
        }
    }
}
