//! What became of each block of a project when it was loaded, as data for a user
//! interface, and how far a project from elsewhere is trusted.

use crate::{BlockManifest, Rejection, build::CompiledBlock};
use easylabs_api::{Block, GradientCheck};
use easylabs_ir::{BlockId, fingerprint};

/// What sets the bytes an approval fingerprint is taken of apart from any other use of the
/// same hash.
const APPROVAL_DOMAIN: &[u8] = b"easylabs-blocks approval 1\n";

/// The fingerprint an approval names: the SHA-256 of the exact bytes of the description
/// file and of the source file of a block, each preceded by its length, so that no two
/// pairs of files share one.
///
/// Everything that decides what a block computes is in these two files: the kind, the
/// parameters, the ports and the example of the acceptance check in the description, the
/// code in the source. A change of a single byte in either ends the approval.
pub fn approval_fingerprint(description: &[u8], source: &[u8]) -> String {
    let mut bytes =
        Vec::with_capacity(APPROVAL_DOMAIN.len() + 16 + description.len() + source.len());
    bytes.extend_from_slice(APPROVAL_DOMAIN);
    for part in [description, source] {
        bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
        bytes.extend_from_slice(part);
    }
    fingerprint(&bytes)
}

/// A block the caller allows to run, bound to one project and to the exact bytes of the
/// description and the source the person looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    /// The key the application gave the project: chosen and kept outside the project
    /// folder, never read from it. An approval only counts for a load under the same key.
    pub project: String,
    /// The block.
    pub block: BlockId,
    /// The [`approval_fingerprint`] of the description and the source. A block whose files
    /// have another one is not covered.
    pub fingerprint: String,
}

impl Approval {
    /// The approval of `block` as it was loaded, for the project with the key `project`;
    /// `None` if its description and source were not both read and in agreement, so that
    /// there is nothing an approval could be bound to.
    pub fn of(project: &str, block: &LoadedBlock) -> Option<Self> {
        Some(Self {
            project: project.to_owned(),
            block: block.id.clone(),
            fingerprint: block.approval_fingerprint.clone()?,
        })
    }
}

/// How far the blocks of a project are trusted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// The person's own project: every block is compiled and checked. Whether a project is
    /// the person's own is for the application to decide, never for the project to say.
    Own,
    /// A project from elsewhere: every description and source is read and can be shown,
    /// but only the blocks approved for this project with the fingerprint of their current
    /// description and source are compiled and run. This holds for formulas and scripts
    /// alike.
    Foreign {
        /// The key the application gave the project; approvals for other keys are ignored.
        project: String,
        /// The approvals the caller has on record.
        approvals: Vec<Approval>,
    },
}

impl Trust {
    /// Whether the block may be compiled, or the reason it stays a draft.
    pub(crate) fn allows(&self, block: &BlockId, fingerprint: &str) -> Result<(), DraftReason> {
        let Self::Foreign { project, approvals } = self else {
            return Ok(());
        };
        let mine = approvals
            .iter()
            .filter(|approval| &approval.project == project && &approval.block == block);
        let mut outdated = None;
        for approval in mine {
            if approval.fingerprint == fingerprint {
                return Ok(());
            }
            outdated = Some(approval.fingerprint.clone());
        }
        Err(match outdated {
            Some(approved_fingerprint) => DraftReason::ApprovalOutdated {
                approved_fingerprint,
            },
            None => DraftReason::NotApproved,
        })
    }
}

/// Why a block is a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftReason {
    /// The block belongs to a project from elsewhere and is not approved for it.
    NotApproved,
    /// The block was approved for this project, but its description or source has changed
    /// since: the approval was for another fingerprint.
    ApprovalOutdated {
        /// The fingerprint the approval was for.
        approved_fingerprint: String,
    },
}

/// What the values of an accepted block were held to. "Accepted" alone does not say it, so
/// whoever shows an accepted block shows this with it.
pub use easylabs_api::ValueCheck;

