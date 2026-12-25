//! The registry of a run: the blocks of the engine and the project's own, each read from the
//! files the core pinned, compiled and put through its acceptance check.
//!
//! A project describes a block in one of two forms: a formula in one file (`<id>.toml`), or a
//! description (`<id>.block.json`) with the source of a formula or a script beside it, which
//! `easylabs-blocks` loads. Both end in the same registry and are held to the same check.
//!
//! An order names the files of a block inside the project, or inside the folder of a run: a
//! run that is continued, evaluated or tried out is computed with its copies, never with
//! what the project holds by then. A file is held to its checksum before anything of it is
//! compiled.

use crate::{
    codes,
    failure::{coded, failure, guarded},
};
use easylabs_api::{
    Block, BlockError, BlockKind, BlockSpec, CheckReport, CheckSettings, GradientCheck,
    InputSource, Ops, OpsError, ParamKind, ParamSpec, Registry, Source, SourceFault, TARGET,
    ValueCheck, check_block,
};
use easylabs_blocks::{
    BLOCKS_FOLDER, BlockManifest, BlockState, BlocksError, CancelSignal, LoadedBlock,
    MANIFEST_SUFFIX, ParamFile, ProjectBlocks, SourceLanguage, Trust, check_own_id, load_blocks,
    load_project,
};
use easylabs_core::{
    Failure, block_limits, described_twice, is_description, not_allowed,
    project_blocks::BlockFile,
    protocol::{
        BlockRef, BlockSummary, BlockVerdict, GradientVerdict, ParamSummary, PortSummary,
        ValueVerdict,
    },
};
use easylabs_engine::{BurnEngine, standard_registry};
use easylabs_ir::{
    BlockId, DType, DeviceChoice, Dim, Graph, Limits, TensorType, read_verified, resolve_in_project,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

/// The blocks of the engine.
pub(crate) fn engine_registry() -> Result<Registry, Failure> {
    standard_registry().map_err(|error| coded(error.code(), &error))
}

/// `refused`, which is about the block `id`, at the first node of `graph` that uses it.
fn at_user(graph: &Graph, id: &BlockId, refused: Failure) -> Failure {
    let user = graph.nodes.iter().find(|node| node.block == *id);
    Failure {
        node: user.map(|node| node.id.clone()),
        ..refused
    }
}

/// The registry with the blocks of the engine and every block of `references`, whose files
/// are inside `project`. A project block that cannot be used is a failure that names it, at
/// the first node of `graph` that uses it.
pub(crate) fn run_registry(
    project: &Path,
    references: &[BlockRef],
    graph: &Graph,
    limits: &Limits,
    engine: &BurnEngine,
) -> Result<Registry, Failure> {
    let mut registry = engine_registry()?;
    let (described, formulas): (Vec<&BlockRef>, Vec<&BlockRef>) = references
        .iter()
        .partition(|reference| is_description(&reference.file));
    for reference in formulas {
        enter_formula(project, reference, limits, engine, &mut registry)
            .map_err(|refused| at_user(graph, &reference.id, refused))?;
    }
    let mut places: BTreeMap<PathBuf, Vec<&BlockRef>> = BTreeMap::new();
    for reference in described {
        let place = place_of(project, reference, limits)
            .map_err(|refused| at_user(graph, &reference.id, refused))?;
        places.entry(place).or_default().push(reference);
    }
    for (place, references) in places {
        register_described(
            project,
            &place,
            &references,
            graph,
            limits,
            engine,
            &mut registry,
        )?;
    }
    Ok(registry)
}

/// Compiles and checks the formula in the file `reference` of `project` and enters it into
/// `registry`.
fn enter_formula(
    project: &Path,
    reference: &BlockRef,
    limits: &Limits,
    engine: &BurnEngine,
    registry: &mut Registry,
) -> Result<(), Failure> {
    let file = read_formula(project, reference, limits)?;
    let (block, report) =
        compile_formula(&file, limits, engine).map_err(|refused| refused.failure)?;
    usable(&reference.id, &verdict(file.kind.block_kind(), &report))?;
    registry
        .register(block)
        .map_err(|error| coded(error.code(), &format!("{}: {error}", reference.file)))?;
    Ok(())
}

/// The refusal of a block `id` whose `verdict` does not let it be used.
fn usable(id: &BlockId, verdict: &BlockVerdict) -> Result<(), Failure> {
    match verdict {
        BlockVerdict::GradientUnchecked => Err(unusable(
            id,
            BlockState::GradientUnchecked {
                reason: String::new(),
            },
        )),
        _ => Ok(()),
    }
}

/// The failure of a block that is in `state` and so not usable, although nothing is wrong
/// with its files.
fn unusable(id: &BlockId, state: BlockState) -> Failure {
    let error = BlocksError::NotUsable {
        block: id.clone(),
        state: state.describe(),
    };
    coded(error.code(), &error)
}

/// What a check that passed showed of a block of the kind `kind`. A layer or a loss whose
/// gradient was not checked cannot be used: a wrong one would spoil the training in silence.
fn verdict(kind: BlockKind, report: &CheckReport) -> BlockVerdict {
    let derived = matches!(kind, BlockKind::Layer | BlockKind::Loss);
    let gradient = match &report.gradient {
        GradientCheck::NotRun { .. } if derived => return BlockVerdict::GradientUnchecked,
        gradient => gradient,
    };
    accepted(gradient, report.values)
}

/// The verdict of an accepted block.
fn accepted(gradient: &GradientCheck, values: ValueCheck) -> BlockVerdict {
    BlockVerdict::Accepted {
        gradient: match gradient {
            GradientCheck::Passed { points } => GradientVerdict::Passed {
                points: *points as u64,
            },
            GradientCheck::NotApplicable | GradientCheck::NotRun { .. } => {
                GradientVerdict::NotApplicable
            }
        },
        values: match values {
            ValueCheck::Reference => ValueVerdict::Reference,
            ValueCheck::Recomputed => ValueVerdict::Recomputed,
            ValueCheck::ConsistentOnly => ValueVerdict::ConsistentOnly,
        },
    }
}

// Formulas in one file.

/// Why a formula is refused, with its place in the formula if it is known, and as data.
struct Refused {
    failure: Failure,
    line: Option<u32>,
    column: Option<u32>,
    fault: Option<Box<SourceFault>>,
}

impl From<Failure> for Refused {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            line: None,
            column: None,
            fault: None,
        }
    }
}

