//! The level of the document: what the disk holds, which writes are under way, and how the
//! revision shown stands to both.

use super::{Kind, note};
use crate::{SaveRequest, SaveState};
use std::sync::atomic::{AtomicU64, Ordering};

/// The number of one write. No two writes of the program share one, so the end of a write
/// is never taken for the end of another, not even of another write of the same revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WriteId(u64);

impl WriteId {
    /// A number never handed out before in this program.
    pub fn fresh() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

/// How a write ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WriteEnd {
    /// It wrote its revision; the file holds it now.
    Wrote,
    /// It failed and left the file as it was (a store replaces a file in one step or not at
    /// all).
    Failed,
    /// Its result is gone and whether it wrote is not known, or the file holds neither its
    /// revision nor the one before: it wrote a part, or someone else wrote the file.
    Lost,
}

/// What the program knows of the file on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Disk<R> {
    /// It holds this revision.
    Holds(R),
    /// None of the revisions for certain: the document was never written, or a write ended
    /// as [`WriteEnd::Lost`].
    Unknown,
}

/// How the revision shown stands to the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    /// The disk holds exactly the revision shown, and nothing is being written.
    Saved,
    /// Writes are under way, and if they work, the disk holds the revision shown.
    Saving,
    /// The disk does not hold the revision shown, and will not by the writes under way.
    Unsaved,
}

/// What the end of a write did to the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Taken<R> {
    /// It was a write of this document under way: it wrote or failed revision `rev`.
    Ours {
        /// The revision the write carried.
        rev: R,
        /// How it ended.
        end: WriteEnd,
    },
    /// It was no write under way of this document (it ended before, it belongs to an earlier
    /// document, or it was never started here): nothing changed.
    Ignored,
}

/// One write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Write<R> {
    id: WriteId,
    rev: R,
    end: Option<WriteEnd>,
}

/// The save the window asked for before it leaves the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ForLeaving {
    request: SaveRequest,
    write: WriteId,
    end: Option<WriteEnd>,
}

/// What is saved of one document: see the table of the module. `R` is a revision of the
/// document, an identity that two different states never share.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DocSaves<R> {
    disk: Disk<R>,
    /// In start order. Ended writes leave from the front once every earlier one ended.
    writes: Vec<Write<R>>,
    leaving: Option<ForLeaving>,
}

impl<R: Copy + Eq> DocSaves<R> {
    /// A document read from disk, which holds revision `rev`.
    pub fn read(rev: R) -> Self {
        note(Kind::Read);
        Self {
            disk: Disk::Holds(rev),
            writes: Vec::new(),
            leaving: None,
        }
    }

    /// A document made new that is not on disk yet: it is unsaved until a write of it
    /// worked.
    pub fn unwritten() -> Self {
        note(Kind::Read);
        Self {
            disk: Disk::Unknown,
            writes: Vec::new(),
            leaving: None,
        }
    }

    /// The revision shown may have changed to `_rev` (an edit, an undo, a redo, an
    /// arrangement). Nothing is stored: [`status`](Self::status) reads the revision shown
    /// at every question, so that no change can be missed. The event is only counted.
    pub fn shown(&self, _rev: R) {
        note(Kind::Shown);
    }

    /// The document closes. Its writes under way go on and end where they were started;
    /// their ends no longer reach this document.
    pub fn closed(self) {
        note(Kind::Closed);
    }

    /// A write `id` of revision `rev` started.
    pub fn started(&mut self, id: WriteId, rev: R) {
        note(Kind::WriteStarted);
        self.writes.push(Write { id, rev, end: None });
    }

    /// The write `id` ended with `end`. Only a write under way of this document counts;
    /// any other end changes nothing.
    pub fn ended(&mut self, id: WriteId, end: WriteEnd) -> Taken<R> {
        note(Kind::WriteEnded);
        let Some(write) = self
            .writes
            .iter_mut()
            .find(|write| write.id == id && write.end.is_none())
        else {
            return Taken::Ignored;
        };
        write.end = Some(end);
        let rev = write.rev;
        if let Some(leaving) = &mut self.leaving
            && leaving.write == id
        {
            leaving.end = Some(end);
        }
        self.fold();
        Taken::Ours { rev, end }
    }

