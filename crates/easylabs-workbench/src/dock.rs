//! The arrangement of the panes of an area: a tree of splits and tab groups.

use crate::{Area, Arrangement, WbError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A pane of the window. Each belongs to one area.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaneKind {
    /// Design: the graph editor.
    Graph,
    /// Design: the inspector of the node in focus.
    Inspector,
    /// Design: the source of a block.
    Source,
    /// Design: the nodes as a list in the order they run (experts).
    Outline,
    /// Design: the search for blocks to add.
    BlockSearch,
    /// Train: the loss curve.
    LossChart,
    /// Train: the running and recent jobs.
    JobList,
    /// Train: the recipe.
    RecipeForm,
    /// Compare: the table of runs.
    RunTable,
    /// Compare: the curves of the chosen runs.
    RunCurves,
    /// Compare: the differences between the chosen runs.
    RunDiff,
    /// Data: the datasets.
    DatasetList,
    /// Data: one dataset.
    DatasetDetail,
    /// Library: the blocks.
    BlockList,
    /// Library: one block.
    BlockDetail,
    /// Start: the templates.
    Templates,
    /// Start: the recent projects.
    Recent,
}

impl PaneKind {
    /// Every pane.
    pub const ALL: [PaneKind; 17] = [
        Self::Graph,
        Self::Inspector,
        Self::Source,
        Self::Outline,
        Self::BlockSearch,
        Self::LossChart,
        Self::JobList,
        Self::RecipeForm,
        Self::RunTable,
        Self::RunCurves,
        Self::RunDiff,
        Self::DatasetList,
        Self::DatasetDetail,
        Self::BlockList,
        Self::BlockDetail,
        Self::Templates,
        Self::Recent,
    ];

    /// The area the pane belongs to.
    pub const fn area(self) -> Area {
        match self {
            Self::Graph | Self::Inspector | Self::Source | Self::Outline | Self::BlockSearch => {
                Area::Design
            }
            Self::LossChart | Self::JobList | Self::RecipeForm => Area::Train,
            Self::RunTable | Self::RunCurves | Self::RunDiff => Area::Compare,
            Self::DatasetList | Self::DatasetDetail => Area::Data,
            Self::BlockList | Self::BlockDetail => Area::Library,
            Self::Templates | Self::Recent => Area::Start,
        }
    }

    /// The name of the pane as written in files: `graph`, `block_search`, …
    pub const fn name(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Inspector => "inspector",
            Self::Source => "source",
            Self::Outline => "outline",
            Self::BlockSearch => "block_search",
            Self::LossChart => "loss_chart",
            Self::JobList => "job_list",
            Self::RecipeForm => "recipe_form",
            Self::RunTable => "run_table",
            Self::RunCurves => "run_curves",
            Self::RunDiff => "run_diff",
            Self::DatasetList => "dataset_list",
            Self::DatasetDetail => "dataset_detail",
            Self::BlockList => "block_list",
            Self::BlockDetail => "block_detail",
            Self::Templates => "templates",
            Self::Recent => "recent",
        }
    }
}

/// The direction in which a split places its parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitDir {
    /// Side by side.
    Horizontal,
    /// One above the other.
    Vertical,
}

/// The arrangement of the panes of one area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum DockLayout {
    /// One pane.
    Pane(PaneKind),
    /// Parts next to each other; each with its share of the space (any positive numbers,
    /// taken relative to their sum).
    Split {
        /// The direction.
        dir: SplitDir,
        /// The parts and their shares.
        children: Vec<(DockLayout, f32)>,
    },
    /// Parts in tabs, one shown at a time.
    Tabs {
        /// The parts.
        children: Vec<DockLayout>,
        /// The tab shown, counted from 0.
        active: usize,
    },
}

impl DockLayout {
    /// Checks the form: every pane at most once, every share a positive number, no empty
    /// group, the shown tab exists.
    pub fn validate(&self) -> Result<(), WbError> {
        let mut seen = BTreeSet::new();
        self.check(&mut seen)
    }

    /// Like [`validate`](Self::validate), and every pane belongs to `area`.
    pub fn validate_for(&self, area: Area) -> Result<(), WbError> {
        self.validate()?;
        match self.panes().into_iter().find(|pane| pane.area() != area) {
            Some(pane) => Err(WbError::LayoutForeignPane {
                pane: pane.name(),
                area: area.name(),
            }),
            None => Ok(()),
        }
    }