/// The state of one block of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockState {
    /// Read, but neither compiled nor checked.
    Draft {
        /// Why it was not compiled.
        reason: DraftReason,
    },
    /// Compiled; shape, finiteness and determinism passed, but the gradient was not
    /// checked, because the tensor operations of the check cannot derive. A gradient flows
    /// through a layer or a loss, so such a block is not usable until an engine that can
    /// derive has checked it.
    GradientUnchecked {
        /// What the tensor operations answered.
        reason: String,
    },
    /// Passed its acceptance check; a graph or recipe can use it. Whether it computes what
    /// its title says is a question of its own, which `values` answers.
    Accepted {
        /// What became of the gradient part: passed, or not applicable to the kind.
        gradient: GradientCheck,
        /// What the values were held to. A formula, and a script without a function `reference`, is
        /// held to itself computed again ([`ValueCheck::Recomputed`]), which does not show
        /// that it computes what its author means; a user interface has to say so.
        values: ValueCheck,
    },
    /// Refused, with the fault and where it is.
    Rejected {
        /// The fault.
        rejection: Rejection,
    },
}

impl BlockState {
    /// Whether a graph, a recipe or a run may use the block: only an accepted one.
    pub fn is_usable(&self) -> bool {
        matches!(self, Self::Accepted { .. })
    }

    /// The state in a few words, for messages.
    pub fn describe(&self) -> String {
        match self {
            Self::Draft {
                reason: DraftReason::NotApproved,
            } => "a draft: it is not approved".to_owned(),
            Self::Draft {
                reason: DraftReason::ApprovalOutdated { .. },
            } => "a draft: its description or source changed after it was approved".to_owned(),
            Self::GradientUnchecked { .. } => {
                "not usable yet: its gradient is unchecked".to_owned()
            }
            Self::Accepted {
                values: ValueCheck::Reference,
                ..
            } => "accepted: its values agree with a second calculation".to_owned(),
            Self::Accepted {
                values: ValueCheck::Recomputed,
                ..
            } => "accepted: it computes what its source says; whether that is what its title \
                  says was not compared"
                .to_owned(),
            Self::Accepted {
                values: ValueCheck::ConsistentOnly,
                ..
            } => "accepted: it is consistent, but its values were not compared with anything"
                .to_owned(),
            Self::Rejected { rejection } => format!("rejected ({})", rejection.code),
        }
    }
}

/// One block of a project, as it was found.
#[derive(Debug, Clone)]
pub struct LoadedBlock {
    /// The id, taken from the name of the description file.
    pub id: BlockId,
    /// The description file, relative to the project folder: `blocks/<id>.block.json`.
    pub manifest_file: String,
    /// The SHA-256 of the description file as it was read, if it could be read.
    pub manifest_sha256: Option<String>,
    /// The description, if it could be read.
    pub manifest: Option<BlockManifest>,
    /// The source text, if the description could be read and named a readable file
    /// inside the folder `blocks`. It is there for every trust, so it can be shown.
    pub source: Option<String>,
    /// The SHA-256 of [`LoadedBlock::source`].
    pub source_sha256: Option<String>,
    /// The file [`LoadedBlock::source`] was read from, relative to the project folder:
    /// `blocks/<id>.<ext>`, or a file whose name begins so and ends in `.next` if a save
    /// wrote the description and could not give the new source its name.
    pub source_file: Option<String>,
    /// The [`approval_fingerprint`] of the description and the source as they were read, if
    /// both were read and the source has the checksum the description states. An
    /// [`Approval`] of the block names it.
    pub approval_fingerprint: Option<String>,
    /// The version of the block as it was read: the version a change of it names
    /// ([`write_source`](crate::write_source), [`block_version`](crate::block_version)).
    /// There is one if the description was read and the source was read or is missing,
    /// also if the source does not have the checksum the description states.
    pub version: Option<String>,
    /// What became of the block.
    pub state: BlockState,
    pub(crate) compiled: Option<CompiledBlock>,
}

impl LoadedBlock {
    /// A new block for a registry, for a block that compiled: accepted, or with an
    /// unchecked gradient. A registry for drafts may hold the second kind; a graph or
    /// recipe should only use accepted blocks, which
    /// [`ProjectBlocks::register_into`](crate::ProjectBlocks::register_into) enters.
    pub fn block(&self) -> Option<Block> {
        self.compiled
            .as_ref()
            .and_then(|compiled| compiled.block().ok())
    }
}
