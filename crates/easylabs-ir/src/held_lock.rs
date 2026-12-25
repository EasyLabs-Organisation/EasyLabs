//! A lock on a file that ends at the moment its holder lets it go.

use std::{fs::File, ops::Deref};

/// An open file whose lock this program holds. Dropping it ends the lock and closes the file.
///
/// The system ends a lock by itself when the file is closed, also when the program dies.
/// Outside Windows that can be a moment later than its holder closes it: a program that
/// another thread is starting has a copy of every open file until its own code runs, and the
/// lock lasts as long as one of the copies. Whoever asked for the lock in that moment would be
/// told that it is held. Dropping this value ends the lock itself, for every copy.
#[derive(Debug)]
pub struct HeldLock(File);

impl HeldLock {
    /// Takes over `file`, which the caller has locked. A file without a lock, as on a file
    /// system that has none, is only closed in the end.
    pub fn of(file: File) -> Self {
        Self(file)
    }
}

impl Deref for HeldLock {
    type Target = File;

    fn deref(&self) -> &File {
        &self.0
    }
}

impl Drop for HeldLock {
    fn drop(&mut self) {
        // If this fails, closing the file ends the lock.
        let _ = self.0.unlock();
    }
}

#[cfg(test)]
mod tests {
    use super::HeldLock;
    use std::fs::{self, File, TryLockError};

    #[test]
    fn a_lock_ends_when_it_is_dropped_also_while_a_copy_of_the_open_file_is_left() {
        let path =
            std::env::temp_dir().join(format!("easylabs-ir-held-lock-{}", std::process::id()));
        let file = File::create(&path).unwrap();
        file.try_lock().unwrap();
        // What a program that is being started has until its own code runs.
        let copy = file.try_clone().unwrap();
        let held = HeldLock::of(file);
        let other = File::open(&path).unwrap();
        let before = other.try_lock();
        drop(held);
        let after = other.try_lock();
        drop((copy, other));
        let _ = fs::remove_file(&path);
        assert!(
            matches!(before, Err(TryLockError::WouldBlock)),
            "{before:?}"
        );
        assert!(after.is_ok(), "{after:?}");
    }
}