    /// Takes the ended writes at the front into what the disk holds, in start order.
    fn fold(&mut self) {
        let ended = self
            .writes
            .iter()
            .take_while(|write| write.end.is_some())
            .count();
        for write in self.writes.drain(..ended) {
            self.disk = after(self.disk, write.rev, write.end);
        }
    }

    /// What the program knows of the disk now.
    pub fn disk(&self) -> Disk<R> {
        self.disk
    }

    /// Whether a write of this document is under way.
    pub fn writing(&self) -> bool {
        self.writes.iter().any(|write| write.end.is_none())
    }

    /// How the revision `shown` stands to the disk.
    pub fn status(&self, shown: R) -> Status {
        let mut outlook = self.disk;
        let mut under_way = false;
        for write in &self.writes {
            under_way |= write.end.is_none();
            // A write under way counts as if it wrote: that is what the disk will hold.
            outlook = after(outlook, write.rev, write.end.or(Some(WriteEnd::Wrote)));
        }
        if outlook != Disk::Holds(shown) {
            Status::Unsaved
        } else if under_way {
            Status::Saving
        } else {
            Status::Saved
        }
    }

    /// The window asked for `request` before it leaves the document, and the write `write`
    /// (started already) is this save.
    pub fn for_leaving(&mut self, request: SaveRequest, write: WriteId) {
        let end = if self.writes.iter().any(|known| known.id == write) {
            None
        } else {
            // A write that is not known here never ends here: it counts as failed.
            Some(WriteEnd::Failed)
        };
        self.leaving = Some(ForLeaving {
            request,
            write,
            end,
        });
    }

    /// How the save `request` for leaving went, with the revision `shown` now: running while
    /// any write of the document is under way; then saved only if its own write wrote and
    /// the revision shown is saved.
    pub fn leave_state(&self, request: SaveRequest, shown: R) -> SaveState {
        match &self.leaving {
            Some(leaving) if leaving.request == request => {
                if self.writing() {
                    SaveState::Running
                } else if leaving.end == Some(WriteEnd::Wrote)
                    && self.status(shown) == Status::Saved
                {
                    SaveState::Saved
                } else {
                    SaveState::Failed
                }
            }
            _ => SaveState::Failed,
        }
    }
}