/// Reads the block file `reference` of `project`, once it has its checksum.
fn read_formula(
    project: &Path,
    reference: &BlockRef,
    limits: &Limits,
) -> Result<BlockFile, Failure> {
    let path = resolve_in_project(project, &reference.file, limits.graph.max_text_bytes)
        .map_err(|error| coded(error.code(), &error))?;
    let bytes = read_verified(&path, &reference.sha256, None, limits.files.max_file_bytes)
        .map_err(|error| coded(error.code(), &error))?;
    let text = std::str::from_utf8(&bytes).map_err(|error| {
        failure(
            codes::BLOCK,
            format!(
                "the block file \"{}\" is not UTF-8 text: {error}",
                reference.file
            ),
        )
    })?;
    let file = BlockFile::from_toml(text, &reference.file, limits)
        .map_err(|error| coded(error.code(), &error))?;
    if file.id != reference.id {
        return Err(failure(
            codes::BLOCK,
            format!(
                "the block file \"{}\" holds the block \"{}\", the order names \"{}\"",
                reference.file, file.id, reference.id
            ),
        ));
    }
    Ok(file)
}

/// Compiles the formula of `file` and puts it through its acceptance check.
fn compile_formula(
    file: &BlockFile,
    limits: &Limits,
    engine: &BurnEngine,
) -> Result<(Block, CheckReport), Refused> {
    let formula = easylabs_formula::compile(&file.source, file.kind.block_kind(), &limits.formula)
        .map_err(|error| {
            let position = error.position();
            Refused {
                failure: failure(
                    error.code(),
                    format!("the formula of the block \"{}\": {error}", file.id),
                ),
                line: position.map(|position| position.line),
                column: position.map(|position| position.column),
                fault: Some(Box::new(error.fault())),
            }
        })?;
    let block = formula.into_block(file.id.as_str(), &file.title, &file.summary);
    let mut make_ops = |seed: u64| engine.ops(DeviceChoice::Cpu, seed);
    let checked = guarded("checking a block", || {
        Ok(check_block(
            &block,
            &mut make_ops,
            &CheckSettings::default(),
        ))
    })?;
    let report = checked.map_err(|error| {
        let (line, column) = error.position();
        Refused {
            failure: coded(error.code(), &error),
            line,
            column,
            fault: Some(Box::new(error.fault())),
        }
    })?;
    Ok((block, report))
}

