//! Keeping the computer awake while it computes.
//!
//! Windows sends a computer to sleep once nobody has used it for as long as its settings say,
//! however hard it computes. [`KeepAwake`] tells it that the computer is needed. The screen may
//! turn off all the same, whoever closes the lid or chooses Sleep gets what they ask for, and on
//! battery Windows may go to sleep in spite of it.
//!
//! On Linux and macOS nothing of this is built yet: a [`KeepAwake`] does nothing there, and the
//! computer goes to sleep as its settings say.

use std::marker::PhantomData;

/// Keeps the computer from going to sleep by itself for as long as the value lives.
///
/// Windows keeps the wish for the thread that made it and forgets it when that thread ends. So
/// the value is made by the thread that works, and it cannot leave that thread:
///
/// ```compile_fail,E0277
/// let awake = easylabs_caps::KeepAwake::begin();
/// std::thread::spawn(move || drop(awake));
/// ```
///
/// On systems other than Windows it does nothing.
#[derive(Debug)]
#[must_use = "the computer may go to sleep again once the value is dropped"]
pub struct KeepAwake {
    /// What the thread asked Windows for before, which it asks for again at the end.
    #[cfg(windows)]
    before: u32,
    /// Keeps the value on its thread: a raw pointer is not [`Send`].
    _on_this_thread: PhantomData<*const ()>,
}

impl KeepAwake {
    /// From now on the computer does not go to sleep by itself.
    ///
    /// It never fails: if Windows refuses, the work goes on without it, on a computer that may
    /// fall asleep. [`is_kept_awake`] says whether the wish holds.
    pub fn begin() -> Self {
        Self {
            #[cfg(windows)]
            before: crate::windows::thread_needs(crate::windows::COMPUTER_NEEDED),
            _on_this_thread: PhantomData,
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        #[cfg(windows)]
        crate::windows::thread_needs(self.before);
    }
}

/// Whether the calling thread keeps the computer awake now, as Windows reports it; always
/// `false` on other systems. What other threads and programs ask for does not count.
pub fn is_kept_awake() -> bool {
    #[cfg(windows)]
    {
        // No call only looks: the answer to a new wish names the one before, which is put back
        // at once.
        let needs = crate::windows::thread_needs(0);
        crate::windows::thread_needs(needs);
        needs & crate::windows::COMPUTER_NEEDED != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_computer_stays_awake_for_as_long_as_the_value_lives() {
        assert!(!is_kept_awake(), "before");
        let awake = KeepAwake::begin();
        assert_eq!(is_kept_awake(), cfg!(windows), "during");
        assert_eq!(is_kept_awake(), cfg!(windows), "looking changes nothing");
        drop(awake);
        assert!(!is_kept_awake(), "after");
    }

    #[test]
    fn the_end_of_an_inner_value_leaves_the_outer_one_in_place() {
        let outer = KeepAwake::begin();
        drop(KeepAwake::begin());
        assert_eq!(is_kept_awake(), cfg!(windows));
        drop(outer);
        assert!(!is_kept_awake());
    }

    #[test]
    fn work_that_breaks_off_lets_the_computer_sleep_again() {
        let ended = std::panic::catch_unwind(|| {
            let _awake = KeepAwake::begin();
            // A panic without its message on the error output.
            std::panic::resume_unwind(Box::new("the work broke off"));
        });
        assert!(ended.is_err());
        assert!(!is_kept_awake());
    }

    #[test]
    fn the_wish_is_the_one_of_its_thread_alone() {
        let _awake = KeepAwake::begin();
        assert!(!std::thread::spawn(is_kept_awake).join().unwrap());
    }

    /// The screen has a flag of its own, and nobody asks for it.
    #[cfg(windows)]
    #[test]
    fn windows_is_asked_for_the_computer_and_not_for_the_screen() {
        use crate::windows::{COMPUTER_NEEDED, thread_needs};

        let _awake = KeepAwake::begin();
        assert_eq!(thread_needs(COMPUTER_NEEDED), COMPUTER_NEEDED);
    }
}
