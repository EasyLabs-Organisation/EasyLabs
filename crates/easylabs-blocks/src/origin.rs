//! Whether a variant comes from the block its description names, and how far it is from
//! its starting point.
//!
//! The description of a variant and the copy of its starting point are files of the
//! project, so whoever made the project wrote both and can let them say anything. What they
//! say about a block is confirmed only by the source that block really has: in the registry
//! of the program, or, for a block of the same project, in its own source file.

use crate::{
    BlockLimits, BlockManifest, OriginFile, OriginKind, Original, ParamFile, Replicas, SourceDiff,
    paths::Folder,
};
use easylabs_api::Registry;
use std::collections::BTreeSet;

/// Where the block a variant names was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OriginPlace {
    /// In the registry the caller passed, or, for a native block, as its replica.
    Registry,
    /// In the same project. That block came with the project too, so this says nothing
    /// about a block that ships with EasyLabs.
    Project,
}

/// Why the origin of a variant is not confirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OriginDoubt {
    /// Neither the registry nor the project has a block with this id that can be read, or
    /// the block is native and has no replica.
    Unknown,
    /// The block with this id is something else here: its source, language or kind is not
    /// that of the starting point. It may have changed since the variant was made, or the
    /// description is not true.
    OtherSource,
    /// The variant is a script that was made from a formula; the two texts cannot be
    /// compared.
    Converted,
}

/// What came of holding the starting point of a variant to the block its description
/// names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OriginCheck {
    /// The starting point is the source of that block, byte for byte, in the same language
    /// and for the same kind.
    Confirmed {
        /// Where that block was found.
        place: OriginPlace,
        /// The parameters whose type, default or range is not that of the block, or that
        /// only one of the two has, ordered by name. They decide what a script computes as
        /// much as its source does.
        other_params: Vec<String>,
    },
    /// Nothing here shows that the variant comes from the block it names.
    NotConfirmed {
        /// Why.
        reason: OriginDoubt,
    },
}

impl OriginCheck {
    /// The result in a few words, for messages.
    pub fn describe(&self) -> &'static str {
        match self {
            Self::Confirmed {
                place: OriginPlace::Registry,
                ..
            } => "the starting point is the source of the block it names",
            Self::Confirmed {
                place: OriginPlace::Project,
                ..
            } => "the starting point is the source of another block of this project",
            Self::NotConfirmed {
                reason: OriginDoubt::Unknown,
            } => "origin not confirmed: the block it names is not known here",
            Self::NotConfirmed {
                reason: OriginDoubt::OtherSource,
            } => "origin not confirmed: the block it names is something else here",
            Self::NotConfirmed {
                reason: OriginDoubt::Converted,
            } => "origin not confirmed: a script made from a formula cannot be compared with it",
        }
    }
}

/// A variant compared with its starting point.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantDiff {
    /// What changed in the source since the starting point. The starting point is a file of
    /// the project: "unchanged" here means "as it was when the project got the variant",
    /// not "like the block it names".
    pub diff: SourceDiff,
    /// Whether the starting point is the source of the block the variant names.
    pub origin: OriginCheck,
}

impl VariantDiff {
    /// Whether the variant still is the block it names: the same source, language and
    /// kind, and the same parameters. Only then may a person be told that nothing was
    /// changed.
    pub fn is_original(&self) -> bool {
        self.diff.is_unchanged()
            && matches!(
                &self.origin,
                OriginCheck::Confirmed { other_params, .. } if other_params.is_empty()
            )
    }
}

/// Holds the starting point `start` of the variant described by `manifest` to the block its
/// `origin` names: the one of `known` with this id (its replica in `replicas` if it is
/// native), or else the one of the project.
pub(crate) fn check_origin(
    folder: &Folder,
    manifest: &BlockManifest,
    origin: &OriginFile,
    start: &str,
    limits: &BlockLimits,
    (known, replicas): (&Registry, &Replicas),
) -> OriginCheck {
    let not_confirmed = |reason| OriginCheck::NotConfirmed { reason };
    if origin.how == OriginKind::Converted {
        return not_confirmed(OriginDoubt::Converted);
    }
    let (place, original) = match known.get(&origin.block) {
        Some(block) => {
            let version = &origin.version;
            let original = Original::from_block(block, version).ok().or_else(|| {
                let replica = replicas.get(&origin.block)?;
                Original::from_replica(block, replica, version).ok()
            });
            (OriginPlace::Registry, original)
        }
        None => (
            OriginPlace::Project,
            Original::from_folder(folder, &origin.block, limits).ok(),
        ),
    };
    let Some(original) = original else {
        return not_confirmed(OriginDoubt::Unknown);
    };
    let same = original.source == start
        && original.language == manifest.source.language
        && original.kind == manifest.kind;
    if !same {
        return not_confirmed(OriginDoubt::OtherSource);
    }
    OriginCheck::Confirmed {
        place,
        other_params: other_params(&manifest.params, &original.params),
    }
}

/// The names of the parameters that differ between `now` and `original` in more than their
/// words, ordered by name.
fn other_params(now: &[ParamFile], original: &[ParamFile]) -> Vec<String> {
    let names: BTreeSet<&str> = now
        .iter()
        .chain(original)
        .map(|param| param.name.as_str())
        .collect();
    let find = |params: &[ParamFile], name: &str| {
        params
            .iter()
            .find(|param| param.name == name)
            .map(|param| (param.kind, param.default.clone(), param.range))
    };
    names
        .into_iter()
        .filter(|name| find(now, name) != find(original, name))
        .map(str::to_owned)
        .collect()
}