// Blocks with a description.

/// The folder whose folder `blocks` holds the description `reference`: the project itself or
/// the folder of a run in it.
fn place_of(project: &Path, reference: &BlockRef, limits: &Limits) -> Result<PathBuf, Failure> {
    let name = format!("{BLOCKS_FOLDER}/{}{MANIFEST_SUFFIX}", reference.id);
    let folder = reference
        .file
        .strip_suffix(&name)
        .and_then(|folder| match folder {
            "" => Some(""),
            folder => folder.strip_suffix('/'),
        });
    match folder {
        Some("") => Ok(project.to_owned()),
        Some(folder) => resolve_in_project(project, folder, limits.graph.max_text_bytes)
            .map_err(|error| coded(error.code(), &error)),
        None => Err(failure(
            codes::BLOCK,
            format!(
                "the file \"{}\" is not the description of the block \"{}\"",
                reference.file, reference.id
            ),
        )),
    }
}

/// Loads the blocks `only` of the folder `place`, or all of them, compiled and checked on
/// the processor if the user `allowed` the project.
fn load(
    place: &Path,
    only: Option<&[BlockId]>,
    limits: &Limits,
    engine: &BurnEngine,
    allowed: bool,
) -> Result<ProjectBlocks, Failure> {
    let trust = if allowed {
        Trust::Own
    } else {
        // Without an approval nothing is compiled.
        Trust::Foreign {
            project: String::new(),
            approvals: Vec::new(),
        }
    };
    let bounds = block_limits(limits);
    let settings = CheckSettings::default();
    // The core ends this process when nobody waits for its answer any more.
    let cancel = CancelSignal::new();
    let mut make_ops =
        |seed: u64| -> Result<Box<dyn Ops>, OpsError> { engine.ops(DeviceChoice::Cpu, seed) };
    guarded("checking the blocks of the project", || {
        match only {
            Some(ids) => load_blocks(
                place,
                ids,
                &bounds,
                &trust,
                &mut make_ops,
                &settings,
                &cancel,
            ),
            None => load_project(place, &bounds, &trust, &mut make_ops, &settings, &cancel),
        }
        .map_err(|error| coded(error.code(), &error))
    })
}

/// Requires the description `reference` of `project` to be the file the core recorded.
fn check_description(project: &Path, reference: &BlockRef, limits: &Limits) -> Result<(), Failure> {
    let path = resolve_in_project(project, &reference.file, limits.graph.max_text_bytes)
        .map_err(|error| coded(error.code(), &error))?;
    read_verified(&path, &reference.sha256, None, limits.files.max_file_bytes)
        .map(drop)
        .map_err(|error| {
            let error = error.with_shown(&reference.file);
            coded(error.code(), &error)
        })
}

