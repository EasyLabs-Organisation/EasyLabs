//! Helpers shared by the integration tests.

use easylabs_tokenizer::TokenizerLimits;
use std::{
    fs,
    ops::ControlFlow,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
};

/// Limits that no test comes near.
#[allow(dead_code)]
pub fn roomy_limits() -> TokenizerLimits {
    TokenizerLimits {
        max_text_bytes: 64 * 1024 * 1024,
        max_vocab_size: 100_000,
        max_token_bytes: 1 << 20,
        max_vocabulary_bytes: 64 << 20,
        max_special_name_bytes: 64,
        max_file_bytes: 8 * 1024 * 1024,
    }
}

/// A progress callback that never cancels.
#[allow(dead_code)]
pub fn never_cancel() -> impl FnMut(&easylabs_tokenizer::TrainProgress) -> ControlFlow<()> {
    |_| ControlFlow::Continue(())
}

/// A fresh, empty folder inside the build folder for one test. The caller removes it.
#[allow(dead_code)]
pub fn scratch_folder(test: &str) -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "tokenizer-{test}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A small generator (SplitMix64), so that the tests need no extra package and every run
/// of a test sees the same texts.
#[allow(dead_code)]
pub struct Rng(pub u64);

#[allow(dead_code)]
impl Rng {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..bound`; `bound` must not be zero.
    pub fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    /// A character from a mix of ranges: letters, digits, punctuation, spaces, umlauts, other
    /// scripts, symbols, emoji and the control characters.
    pub fn character(&mut self) -> char {
        let (low, high) = match self.below(10) {
            0..=3 => (0x61, 0x7A),
            4 => (0x20, 0x20),
            5 => (0x00, 0x1F),
            6 => (0xC0, 0x17F),
            7 => (0x4E00, 0x4F00),
            8 => (0x2190, 0x23FF),
            _ => (0x1F300, 0x1F64F),
        };
        let code = low + u32::try_from(self.below(u64::from(high - low) + 1)).unwrap();
        char::from_u32(code).unwrap_or('?')
    }

    /// A text of up to `max_chars` characters.
    pub fn text(&mut self, max_chars: u64) -> String {
        let length = self.below(max_chars + 1);
        (0..length).map(|_| self.character()).collect()
    }

    /// A text made of words from a small fixed list of random syllable words, so that it has
    /// the repetition a language has and byte pairs are worth merging.
    pub fn prose(&mut self, words: usize, vocabulary: usize, target_bytes: usize) -> String {
        const SYLLABLES: [&str; 12] = [
            "ka", "lo", "mi", "ra", "tu", "ne", "so", "vi", "de", "pa", "ge", "zu",
        ];
        let list: Vec<String> = (0..vocabulary)
            .map(|_| {
                let syllables = 1 + self.below(4);
                (0..syllables)
                    .map(|_| SYLLABLES[usize::try_from(self.below(12)).unwrap()])
                    .collect::<String>()
            })
            .collect();
        let mut text = String::new();
        let mut count = 0;
        while text.len() < target_bytes || count < words {
            // Squaring the draw makes the low entries of the list the frequent words.
            let draw = self.below(vocabulary as u64);
            let index = usize::try_from(draw * draw / vocabulary as u64).unwrap();
            text.push_str(&list[index]);
            text.push(if self.below(12) == 0 { '\n' } else { ' ' });
            count += 1;
        }
        text
    }
}
