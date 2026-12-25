//! The handle through which a block refers to a tensor.

/// A reference to one tensor that lives inside an implementation of [`Ops`](crate::Ops).
///
/// A block never sees the numbers of a tensor directly: it passes handles to operations and
/// gets handles back. That keeps a block independent of where the numbers live (main memory
/// or a graphics card) and of the library that computes with them.
///
/// A handle is valid until the end of the step that made it. Whatever has to survive a
/// step is kept with [`Ops::set_state`](crate::Ops::set_state).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TensorHandle(u64);

impl TensorHandle {
    /// Makes a handle from the number an implementation of [`Ops`](crate::Ops) chose for it.
    /// Only such an implementation has a use for this.
    pub const fn from_raw(raw: u64) -> Self {
        Self(raw)
    }

    /// The number the implementation chose for this handle.
    pub const fn raw(self) -> u64 {
        self.0
    }
}