/// Requires the block `id` among `blocks` to be accepted.
fn accepted_block(blocks: &ProjectBlocks, id: &BlockId) -> Result<(), Failure> {
    match blocks.get(id).map(|block| &block.state) {
        Some(BlockState::Accepted { .. }) => Ok(()),
        Some(BlockState::Rejected { rejection }) => {
            let place = match (&rejection.file, rejection.line, rejection.column) {
                (Some(file), Some(line), Some(column)) => {
                    format!(" ({file}, line {line}, column {column})")
                }
                (Some(file), Some(line), None) => format!(" ({file}, line {line})"),
                _ => String::new(),
            };
            Err(failure(
                &rejection.code,
                format!("{}{place}", rejection.message),
            ))
        }
        Some(state) => Err(unusable(id, state.clone())),
        None => {
            let error = BlocksError::UnknownBlock { block: id.clone() };
            Err(coded(error.code(), &error))
        }
    }
}

/// Loads the blocks `references`, whose descriptions are in the folder `place` inside
/// `project`, and enters them into `registry`. A block that cannot be used is a failure at
/// the first node of `graph` that uses it.
fn register_described(
    project: &Path,
    place: &Path,
    references: &[&BlockRef],
    graph: &Graph,
    limits: &Limits,
    engine: &BurnEngine,
    registry: &mut Registry,
) -> Result<(), Failure> {
    // Before anything is compiled: the description has its checksum, and it states that of
    // the source, which loading compares.
    for reference in references {
        check_description(project, reference, limits)
            .map_err(|refused| at_user(graph, &reference.id, refused))?;
    }
    let ids: Vec<BlockId> = references
        .iter()
        .map(|reference| reference.id.clone())
        .collect();
    let blocks = load(place, Some(&ids), limits, engine, true)?;
    for id in &ids {
        accepted_block(&blocks, id).map_err(|refused| at_user(graph, id, refused))?;
    }
    let report = blocks.register_into(registry);
    if let Some((id, error)) = report.refused.first() {
        return Err(at_user(graph, id, coded(error.code(), error)));
    }
    check_loaded(&blocks, &ids, references, graph, registry)
}

/// Requires the blocks `ids` of `blocks`, as `registry` holds them now, to be the ones
/// `references` name, also if a file changed since its checksum was looked at.
fn check_loaded(
    blocks: &ProjectBlocks,
    ids: &[BlockId],
    references: &[&BlockRef],
    graph: &Graph,
    registry: &Registry,
) -> Result<(), Failure> {
    let sources = blocks
        .run_sources(registry, ids)
        .map_err(|error| coded(error.code(), &error))?;
    for reference in references {
        let found = sources.iter().find(|source| source.id == reference.id);
        if found.is_none_or(|source| source.description_sha256 != reference.sha256) {
            let changed = failure(
                codes::COPY_CHANGED,
                format!(
                    "the description \"{}\" is not the file the core recorded",
                    reference.file
                ),
            );
            return Err(at_user(graph, &reference.id, changed));
        }
    }
    Ok(())
}

// Listing.

/// Every block of `project`: the formulas in one file `references`, then the blocks with a
/// description, each with its state. They are compiled only if the user `allowed` the
/// project; otherwise they are only read. A block that cannot be used is listed with the
/// reason, and keeps no other from being listed.
pub(crate) fn project_blocks(
    project: &Path,
    references: &[BlockRef],
    limits: &Limits,
    engine: &BurnEngine,
    allowed: bool,
) -> Result<Vec<BlockSummary>, Failure> {
    let mut blocks: Vec<BlockSummary> = references
        .iter()
        .map(|reference| formula_summary(project, reference, limits, engine, allowed))
        .collect();
    let described = load(project, None, limits, engine, allowed)?;
    blocks.extend(described.blocks().iter().map(described_summary));
    // An id both forms describe names neither.
    let mut seen = BTreeSet::new();
    let twice: BTreeSet<BlockId> = blocks
        .iter()
        .filter(|block| !seen.insert(block.id.clone()))
        .map(|block| block.id.clone())
        .collect();
    for block in &mut blocks {
        if twice.contains(&block.id) {
            let error = described_twice(&block.id);
            block.problem = Some(coded(error.code(), &error));
            block.fault = None;
            block.verdict = rejected(block.file.clone());
        }
    }
    Ok(blocks)
}

