//! Saving, asking and leaving: one state machine, which every way through the window takes.
//!
//! The machine has two levels, kept in this one module so that every decision about what is
//! saved and when the window or a project may be left is made here and nowhere else:
//!
//! - **The document** ([`DocSaves`]): what is on disk, which writes are under way (each with
//!   its own number, [`WriteId`], and the exact revision it writes), and from both the
//!   [`Status`] of the revision shown. The revision shown is not stored: it is read from the
//!   history of the document at every question, so no edit, undo or redo can be missed.
//! - **The window** ([`Leaving`]): whether the user works, is asked about unsaved changes,
//!   waits for "Save" to end, waits for writes under way to end, or dropped the changes.
//!   It reads the facts of the window through [`Look`] and answers every [`Event`] with
//!   [`Effect`]s; the window only carries them out.
//!
//! # What holds after every event
//!
//! - (a) "Saved" is shown only if the disk holds exactly the revision shown and no write is
//!   under way ([`Status::Saved`]).
//! - (b) No change is lost without the user's explicit choice: a document closes (project
//!   closed or replaced, another graph shown, window closed) only when it is saved, or after the
//!   answer to drop them, given to a question shown for exactly the changes as they are then.
//! - (c) One question at a time, and one answer per question: an answer counts only for the
//!   question it was given to; no wish to leave passes a question that waits.
//! - (d) The window never closes while a write is under way.
//! - (e) While it waits, the machine asks for no frame: the end of a write wakes the window.
//! - (f) The window never closes while a run goes on or is being started, unless the user
//!   agreed to stop that run. The same holds for what the library installs or loads.
//!
//! # The document ([`DocSaves`])
//!
//! State: `disk` (`Holds(r)` or `Unknown`) and `writes` (in start order, each `under way`
//! or ended). Ended writes leave the list from the front, in start order, once every write
//! started before them has ended ("fold"); a write that wrote makes `disk = Holds(its
//! revision)`, a failed one leaves `disk`, a lost one (its result is gone) makes it
//! `Unknown`. Writes run one after the other in start order (one thread for saves), so the
//! fold is what the disk holds, whatever order the ends are reported in.
//!
//! | Event | Condition | New state | Effect |
//! |---|---|---|---|
//! | `Read(r)` | read from disk | `disk = Holds(r)`, no writes | - |
//! | `Read` (new) | made, not on disk | `disk = Unknown`, no writes | - |
//! | `Shown(r)` | edit, undo, redo | unchanged (read, not stored) | status follows `r` |
//! | `WriteStarted(id, r)` | | `writes += (id, r, under way)` | - |
//! | `WriteEnded(id, e)` | `id` under way here | that write ended with `e`; fold | `Ours(r, e)` |
//! | `WriteEnded(id, e)` | `id` not under way here (ended before, of an earlier document, never started) | unchanged | `Ignored` |
//! | `Closed` | | the document is gone; its writes stay under way in the area until they end | - |
//!
//! Status of the revision shown `s`: let `outlook` be `disk` folded with every write as if
//! those under way wrote. `Saved` if nothing is under way and `disk == Holds(s)`; `Saving`
//! if something is under way and `outlook == Holds(s)`; else `Unsaved`. Revisions are
//! identities (a point of the history, or the number given to one content of a recipe).
//!
//! A save for leaving ([`DocSaves::for_leaving`]) is `Running` while any write of the
//! document is under way, then `Saved` only if its own write wrote and the status is
//! `Saved`, else `Failed`.
//!
//! # The window ([`Leaving`])
//!
//! Facts read through [`Look`]: `U` some change must be asked about (an area or the project
//! says unsaved; for showing another graph only the area Design and the project count, here
//! and in `st`, because what the other areas hold stays), `Wr` a write is under way anywhere, `R` closing would stop a run that goes on
//! or is being started, or break off what the library installs or loads, and the user has not
//! agreed to that, `Q` another question is on screen or waits in line (a path, the first start,
//! the free profile, the approval of a project, a question about runs or loads),
//! `st` the unsaved state now (project flag and, per area, unsaved and its mark). States:
//! `Working`, `Asking(q: id, next, state)`, `Saving(next, request, answers)`,
//! `Waiting(next)`, `Dropping(state, for: window(waits) | opening | task t)`. The question in
//! front is the one of `Asking`, else `Q`.
//!
//! "Decide `n`": `U` → `Asking(new q for n, st)`, `Ask`; else `Wr` → `Waiting(n)`,
//! `Notice(waiting)`; else proceed with `n`: closing the window becomes
//! `Dropping(st, window(waits = false))` with `SendClose`, any other `n` becomes `Working`
//! with `Proceed(n)`.
//!
//! | State | Event | Condition | New state | Effects |
//! |---|---|---|---|---|
//! | any | `Wish(n)` | a question in front | unchanged | `AnswerFirst(it, say)` |
//! | any | `Wish(n)` | no question in front | decide `n` (an earlier way of leaving ends) | of decide |
//! | `Dropping(st, window)` | `CloseRequested` | `R` | `Working`, then as the next two rows | |
//! | any | `CloseRequested` | `R`, a question in front | unchanged | `CancelClose`, `AnswerFirst(it, say unless it asks about closing)` |
//! | any | `CloseRequested` | `R`, else | unchanged | `CancelClose`, `AskAboutRuns` |
//! | `Dropping(st, window)` | `CloseRequested` | `st` unchanged, `!Wr` | unchanged | `LetClose` |
//! | `Dropping(st, window)` | `CloseRequested` | `st` unchanged, `Wr` | `waits = true` | `CancelClose` |
//! | any other | `CloseRequested` | `!U && !Wr` | unchanged | `LetClose` (a question on screen goes with the window) |
//! | any other | `CloseRequested` | a question in front | unchanged | `CancelClose`, `AnswerFirst(it, say unless it asks about closing)` |
//! | `Saving(window)`, `Waiting(window)` | `CloseRequested` | else | unchanged | `CancelClose` |
//! | any other | `CloseRequested` | else | decide `window` | `CancelClose`, of decide |
//! | any | `Answer(id, a)` | not `Asking(id)`, or `a` is no answer | unchanged | - (an answer counts only for the question on screen) |
//! | `Asking(q)` | `Answer(q, KeepWorking)` | | `Working` | `CloseQuestion` |
//! | `Asking(q)` | `Answer(q, a)` | `!U` | decide `next` | `CloseQuestion`, of decide |
//! | `Asking(q)` | `Answer(q, a)` | `st != q.state` | `Asking(q' for st)` | `CloseQuestion`, `Ask(q')`, `AskedAgain` |
//! | `Asking(q)` | `Answer(q, Save)` | else | `Saving(next, new request)` | `CloseQuestion`, `SaveForLeaving(request)` |
//! | `Asking(q)` | `Answer(q, Discard)` | else, next = window | `Dropping(st, window(waits = Wr))` | `CloseQuestion`, `Notice(waiting)` if `Wr`, else `SendClose` |
//! | `Asking(q)` | `Answer(q, Discard)` | else, next = open | `Dropping(st, opening)` | `CloseQuestion`, `Proceed(open)` |
//! | `Asking(q)` | `Answer(q, Discard)` | else, next = close or show project, show a graph | `Working` | `CloseQuestion`, `Proceed(next)` |
//! | `Asking` | `QuestionGone` | | `Working` | - |
//! | `Saving(r)` | `Asked(r, answers)` | | answers kept | - |
//! | `Saving` | `Tick` | no answers yet, or an answer still `Running` (read anew), or `Q` | unchanged | - (no frame asked for) |
//! | `Saving` | `Tick` | all `Saved` and `!U` | decide `next` | of decide |
//! | `Saving` | `Tick` | else | `Working` | `Notice(not saved)` |
//! | `Waiting(n)` | `Tick` | `Wr` or `Q` | unchanged | - |
//! | `Waiting(n)` | `Tick` | else | decide `n` | of decide |
//! | `Dropping` | `Tick` | `st` changed, or the task it was for is no longer the opening | `Working` | - |
//! | `Dropping(window(waits = true))` | `Tick` | else, `!Wr` | `waits = false` | `SendClose` |
//! | `Dropping(opening)` | `OpeningStarted(t)` | | `Dropping(task t)`, or `Working` without a task | - |
//! | `Dropping(task t)` | `Opened(t, p)` | `st` unchanged, no question in front | `Working` | `Proceed(show p)` |
//! | any other | `Opened(t, p)` | | as `Wish(show p)` | as `Wish(show p)` |
//!
//! The rows of `R` come before every other row of `CloseRequested`. Whoever asks about the runs
//! (the area that follows them, else the window frame) closes the window again once they have
//! stopped; that close goes through this table like any other.
//!
//! Every event not listed for a state leaves it unchanged without effects.

