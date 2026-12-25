//! The commands about blocks: the list with the state of each, the source of one block of a
//! project with its difference to the original, new blocks made, variants made and discarded,
//! and sources an editor changed taken over.

use crate::{
    args::Invocation,
    commands::{project, shown, tell_left_over, typed_project},
};
use easylabs_core::{
    BlockRequest, Core, CoreError, LineChange, OriginCheck, OriginDoubt, Project, STARTING_KINDS,
    clean_text,
    protocol::{BlockSummary, BlockVerdict, GradientVerdict, ValueVerdict},
};
use easylabs_ir::BlockId;

/// The block the argument `--block` names.
fn named(invocation: &Invocation) -> BlockId {
    BlockId::new(invocation.text("block", ""))
}

/// Lists the blocks a project can use, or those of the engine without one.
pub fn list(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = match invocation.path("project") {
        Some(_) => Some(project(core, invocation)?),
        None => None,
    };
    for block in core.blocks(project.as_ref())? {
        tell(&block);
    }
    Ok(())
}

/// Writes the lines about `block`.
fn tell(block: &BlockSummary) {
    let file = block
        .file
        .as_deref()
        .map_or_else(String::new, |file| format!("  [{}]", shown(file)));
    println!(
        "{}  {}  {}{file}",
        shown(block.id.as_str()),
        shown(&block.kind),
        shown(&block.title)
    );
    if let Some(origin) = &block.origin {
        println!("    a variant of {}", shown(origin.as_str()));
    }
    if let Some(state) = state(&block.verdict) {
        println!("    {}: {state}", shown(&block.source));
    }
    if block.refuses_tokens {
        println!(
            "    no run can train with it: the right answers of a dataset are numbers of tokens; \
             a formula reads them with pick, as in -mean(pick(log_softmax(pred), target)), and a \
             script allows them with accepts"
        );
    }
    if let Some(problem) = &block.problem {
        println!(
            "    not usable, {}: {}",
            shown(&problem.code),
            shown(&problem.message)
        );
    }
}

/// The state of a block of a project in words; nothing for a block of the engine.
fn state(verdict: &BlockVerdict) -> Option<String> {
    Some(match verdict {
        BlockVerdict::BuiltIn => return None,
        BlockVerdict::Accepted { gradient, values } => {
            let gradient = match gradient {
                GradientVerdict::Passed { .. } => "its gradient is right, ",
                GradientVerdict::NotApplicable => "",
            };
            let values = match values {
                ValueVerdict::Reference => "it computes what its comparison calculation says",
                ValueVerdict::Recomputed => {
                    "it computes what its source says; whether that is what its title says was \
                     not compared"
                }
                ValueVerdict::ConsistentOnly => {
                    "it gives the same values each time; nothing says which are right"
                }
            };
            format!("accepted; {gradient}{values}")
        }
        BlockVerdict::GradientUnchecked => "its gradient could not be checked".to_owned(),
        BlockVerdict::NotAllowed => "a draft; it was read and not run".to_owned(),
        BlockVerdict::Rejected { file, line, column } => {
            let place = match (file, line, column) {
                (Some(file), Some(line), Some(column)) => {
                    format!(" in {}, line {line}, column {column}", shown(file))
                }
                (Some(file), Some(line), None) => format!(" in {}, line {line}", shown(file)),
                (Some(file), ..) => format!(" in {}", shown(file)),
                (None, ..) => String::new(),
            };
            format!("rejected{place}")
        }
    })
}

/// Shows the source of one block of a project, and for a variant what differs from the block
/// it was made from. Nothing of the project runs.
pub fn show(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let block = named(invocation);
    let Some(text) = core.block_text(&project, &block)? else {
        return Err(CoreError::Invalid {
            what: format!("the block \"{}\"", shown(block.as_str())),
            reason: "the project holds no source of it that can be read; \"easylabs blocks\" \
                     lists the blocks of a project and says what is wrong with one"
                .to_owned(),
        });
    };
    println!("{}  [{}]", shown(block.as_str()), shown(&text.file));
    if core.variant_origin(&project, &block)?.is_none() {
        for line in text.text.lines() {
            println!("    {}", clean_text(line, false, 4_096));
        }
        return Ok(());
    }
    let changes = core.variant_changes(&project, &block)?;
    println!("a variant of {}", shown(changes.origin.as_str()));
    if changes.against_changed_origin {
        println!(
            "the original changed since the variant was made; the lines compare with the \
             original as it is now"
        );
    } else if let OriginCheck::NotConfirmed { reason } = &changes.check {
        println!(
            "{}",
            match reason {
                OriginDoubt::Unknown =>
                    "the original is not in the project any more; the lines compare with the \
                     copy the variant keeps",
                OriginDoubt::OtherSource =>
                    "the original changed since the variant was made; the lines compare with \
                     the copy the variant keeps",
                OriginDoubt::Converted =>
                    "the variant is a script made from a formula; the lines compare with the \
                     script it started as",
            }
        );
    }
    if changes.diff.is_unchanged() {
        println!("it does not differ from the original");
    }
    for line in &changes.diff.lines {
        let mark = match line.change {
            LineChange::Same => ' ',
            LineChange::Removed => '-',
            LineChange::Added => '+',
        };
        println!("  {mark} {}", clean_text(&line.text, false, 4_096));
    }
    Ok(())
}

/// Makes a new block in a project.
pub fn make_block(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let wanted = invocation.text("kind", "");
    let mut kinds = STARTING_KINDS.into_iter();
    let Some(kind) = kinds.find(|kind| kind.to_string() == wanted) else {
        let kinds = STARTING_KINDS.map(|kind| kind.to_string()).join(", ");
        return Err(CoreError::Invalid {
            what: format!("the kind \"{}\"", shown(wanted)),
            reason: format!("a new block is one of these: {kinds}"),
        });
    };
    let request = BlockRequest {
        name: invocation.text("name", "").to_owned(),
        kind,
        language: project.file.language,
    };
    let made = core.create_block(&project, &request)?;
    println!(
        "made the {kind} {}; change it in {}",
        shown(made.block.as_str()),
        shown(&made.file)
    );
    let project = typed_project(invocation);
    println!("  whether it works: easylabs blocks --project {project}");
    println!("  after a change: easylabs take-blocks --project {project}");
    made.left_over.iter().for_each(tell_left_over);
    Ok(())
}

/// Makes a variant of a block of a project.
pub fn make_variant(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let made = core.create_variant(&project, &named(invocation))?;
    println!(
        "made the variant {} of {}; change it in {}",
        shown(made.block.as_str()),
        shown(made.origin.as_str()),
        shown(&made.file)
    );
    println!(
        "  what differs: easylabs block --project {} --block {}",
        typed_project(invocation),
        shown(made.block.as_str())
    );
    made.left_over.iter().for_each(tell_left_over);
    Ok(())
}

/// Removes a variant of a project.
pub fn discard_variant(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project = project(core, invocation)?;
    let block = named(invocation);
    core.discard_variant(&project, &block)?;
    println!("removed the variant {}", shown(block.as_str()));
    Ok(())
}

/// Takes over the sources an editor changed, and says what the check of each finds now.
pub fn take_edited(core: &Core, invocation: &Invocation) -> Result<(), CoreError> {
    let project: Project = project(core, invocation)?;
    let taken = core.accept_edited_blocks(&project)?;
    if taken.is_empty() {
        println!("no source of a block changed");
        return Ok(());
    }
    for block in core.blocks(Some(&project))? {
        if taken.contains(&block.id) {
            tell(&block);
        }
    }
    Ok(())
}