/// The verdict of a block refused for a fault without a known place in `file`.
fn rejected(file: Option<String>) -> BlockVerdict {
    BlockVerdict::Rejected {
        file,
        line: None,
        column: None,
    }
}

/// The summary of the formula in one file `reference`.
fn formula_summary(
    project: &Path,
    reference: &BlockRef,
    limits: &Limits,
    engine: &BurnEngine,
    allowed: bool,
) -> BlockSummary {
    let mut listed = BlockSummary {
        id: reference.id.clone(),
        kind: String::new(),
        title: reference.id.to_string(),
        summary: String::new(),
        source: "formula".to_owned(),
        file: Some(reference.file.clone()),
        origin: None,
        inputs: Vec::new(),
        outputs: Vec::new(),
        verdict: rejected(Some(reference.file.clone())),
        params: Vec::new(),
        refuses_tokens: false,
        fault: None,
        problem: None,
    };
    let file = match read_formula(project, reference, limits) {
        Ok(file) => file,
        Err(failure) => {
            listed.problem = Some(failure);
            return listed;
        }
    };
    listed.kind = file.kind.block_kind().to_string();
    listed.title.clone_from(&file.title);
    listed.summary.clone_from(&file.summary);
    // Before the approval is asked: nobody should have to decide on a block that can never be
    // used.
    if let Err(error) = check_own_id(&reference.id) {
        listed.problem = Some(coded(error.code(), &error));
        return listed;
    }
    if !allowed {
        let error = not_allowed(&reference.id);
        listed.verdict = BlockVerdict::NotAllowed;
        listed.problem = Some(coded(error.code(), &error));
        return listed;
    }
    match compile_formula(&file, limits, engine) {
        Ok((block, report)) => {
            let verdict = verdict(file.kind.block_kind(), &report);
            BlockSummary {
                problem: usable(&reference.id, &verdict).err(),
                verdict,
                ..block_summary(&block, listed.file)
            }
        }
        Err(refused) => {
            listed.verdict = BlockVerdict::Rejected {
                file: listed.file.clone(),
                line: refused.line,
                column: refused.column,
            };
            listed.fault = refused.fault.map(|fault| (*fault).into());
            listed.problem = Some(refused.failure);
            listed
        }
    }
}

/// The summary of a block with a description, as it was loaded.
fn described_summary(loaded: &LoadedBlock) -> BlockSummary {
    let file = loaded
        .source_file
        .clone()
        .unwrap_or_else(|| loaded.manifest_file.clone());
    let mut listed = match (loaded.block(), &loaded.manifest) {
        (Some(block), _) => block_summary(&block, Some(file)),
        (None, Some(manifest)) => summary(&spec_of(manifest), Some(file)),
        (None, None) => BlockSummary {
            title: loaded.id.to_string(),
            kind: String::new(),
            ..summary(
                &BlockSpec::native(loaded.id.as_str(), BlockKind::Layer, "", ""),
                Some(file),
            )
        },
    };
    // The id is that of the file, also if the description states another one.
    listed.id = loaded.id.clone();
    if let Some(manifest) = &loaded.manifest {
        listed.source = match manifest.source.language {
            SourceLanguage::Formula => "formula",
            SourceLanguage::Script => "script",
        }
        .to_owned();
    }
    (listed.verdict, listed.problem) = match &loaded.state {
        BlockState::Accepted { gradient, values } => (accepted(gradient, *values), None),
        BlockState::GradientUnchecked { .. } => (
            BlockVerdict::GradientUnchecked,
            Some(unusable(&loaded.id, loaded.state.clone())),
        ),
        BlockState::Draft { .. } => {
            let error = not_allowed(&loaded.id);
            (BlockVerdict::NotAllowed, Some(coded(error.code(), &error)))
        }
        BlockState::Rejected { rejection } => (
            BlockVerdict::Rejected {
                file: rejection.file.clone(),
                line: rejection.line,
                column: rejection.column,
            },
            Some(failure(&rejection.code, &rejection.message)),
        ),
    };
    if let BlockState::Rejected { rejection } = &loaded.state {
        listed.fault = rejection.fault.clone().map(Into::into);
    }
    listed
}