mod doc;
mod window;

pub use doc::{Disk, DocSaves, Status, Taken, WriteEnd, WriteId};
pub use window::{
    About, Effect, Event, Leaving, Look, Pending, RunQuestion, UnsavedState, Waiting,
};

use std::cell::RefCell;

/// Makes a fieldless enum and the list of all its variants from one declaration, so that
/// the list cannot leave a variant out.
macro_rules! every_kind {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $( $(#[$variant_meta:meta])* $variant:ident, )*
        }
    ) => {
        $(#[$meta])*
        $vis enum $name {
            $( $(#[$variant_meta])* $variant, )*
        }

        impl $name {
            /// Every kind, in the order of the declaration.
            pub const ALL: &'static [$name] = &[ $( $name::$variant, )* ];
        }
    };
}

every_kind! {
    /// Every kind of event the machine knows, of the document and of the window. A test that
    /// plays the events derives its list from [`Kind::ALL`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
    pub enum Kind {
        /// A document was read from disk, or made new without being on disk.
        Read,
        /// The revision shown changed: an edit, an undo, a redo, an arrangement. Read at
        /// every question, never stored.
        Shown,
        /// A write of one revision started.
        WriteStarted,
        /// A write ended: it wrote, it failed, or its result was lost.
        WriteEnded,
        /// The document closed; its writes go on until they end.
        Closed,
        /// A wish to leave: close the project, open one, show one an area opened.
        Wish,
        /// The window was asked to close.
        CloseRequested,
        /// The user answered the question about unsaved changes.
        Answer,
        /// The question about unsaved changes went away without an answer.
        QuestionGone,
        /// The areas said how the saves for leaving started.
        Asked,
        /// The task that opens a project brought one.
        Opened,
        /// The task that opens a project started after the answer "close without saving".
        OpeningStarted,
        /// A frame: the facts may have changed.
        Tick,
    }
}

thread_local! {
    /// How often each kind of event reached a machine on this thread, for tests that must
    /// show they played every kind.
    static SEEN: RefCell<Vec<u64>> = RefCell::new(vec![0; Kind::ALL.len()]);
}

/// Counts one event of `kind`.
pub(crate) fn note(kind: Kind) {
    SEEN.with(|seen| {
        if let Some(count) = seen.borrow_mut().get_mut(kind as usize) {
            *count += 1;
        }
    });
}

/// How often each kind of event reached a machine on this thread since the last call, and
/// starts counting anew. Every window and document a thread runs counts here.
pub fn take_seen() -> Vec<(Kind, u64)> {
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        let counts = Kind::ALL
            .iter()
            .copied()
            .zip(seen.iter().copied())
            .collect();
        seen.iter_mut().for_each(|count| *count = 0);
        counts
    })
}