    /// Every pane in the arrangement, in the order of the tree.
    pub fn panes(&self) -> Vec<PaneKind> {
        let mut found = Vec::new();
        self.collect(&mut found);
        found
    }

    /// The arrangement an area starts with.
    ///
    /// Simple: the main pane large, the helpers beside it, nothing an expert alone needs.
    /// Expert: the same, plus the panes for experts (the outline of the graph).
    pub fn default_for(area: Area, arrangement: Arrangement) -> DockLayout {
        use DockLayout::Pane;
        use PaneKind as P;
        let expert = arrangement == Arrangement::Expert;
        match area {
            Area::Start => split(
                SplitDir::Horizontal,
                vec![(Pane(P::Templates), 2.0), (Pane(P::Recent), 1.0)],
            ),
            Area::Design => {
                let mut side = vec![Pane(P::Inspector), Pane(P::Source)];
                if expert {
                    side.push(Pane(P::Outline));
                }
                split(
                    SplitDir::Horizontal,
                    vec![
                        // Wide enough for the names of the blocks in the window as it opens the
                        // first time.
                        (Pane(P::BlockSearch), 1.3),
                        (Pane(P::Graph), 4.0),
                        (tabs(side), 1.95),
                    ],
                )
            }
            Area::Data => split(
                SplitDir::Horizontal,
                vec![(Pane(P::DatasetList), 1.0), (Pane(P::DatasetDetail), 2.0)],
            ),
            Area::Train => split(
                SplitDir::Horizontal,
                vec![
                    (Pane(P::RecipeForm), 1.0),
                    (
                        split(
                            SplitDir::Vertical,
                            vec![(Pane(P::LossChart), 2.0), (Pane(P::JobList), 1.0)],
                        ),
                        2.0,
                    ),
                ],
            ),
            Area::Compare => split(
                SplitDir::Vertical,
                vec![
                    (Pane(P::RunTable), 1.0),
                    (
                        split(
                            SplitDir::Horizontal,
                            vec![(Pane(P::RunCurves), 1.0), (Pane(P::RunDiff), 1.0)],
                        ),
                        2.0,
                    ),
                ],
            ),
            Area::Library => split(
                SplitDir::Horizontal,
                vec![
                    // Wide enough for the names of its three parts beside each other, also with a
                    // scroll bar.
                    (Pane(P::BlockList), 1.25),
                    (Pane(P::BlockDetail), 2.0),
                ],
            ),
        }
    }

    fn check(&self, seen: &mut BTreeSet<PaneKind>) -> Result<(), WbError> {
        match self {
            Self::Pane(kind) => {
                if seen.insert(*kind) {
                    Ok(())
                } else {
                    Err(WbError::LayoutDuplicatePane { pane: kind.name() })
                }
            }
            Self::Split { children, .. } => {
                if children.is_empty() {
                    return Err(WbError::LayoutEmpty);
                }
                for (child, share) in children {
                    if !(share.is_finite() && *share > 0.0) {
                        return Err(WbError::LayoutShare { share: *share });
                    }
                    child.check(seen)?;
                }
                Ok(())
            }
            Self::Tabs { children, active } => {
                if children.is_empty() {
                    return Err(WbError::LayoutEmpty);
                }
                if *active >= children.len() {
                    return Err(WbError::LayoutActiveTab {
                        active: *active,
                        tabs: children.len(),
                    });
                }
                children.iter().try_for_each(|child| child.check(seen))
            }
        }
    }

    fn collect(&self, found: &mut Vec<PaneKind>) {
        match self {
            Self::Pane(kind) => found.push(*kind),
            Self::Split { children, .. } => {
                children.iter().for_each(|(child, _)| child.collect(found));
            }
            Self::Tabs { children, .. } => children.iter().for_each(|child| child.collect(found)),
        }
    }
}

fn split(dir: SplitDir, children: Vec<(DockLayout, f32)>) -> DockLayout {
    DockLayout::Split { dir, children }
}

fn tabs(children: Vec<DockLayout>) -> DockLayout {
    DockLayout::Tabs {
        children,
        active: 0,
    }
}