/// What the description `manifest` says of a block that did not compile.
fn spec_of(manifest: &BlockManifest) -> BlockSpec {
    BlockSpec {
        params: manifest.params.iter().map(ParamFile::to_spec).collect(),
        inputs: manifest
            .inputs
            .iter()
            .map(|input| easylabs_api::InputSpec {
                name: input.name.clone(),
                summary: input.summary.clone(),
                source: input.from,
            })
            .collect(),
        outputs: manifest
            .outputs
            .iter()
            .map(|output| easylabs_api::OutputSpec::new(&output.name, &output.summary))
            .collect(),
        origin: manifest.origin.as_ref().map(|origin| origin.block.clone()),
        ..BlockSpec::native(
            manifest.id.as_str(),
            manifest.kind,
            &manifest.title,
            &manifest.summary,
        )
    }
}

/// The summary of `block`, which compiled, as [`summary`] gives it, and whether it is a loss
/// no run can train with.
pub(crate) fn block_summary(block: &Block, file: Option<String>) -> BlockSummary {
    BlockSummary {
        refuses_tokens: refuses_tokens(block),
        ..summary(&block.spec, file)
    }
}

/// Whether `block` is a loss that does not take the numbers of tokens as its target, which
/// is what every dataset gives.
///
/// The loss is asked as a run asks it, for a model that scores every token at every position,
/// but with lengths nobody knows yet. So only a refusal of the target counts, which is how a
/// formula, and a script without `accepts`, refuse its type. What a script says in its own
/// `accepts` may be about the lengths, and a loss with a setting that has to be stated cannot
/// be asked: both are left to the start of the run.
fn refuses_tokens(block: &Block) -> bool {
    if block.spec.kind != BlockKind::Loss {
        return false;
    }
    let Ok(loss) = block.build_loss(&BTreeMap::new()) else {
        return false;
    };
    let lengths = |names: &[&str]| -> Vec<Dim> {
        names
            .iter()
            .map(|name| Dim::Symbol((*name).to_owned()))
            .collect()
    };
    let scores = TensorType {
        dtype: DType::F32,
        shape: lengths(&["batch", "length", "vocab"]),
    };
    let answers = TensorType {
        dtype: DType::I64,
        shape: lengths(&["batch", "length"]),
    };
    matches!(
        loss.accepts(&scores, &answers),
        Err(BlockError::Input { input, .. }) if input == TARGET
    )
}

/// The summary of a block that is described by `spec` and usable, read from `file` if it is a
/// block of the project; the verdict is that of a block of the engine.
fn summary(spec: &BlockSpec, file: Option<String>) -> BlockSummary {
    BlockSummary {
        id: spec.id.clone(),
        kind: spec.kind.to_string(),
        title: spec.title.clone(),
        summary: spec.summary.clone(),
        source: match spec.source {
            Source::Native => "native",
            Source::Formula(_) => "formula",
            Source::Script(_) => "script",
        }
        .to_owned(),
        file,
        origin: spec.origin.clone(),
        inputs: spec
            .inputs
            .iter()
            .map(|input| PortSummary {
                name: input.name.clone(),
                summary: input.summary.clone(),
                from_batch: input.source == InputSource::Batch,
            })
            .collect(),
        outputs: spec
            .outputs
            .iter()
            .map(|output| PortSummary {
                name: output.name.clone(),
                summary: output.summary.clone(),
                from_batch: false,
            })
            .collect(),
        verdict: BlockVerdict::BuiltIn,
        params: spec.params.iter().map(param_summary).collect(),
        refuses_tokens: false,
        fault: None,
        problem: None,
    }
}

