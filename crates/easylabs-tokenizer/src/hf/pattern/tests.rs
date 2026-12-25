//! The pieces each pattern cuts, worked out by hand from the rules of the engine: the
//! alternatives in order, greedy quantifiers that give back only what the rest needs.

use super::SplitPattern::{self, Gpt2, Qwen2, Qwen35};

fn pieces(pattern: SplitPattern, text: &str) -> Vec<&str> {
    pattern
        .split(text)
        .into_iter()
        .map(|(start, end)| &text[start..end])
        .collect()
}

#[test]
fn the_three_patterns_are_recognised_by_their_exact_text() {
    for pattern in [Gpt2, Qwen2, Qwen35] {
        assert_eq!(SplitPattern::recognize(pattern.text()), Some(pattern));
    }
    assert_eq!(SplitPattern::recognize(r"\s+"), None);
    assert_eq!(SplitPattern::recognize(&format!("{} ", Gpt2.text())), None);
}

#[test]
fn gpt2_words_spaces_and_line_ends() {
    assert_eq!(pieces(Gpt2, "Hello world"), ["Hello", " world"]);
    assert_eq!(pieces(Gpt2, "Hello  world"), ["Hello", " ", " world"]);
    assert_eq!(pieces(Gpt2, "a\n\nb"), ["a", "\n", "\n", "b"]);
    assert_eq!(pieces(Gpt2, "x  "), ["x", "  "]);
    assert_eq!(pieces(Gpt2, "  hi"), [" ", " hi"]);
    // Only the space character may stand before a word, not a tab.
    assert_eq!(pieces(Gpt2, "\t\tx"), ["\t", "\t", "x"]);
    assert_eq!(pieces(Gpt2, ""), Vec::<&str>::new());
}

#[test]
fn gpt2_numbers_other_characters_and_contractions() {
    assert_eq!(pieces(Gpt2, "123 456"), ["123", " 456"]);
    assert_eq!(pieces(Gpt2, "a?!b"), ["a", "?!", "b"]);
    assert_eq!(
        pieces(Gpt2, "don't it's we'll"),
        ["don", "'t", " it", "'s", " we", "'ll"]
    );
    // Case matters for GPT-2: "'S" is no contraction.
    assert_eq!(pieces(Gpt2, "IT'S"), ["IT", "'", "S"]);
    assert_eq!(pieces(Gpt2, "x 'y"), ["x", " '", "y"]);
    assert_eq!(pieces(Gpt2, "Grüße"), ["Grüße"]);
    assert_eq!(pieces(Gpt2, "a 😀😀 b"), ["a", " 😀😀", " b"]);
}

#[test]
fn qwen_contractions_ignore_case_and_know_the_long_s() {
    assert_eq!(pieces(Qwen35, "IT'S"), ["IT", "'S"]);
    assert_eq!(pieces(Qwen35, "x'ſ"), ["x", "'ſ"]);
    assert_eq!(pieces(Qwen2, "WE'LL"), ["WE", "'LL"]);
    assert_eq!(pieces(Qwen35, "a'Ve"), ["a", "'Ve"]);
}

#[test]
fn qwen_numbers_are_single_digits() {
    assert_eq!(pieces(Qwen35, "123"), ["1", "2", "3"]);
    assert_eq!(pieces(Qwen35, "a 12"), ["a", " ", "1", "2"]);
}

#[test]
fn qwen_words_take_one_character_before_them() {
    assert_eq!(pieces(Qwen35, "Hello world"), ["Hello", " world"]);
    assert_eq!(pieces(Qwen35, "(word)"), ["(word", ")"]);
    assert_eq!(pieces(Qwen35, "  hi"), [" ", " hi"]);
    assert_eq!(pieces(Qwen35, "end  "), ["end", "  "]);
}

#[test]
fn qwen_line_ends_stay_with_the_spaces_before_them() {
    assert_eq!(pieces(Qwen35, "a\r\n\r\nb"), ["a", "\r\n\r\n", "b"]);
    assert_eq!(pieces(Qwen35, "a \n b"), ["a", " \n", " b"]);
    assert_eq!(pieces(Qwen35, "x.\n\ny"), ["x", ".\n\n", "y"]);
    assert_eq!(pieces(Qwen35, "x \n"), ["x", " \n"]);
    assert_eq!(pieces(Qwen35, "a\t\tb"), ["a", "\t", "\tb"]);
}

#[test]
fn qwen35_counts_marks_with_letters_and_qwen2_does_not() {
    assert_eq!(pieces(Qwen35, "e\u{301}x"), ["e\u{301}x"]);
    // For Qwen2 the mark is no letter, so it is the one character before the next word.
    assert_eq!(pieces(Qwen2, "e\u{301}x"), ["e", "\u{301}x"]);
    assert_eq!(pieces(Qwen2, "e\u{301}"), ["e", "\u{301}"]);
    assert_eq!(pieces(Qwen35, " \u{301}"), [" \u{301}"]);
}