/// What the disk holds after a write of `rev` that ended with `end` (under way: `None`,
/// nothing changes yet).
fn after<R>(disk: Disk<R>, rev: R, end: Option<WriteEnd>) -> Disk<R> {
    match end {
        Some(WriteEnd::Wrote) => Disk::Holds(rev),
        Some(WriteEnd::Lost) => Disk::Unknown,
        Some(WriteEnd::Failed) | None => disk,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_under_way_of_another_revision_is_never_saved() {
        // Read 0, edit to 1, save 1, undo to 0: the disk holds 0 now, but the write will put
        // 1 there.
        let mut doc = DocSaves::read(0_u32);
        let first = WriteId::fresh();
        doc.started(first, 1);
        assert_eq!(doc.status(1), Status::Saving);
        assert_eq!(doc.status(0), Status::Unsaved);
        assert_eq!(
            doc.ended(first, WriteEnd::Wrote),
            Taken::Ours {
                rev: 1,
                end: WriteEnd::Wrote
            }
        );
        assert_eq!(doc.status(0), Status::Unsaved);
        assert_eq!(doc.status(1), Status::Saved);
    }

    #[test]
    fn two_writes_of_one_revision_are_told_apart_by_their_numbers() {
        let mut doc = DocSaves::read(0_u32);
        let (first, second) = (WriteId::fresh(), WriteId::fresh());
        doc.started(first, 1);
        doc.started(second, 1);
        let request = SaveRequest::fresh();
        doc.for_leaving(request, second);
        // The first fails, the second still runs: the save for leaving runs.
        doc.ended(first, WriteEnd::Failed);
        assert_eq!(doc.leave_state(request, 1), SaveState::Running);
        doc.ended(second, WriteEnd::Wrote);
        assert_eq!(doc.leave_state(request, 1), SaveState::Saved);
        // The other way round: the first works, the second fails.
        let mut doc = DocSaves::read(0_u32);
        let (first, second) = (WriteId::fresh(), WriteId::fresh());
        doc.started(first, 1);
        doc.started(second, 1);
        let request = SaveRequest::fresh();
        doc.for_leaving(request, second);
        doc.ended(first, WriteEnd::Wrote);
        assert_eq!(doc.leave_state(request, 1), SaveState::Running);
        doc.ended(second, WriteEnd::Failed);
        assert_eq!(doc.leave_state(request, 1), SaveState::Failed);
        assert_eq!(
            doc.status(1),
            Status::Saved,
            "the disk holds it all the same"
        );
    }

    #[test]
    fn ends_reported_out_of_order_or_twice_fold_in_start_order() {
        let mut doc = DocSaves::read(0_u32);
        let (first, second) = (WriteId::fresh(), WriteId::fresh());
        doc.started(first, 1);
        doc.started(second, 2);
        assert!(matches!(
            doc.ended(second, WriteEnd::Wrote),
            Taken::Ours { .. }
        ));
        assert_eq!(
            doc.disk(),
            Disk::Holds(0),
            "the first has not been reported yet"
        );
        assert_eq!(doc.status(2), Status::Saving);
        assert!(matches!(
            doc.ended(first, WriteEnd::Wrote),
            Taken::Ours { .. }
        ));
        assert_eq!(doc.disk(), Disk::Holds(2));
        assert_eq!(doc.ended(first, WriteEnd::Failed), Taken::Ignored);
        assert_eq!(doc.ended(WriteId::fresh(), WriteEnd::Wrote), Taken::Ignored);
        assert_eq!(doc.status(2), Status::Saved);
    }

    #[test]
    fn a_save_for_leaving_waits_for_a_write_started_after_it() {
        let mut doc = DocSaves::read(0_u32);
        let request = SaveRequest::fresh();
        let (own, later) = (WriteId::fresh(), WriteId::fresh());
        doc.started(own, 1);
        doc.for_leaving(request, own);
        // The same revision saved once more while the save for leaving runs.
        doc.started(later, 1);
        doc.ended(own, WriteEnd::Wrote);
        assert_eq!(
            doc.leave_state(request, 1),
            SaveState::Running,
            "a write of the document is still under way"
        );
        doc.ended(later, WriteEnd::Wrote);
        assert_eq!(doc.leave_state(request, 1), SaveState::Saved);
    }

    #[test]
    fn a_second_end_of_a_write_that_waits_to_be_folded_changes_nothing() {
        let mut doc = DocSaves::read(0_u32);
        let (first, second) = (WriteId::fresh(), WriteId::fresh());
        doc.started(first, 1);
        doc.started(second, 2);
        assert!(matches!(
            doc.ended(second, WriteEnd::Failed),
            Taken::Ours { .. }
        ));
        // The first is still under way, so the failed second waits in the list; a second
        // report of its end, however it reads, is not its end.
        assert_eq!(doc.ended(second, WriteEnd::Wrote), Taken::Ignored);
        assert_eq!(doc.ended(second, WriteEnd::Lost), Taken::Ignored);
        doc.ended(first, WriteEnd::Failed);
        assert_eq!(doc.disk(), Disk::Holds(0), "neither write wrote");
        assert_eq!(doc.status(0), Status::Saved);
        assert_eq!(doc.status(2), Status::Unsaved);
    }

    #[test]
    fn a_lost_result_leaves_the_disk_unknown_until_a_write_works() {
        let mut doc = DocSaves::read(0_u32);
        let first = WriteId::fresh();
        doc.started(first, 0);
        doc.ended(first, WriteEnd::Lost);
        assert_eq!(doc.status(0), Status::Unsaved);
        let second = WriteId::fresh();
        doc.started(second, 0);
        doc.ended(second, WriteEnd::Wrote);
        assert_eq!(doc.status(0), Status::Saved);
    }

    #[test]
    fn a_document_not_on_disk_is_unsaved() {
        let doc = DocSaves::<u32>::unwritten();
        assert_eq!(doc.status(0), Status::Unsaved);
    }
}