fn param_summary(param: &ParamSpec) -> ParamSummary {
    ParamSummary {
        name: param.name.clone(),
        kind: match param.kind {
            ParamKind::Int => "int",
            ParamKind::Float => "float",
            ParamKind::Bool => "bool",
            ParamKind::Text => "text",
        }
        .to_owned(),
        default: param.default.clone(),
        summary: param.summary.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_blocks::{NewBlock, create_block};
    use easylabs_ir::{Hardware, Node, NodeId, SCHEMA_VERSION, SafetyProfile, fingerprint};
    use std::fs;

    /// A folder of its own for one test, removed again when the test ends in any way.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let folder = std::env::temp_dir().join(format!(
                "easylabs-worker-blocks-{name}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder).unwrap();
            // As the core hands it over.
            Self(fs::canonicalize(&folder).unwrap())
        }

        /// The reference to `file`, as an order names it with the checksum it has now.
        fn reference(&self, id: &str, file: &str) -> BlockRef {
            BlockRef {
                id: BlockId::new(id),
                file: file.to_owned(),
                sha256: fingerprint(&fs::read(self.0.join(file)).unwrap()),
            }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn limits() -> Limits {
        SafetyProfile::Learning.limits(&Hardware { memory_mib: 16_384 })
    }

    /// A graph whose node `act` uses the block `id`.
    fn using(id: &str) -> Graph {
        Graph {
            schema_version: SCHEMA_VERSION,
            name: "test".to_owned(),
            nodes: vec![Node {
                id: NodeId::new("act"),
                block: BlockId::new(id),
                inputs: BTreeMap::new(),
                params: BTreeMap::new(),
            }],
            outputs: Vec::new(),
        }
    }

    /// A description can change after its checksum was looked at and before it is compiled.
    #[test]
    fn a_description_that_changes_while_it_is_loaded_is_refused_at_its_node() {
        let folder = Folder::new("changed");
        let limits = limits();
        let block = NewBlock {
            id: BlockId::new("my.double"),
            kind: BlockKind::Layer,
            title: "Double".to_owned(),
            summary: "Doubles its input.".to_owned(),
            language: SourceLanguage::Formula,
            source: "x * 2".to_owned(),
            params: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            example: None,
        };
        create_block(&folder.0, &block, &block_limits(&limits), &Registry::new()).unwrap();
        let engine = BurnEngine::new();
        let ids = [block.id.clone()];
        let blocks = load(&folder.0, Some(&ids), &limits, &engine, true).unwrap();
        let mut registry = engine_registry().unwrap();
        assert!(blocks.register_into(&mut registry).refused.is_empty());
        let graph = using("my.double");

        let named = folder.reference("my.double", "blocks/my.double.block.json");
        check_loaded(&blocks, &ids, &[&named], &graph, &registry).unwrap();
        let other = BlockRef {
            sha256: "0".repeat(64),
            ..named
        };
        let refused = check_loaded(&blocks, &ids, &[&other], &graph, &registry).unwrap_err();
        assert_eq!(refused.code, codes::COPY_CHANGED, "{refused}");
        assert!(
            refused.message.contains("my.double.block.json"),
            "{refused}"
        );
        assert_eq!(refused.node, Some(NodeId::new("act")));
    }

    /// A run made before such ids were refused keeps its copy and is computed with it.
    #[test]
    fn the_copy_of_a_run_may_have_an_id_that_a_new_block_may_not() {
        let folder = Folder::new("old-run");
        let file = "runs/run-1/blocks/std.mine.toml";
        let path = folder.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(
            &path,
            "schema_version = 1\nid = \"std.mine\"\nkind = \"layer\"\ntitle = \"Mine\"\n\
             summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
        )
        .unwrap();
        let registry = run_registry(
            &folder.0,
            &[folder.reference("std.mine", file)],
            &using("std.mine"),
            &limits(),
            &BurnEngine::new(),
        )
        .unwrap();
        assert!(registry.get(&BlockId::new("std.mine")).is_some());
    }
}
