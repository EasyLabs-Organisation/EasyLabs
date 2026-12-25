//! Cutting an encoded text into windows of input and shifted target.

use easylabs_tokenizer::TokenWindows;

fn ids(count: u32) -> Vec<u32> {
    (0..count).collect()
}

#[test]
fn the_target_is_the_input_shifted_by_one() {
    let data = ids(10);
    let windows = TokenWindows::new(&data, 4, 4).unwrap();
    // Windows start at 0 and 4; a third would need ids up to 8 + 4 = 12.
    assert_eq!(windows.len(), 2);
    let first = windows.get(0).unwrap();
    assert_eq!(first.start, 0);
    assert_eq!(first.input, [0, 1, 2, 3]);
    assert_eq!(first.target, [1, 2, 3, 4]);
    let second = windows.get(1).unwrap();
    assert_eq!(second.start, 4);
    assert_eq!(second.input, [4, 5, 6, 7]);
    assert_eq!(second.target, [5, 6, 7, 8]);
    assert!(windows.get(2).is_none());
}

#[test]
fn a_window_takes_the_last_id_as_its_final_target() {
    let data = ids(9);
    let windows = TokenWindows::new(&data, 4, 4).unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows.get(1).unwrap().target, [5, 6, 7, 8]);
}

#[test]
fn texts_that_are_too_short_give_no_window_and_no_error() {
    for length in 0..5 {
        let data = ids(length);
        let windows = TokenWindows::new(&data, 4, 1).unwrap();
        assert_eq!(windows.len(), 0, "{length} ids for context 4");
        assert!(windows.is_empty());
        assert!(windows.get(0).is_none());
        assert_eq!(windows.iter().count(), 0);
    }
    // The shortest text that gives a window has context + 1 ids.
    let data = ids(5);
    let windows = TokenWindows::new(&data, 4, 1).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows.get(0).unwrap().input, [0, 1, 2, 3]);
    assert_eq!(windows.get(0).unwrap().target, [1, 2, 3, 4]);
}

#[test]
fn a_stride_below_the_context_overlaps_and_above_it_skips() {
    let data = ids(12);
    let overlapping = TokenWindows::new(&data, 4, 2).unwrap();
    let starts: Vec<usize> = overlapping.iter().map(|window| window.start).collect();
    assert_eq!(starts, [0, 2, 4, 6]);
    let skipping = TokenWindows::new(&data, 3, 5).unwrap();
    let starts: Vec<usize> = skipping.iter().map(|window| window.start).collect();
    assert_eq!(starts, [0, 5]);
    assert_eq!(skipping.get(1).unwrap().input, [5, 6, 7]);
}

#[test]
fn the_last_window_ends_at_the_end_of_the_data_or_leaves_a_remainder_out() {
    // 20 ids: the target of the last window ends with the last id.
    let data = ids(20);
    let windows = TokenWindows::new(&data, 4, 3).unwrap();
    assert_eq!(windows.len(), 6);
    let last = windows.iter().next_back().unwrap();
    assert_eq!(last.start, 15);
    assert_eq!(last.target, [16, 17, 18, 19]);
    // 19 ids: a window starting at 15 would need an id 19, so the ids 17 and 18 are left out.
    let data = ids(19);
    let windows = TokenWindows::new(&data, 4, 3).unwrap();
    assert_eq!(windows.len(), 5);
    assert_eq!(windows.iter().next_back().unwrap().target, [13, 14, 15, 16]);
}

#[test]
fn a_context_of_one_works_and_a_context_as_long_as_the_text_is_too_long() {
    let data = ids(3);
    let windows = TokenWindows::new(&data, 1, 1).unwrap();
    assert_eq!(windows.len(), 2);
    assert_eq!(windows.get(1).unwrap().input, [1]);
    assert_eq!(windows.get(1).unwrap().target, [2]);
    assert!(TokenWindows::new(&data, 3, 1).unwrap().is_empty());
}

#[test]
fn windows_borrow_the_data_instead_of_copying_it() {
    let data = ids(100);
    let windows = TokenWindows::new(&data, 10, 10).unwrap();
    let window = windows.get(3).unwrap();
    assert!(std::ptr::eq(window.input.as_ptr(), &raw const data[30]));
    assert!(std::ptr::eq(window.target.as_ptr(), &raw const data[31]));
}

#[test]
fn the_iterator_knows_its_length_and_runs_from_both_ends() {
    let data = ids(50);
    let windows = TokenWindows::new(&data, 5, 5).unwrap();
    let mut iterator = windows.iter();
    assert_eq!(iterator.len(), 9);
    assert_eq!(iterator.next().unwrap().start, 0);
    assert_eq!(iterator.next_back().unwrap().start, 40);
    assert_eq!(iterator.len(), 7);
    let rest: Vec<usize> = iterator.map(|window| window.start).collect();
    assert_eq!(rest, [5, 10, 15, 20, 25, 30, 35]);
}

#[test]
fn a_context_or_stride_of_zero_is_an_error() {
    let data = ids(10);
    assert_eq!(
        TokenWindows::new(&data, 0, 1).unwrap_err().code(),
        "EL-TOK-011"
    );
    assert_eq!(
        TokenWindows::new(&data, 1, 0).unwrap_err().code(),
        "EL-TOK-012"
    );
}

#[test]
fn huge_numbers_do_not_overflow() {
    let data = ids(10);
    let windows = TokenWindows::new(&data, usize::MAX, 1).unwrap();
    assert!(windows.is_empty());
    let windows = TokenWindows::new(&data, 2, usize::MAX).unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows.get(0).unwrap().input, [0, 1]);
    assert!(windows.get(usize::MAX).is_none());
}
