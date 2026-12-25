//! The blocks a project describes with a description and a source, as the core handles them
//! without a worker: new blocks made, variants made, compared and discarded, sources an editor
//! changed, and a folder open for reading only.

mod common;

use common::{Scratch, config, no_worker};
use easylabs_api::{BlockKind, Registry};
use easylabs_blocks::{NewBlock, SourceLanguage, create_block};
use easylabs_core::{
    BlockRequest, Core, LineChange, OriginCheck, OriginDoubt, Project, STARTING_KINDS, block_limits,
};
use easylabs_ir::{BlockId, BlockUse, JsonFile, Language, SafetyProfile};
use std::{collections::BTreeMap, fs, path::Path};

const LEAKY: &str = "\
param slope = 0.2  # The slope below zero.
relu(x) - slope * relu(-x)
";

fn core(scratch: &Scratch, settings: &str) -> Core {
    Core::new(config(&scratch.path(settings), no_worker()))
}

/// A project with the described formula block `my.leaky`.
fn project_with_leaky(core: &Core, scratch: &Scratch) -> Project {
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    describe(&project, "my.leaky", LEAKY);
    core.open_project(&project.folder).unwrap()
}

fn describe(project: &Project, id: &str, source: &str) {
    let block = NewBlock {
        id: BlockId::new(id),
        kind: BlockKind::Layer,
        title: "Leaky rectifier".to_owned(),
        summary: "Lets a small part of negative values through.".to_owned(),
        language: SourceLanguage::Formula,
        source: source.to_owned(),
        params: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        example: None,
    };
    let limits = block_limits(&project.limits);
    create_block(&project.folder, &block, &limits, &Registry::new()).unwrap();
}

/// The names in the folder `blocks` of `folder`.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder.join("blocks"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn wanted(name: &str, kind: BlockKind) -> BlockRequest {
    BlockRequest {
        name: name.to_owned(),
        kind,
        language: Language::En,
    }
}

/// The name is the title as it was typed; the id is made of its letters, so that it can be the
/// name of a file everywhere.
#[test]
fn a_new_block_of_every_kind_has_the_name_given_and_a_source_to_change() {
    let scratch = Scratch::new("own-new");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    let names = ["Focal loss", " Größe (neu) ", "Falling rate", "Schwung"];
    let files = [
        "focal_loss.formula",
        "groesse_neu.formula",
        "falling_rate.formula",
        "schwung.rhai",
    ];
    for ((kind, name), file) in STARTING_KINDS.into_iter().zip(names).zip(files) {
        let made = core.create_block(&project, &wanted(name, kind)).unwrap();
        assert_eq!(made.file, format!("blocks/{file}"));
        assert_eq!(made.left_over, []);
        let (id, _) = file.split_once('.').unwrap();
        assert_eq!(made.block, BlockId::new(id));
        let source = core.block_text(&project, &made.block).unwrap().unwrap();
        assert_eq!(source.file, made.file);
        assert!(!source.text.trim().is_empty(), "{name}");
        let path = project.folder.join(format!("blocks/{id}.block.json"));
        let description = fs::read_to_string(path).unwrap();
        for said in [
            format!("\"title\": \"{}\"", name.trim()),
            format!("\"kind\": \"{kind}\""),
        ] {
            assert!(description.contains(&said), "{said}: {description}");
        }
        // It is no variant: discarding is for copies, never for what a person wrote.
        assert_eq!(core.variant_origin(&project, &made.block).unwrap(), None);
    }
}

#[test]
fn a_new_block_speaks_the_language_of_the_person() {
    let scratch = Scratch::new("own-new-language");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    for kind in STARTING_KINDS {
        let [english, german] = [Language::En, Language::De].map(|language| {
            let request = BlockRequest {
                language,
                ..wanted("Same name", kind)
            };
            let made = core.create_block(&project, &request).unwrap();
            let source = core.block_text(&project, &made.block).unwrap().unwrap();
            source.text
        });
        assert_ne!(english, german, "{kind}: the comments");
    }
}

/// Nothing is replaced: neither a block of either form nor a file nobody describes.
#[test]
fn a_new_block_with_a_name_that_is_taken_gets_a_number() {
    let scratch = Scratch::new("own-new-taken");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    let make = |name: &str| {
        let request = wanted(name, BlockKind::Loss);
        core.create_block(&project, &request).unwrap().block
    };
    assert_eq!(make("My loss"), BlockId::new("my_loss"));
    let blocks = project.folder.join("blocks");
    let by_hand = "schema_version = 1\nid = \"my_loss_2\"\nkind = \"loss\"\ntitle = \"By hand\"\n\
                   summary = \"Written by hand.\"\nsource = \"mean(square(pred - target))\"\n";
    fs::write(blocks.join("my_loss_2.toml"), by_hand).unwrap();
    fs::write(blocks.join("my_loss_3.formula"), "a note").unwrap();
    assert_eq!(make("my LOSS"), BlockId::new("my_loss_4"));
    assert_eq!(make("My loss!"), BlockId::new("my_loss_5"));
    assert_eq!(
        fs::read_to_string(blocks.join("my_loss_2.toml")).unwrap(),
        by_hand
    );
    assert_eq!(
        fs::read_to_string(blocks.join("my_loss_3.formula")).unwrap(),
        "a note"
    );
}

/// The names of the files of a copy grow with every copy of a copy. The longest name a person
/// can type, and one that no id can begin with, leave room for them in the learning profile.
#[test]
fn a_new_block_with_a_long_name_has_variants_of_its_variants() {
    let scratch = Scratch::new("own-new-long");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    assert_eq!(project.effective.profile(), Some(SafetyProfile::Learning));
    let long = "x".repeat(80);
    for kind in STARTING_KINDS {
        for name in [long.clone(), format!("2{long}")] {
            for made in ["the first", "another one of the same name"] {
                let block = core.create_block(&project, &wanted(&name, kind)).unwrap();
                let copy = core.create_variant(&project, &block.block).unwrap();
                let copy_of_it = core.create_variant(&project, &copy.block);
                assert!(copy_of_it.is_ok(), "{kind}, {made}: {copy_of_it:?}");
            }
        }
    }
}

#[test]
fn without_a_name_or_for_a_kind_nothing_uses_no_block_is_made() {
    let scratch = Scratch::new("own-new-refused");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    for (name, kind, said) in [
        ("  ", BlockKind::Loss, "name"),
        ("Mine", BlockKind::Metric, "metric"),
        ("Mine", BlockKind::Sampler, "sampler"),
    ] {
        let error = core
            .create_block(&project, &wanted(name, kind))
            .unwrap_err();
        assert_eq!(error.code(), "EL-CORE-022", "{error}");
        assert!(error.to_string().contains(said), "{error}");
    }
    assert!(!project.folder.join("blocks").exists());
}

#[test]
fn a_variant_of_a_described_block_is_made_compared_and_discarded() {
    let scratch = Scratch::new("own-variant");
    let core = core(&scratch, "settings");
    let project = project_with_leaky(&core, &scratch);
    let before = names(&project.folder);
    let leaky = BlockId::new("my.leaky");
    let made = core.create_variant(&project, &leaky).unwrap();
    assert_eq!(made.block, BlockId::new("my.leaky_variant_1"));
    assert_eq!(made.origin, leaky);
    assert_eq!(made.file, "blocks/my.leaky_variant_1.formula");
    assert_eq!(made.left_over, []);
    assert_eq!(
        fs::read_to_string(project.folder.join(&made.file)).unwrap(),
        LEAKY
    );
    assert_eq!(
        core.variant_origin(&project, &made.block).unwrap(),
        Some(leaky.clone())
    );
    assert_eq!(core.variant_origin(&project, &leaky).unwrap(), None);
    let changes = core.variant_changes(&project, &made.block).unwrap();
    assert!(changes.diff.is_unchanged());

    // An editor changes the variant; the difference names the line, also before the change is
    // taken over and after the original went on changing.
    let changed = LEAKY.replace("0.2", "0.5");
    fs::write(project.folder.join(&made.file), &changed).unwrap();
    assert_eq!(
        core.accept_edited_blocks(&project).unwrap(),
        std::slice::from_ref(&made.block)
    );
    fs::write(project.folder.join("blocks/my.leaky.formula"), "relu(x)\n").unwrap();
    assert_eq!(
        core.accept_edited_blocks(&project).unwrap(),
        std::slice::from_ref(&leaky)
    );
    let changes = core.variant_changes(&project, &made.block).unwrap();
    assert_eq!(changes.origin, leaky);
    let lines: Vec<(LineChange, &str)> = changes
        .diff
        .lines
        .iter()
        .map(|line| (line.change, line.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (
                LineChange::Removed,
                "param slope = 0.2  # The slope below zero."
            ),
            (
                LineChange::Added,
                "param slope = 0.5  # The slope below zero."
            ),
            (LineChange::Same, "relu(x) - slope * relu(-x)"),
        ]
    );
    // The project says something else about the original by now.
    assert_eq!(
        changes.check,
        OriginCheck::NotConfirmed {
            reason: OriginDoubt::OtherSource
        }
    );
    assert!(
        !changes.against_changed_origin,
        "it keeps its starting point"
    );

    // Only a variant can be compared and discarded, and only one nothing uses.
    let error = core.variant_changes(&project, &leaky).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-017", "{error}");
    let error = core.discard_variant(&project, &leaky).unwrap_err();
    assert_eq!(error.code(), "EL-BLOCKS-017", "{error}");
    core.discard_variant(&project, &made.block).unwrap();
    assert_eq!(names(&project.folder), before);
}

#[test]
fn a_variant_a_recipe_uses_is_not_discarded() {
    let scratch = Scratch::new("own-used");
    let core = core(&scratch, "settings");
    let project = project_with_leaky(&core, &scratch);
    let made = core
        .create_variant(&project, &BlockId::new("my.leaky"))
        .unwrap();
    let mut recipe = core.load_recipe(&project, "recipes/default.json").unwrap();
    recipe.loss = BlockUse {
        id: made.block.clone(),
        params: BTreeMap::new(),
    };
    let path = project.folder.join("recipes/own.json");
    fs::write(&path, recipe.to_json().unwrap()).unwrap();
    let error = core.discard_variant(&project, &made.block).unwrap_err();
    assert_eq!(error.code(), "EL-CORE-022", "{error}");
    assert!(error.to_string().contains("recipes/own.json"), "{error}");
    fs::remove_file(&path).unwrap();
    core.discard_variant(&project, &made.block).unwrap();
}

#[test]
fn a_variant_is_discarded_also_after_a_broken_off_try() {
    let scratch = Scratch::new("own-broken-off");
    let core = core(&scratch, "settings");
    let project = project_with_leaky(&core, &scratch);
    fs::write(
        project.folder.join("blocks/double.toml"),
        "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
         summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    )
    .unwrap();
    let project = core.open_project(&project.folder).unwrap();
    let before = names(&project.folder);
    for (original, first) in [
        ("double", "double_variant_1.toml"),
        ("my.leaky", "my.leaky_variant_1.block.json"),
    ] {
        let made = core
            .create_variant(&project, &BlockId::new(original))
            .unwrap();
        // The program ended after it removed the first file.
        fs::remove_file(project.folder.join("blocks").join(first)).unwrap();
        assert_ne!(names(&project.folder), before, "{original}");
        core.discard_variant(&project, &made.block).unwrap();
        assert_eq!(names(&project.folder), before, "{original}");
        // Then there is nothing left to discard.
        let error = core.discard_variant(&project, &made.block).unwrap_err();
        assert_eq!(error.code(), "EL-CORE-022", "{error}");
    }
}

/// A project from elsewhere can hold a block that is called like one of EasyLabs. No run uses it,
/// but a variant can be made of it, under an id that may be used.
#[test]
fn a_variant_of_a_block_called_like_a_built_in_one_gets_an_id_that_may_be_used() {
    let scratch = Scratch::new("own-reserved");
    let core = core(&scratch, "settings");
    let project = project_with_leaky(&core, &scratch);
    let blocks = project.folder.join("blocks");
    let described = fs::read_to_string(blocks.join("my.leaky.block.json"))
        .unwrap()
        .replace("my.leaky", "std.leaky");
    fs::write(blocks.join("std.leaky.block.json"), described).unwrap();
    fs::write(blocks.join("std.leaky.formula"), LEAKY).unwrap();
    fs::write(
        blocks.join("std.double.toml"),
        "schema_version = 1\nid = \"std.double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
         summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    )
    .unwrap();
    let project = core.open_project(&project.folder).unwrap();
    for (original, variant) in [
        ("std.leaky", "my.leaky_variant_1"),
        ("std.double", "my.double_variant_1"),
    ] {
        let made = core
            .create_variant(&project, &BlockId::new(original))
            .unwrap();
        assert_eq!(made.block, BlockId::new(variant));
        assert_eq!(made.origin, BlockId::new(original));
    }
}

#[test]
fn the_source_of_a_block_is_read_in_both_forms() {
    let scratch = Scratch::new("own-text");
    let core = core(&scratch, "settings");
    let project = project_with_leaky(&core, &scratch);
    fs::write(
        project.folder.join("blocks/double.toml"),
        "schema_version = 1\nid = \"double\"\nkind = \"layer\"\ntitle = \"Double\"\n\
         summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    )
    .unwrap();
    let project = core.open_project(&project.folder).unwrap();
    let text = |id: &str| core.block_text(&project, &BlockId::new(id)).unwrap();
    let leaky = text("my.leaky").unwrap();
    assert_eq!(leaky.file, "blocks/my.leaky.formula");
    assert_eq!(leaky.text, LEAKY);
    let double = text("double").unwrap();
    assert_eq!(double.file, "blocks/double.toml");
    assert_eq!(double.text, "x * 2");
    assert_eq!(text("std.linear"), None);
    assert_eq!(text("../outside"), None);

    // A variant in one file keeps no copy of its original: the difference is taken from the
    // original as it is now, and says so.
    let made = core
        .create_variant(&project, &BlockId::new("double"))
        .unwrap();
    let changes = core.variant_changes(&project, &made.block).unwrap();
    assert!(changes.diff.is_unchanged() && !changes.against_changed_origin);
    let path = project.folder.join("blocks/double.toml");
    let changed = fs::read_to_string(&path).unwrap().replace("x * 2", "x * 3");
    fs::write(&path, changed).unwrap();
    let changes = core.variant_changes(&project, &made.block).unwrap();
    assert!(!changes.diff.is_unchanged() && changes.against_changed_origin);
    fs::remove_file(&path).unwrap();
    let error = core.variant_changes(&project, &made.block).unwrap_err();
    assert!(
        error.to_string().contains("no longer in the project"),
        "{error}"
    );
}

#[test]
fn an_id_described_in_both_forms_gives_no_variant() {
    let scratch = Scratch::new("own-both");
    let core = core(&scratch, "settings");
    let project = project_with_leaky(&core, &scratch);
    fs::write(
        project.folder.join("blocks/my.leaky.toml"),
        "schema_version = 1\nid = \"my.leaky\"\nkind = \"layer\"\ntitle = \"Double\"\n\
         summary = \"Doubles its input.\"\nsource = \"x * 2\"\n",
    )
    .unwrap();
    let project = core.open_project(&project.folder).unwrap();
    let error = core
        .create_variant(&project, &BlockId::new("my.leaky"))
        .unwrap_err();
    assert_eq!(error.code(), "EL-CORE-021", "{error}");
    let message = error.to_string();
    assert!(message.contains("my.leaky.toml"), "{message}");
    assert!(message.contains("my.leaky.block.json"), "{message}");
}

#[test]
fn the_mark_of_the_blocks_moves_with_every_file_of_them() {
    let scratch = Scratch::new("own-mark");
    let core = core(&scratch, "settings");
    let project = core
        .create_project(&scratch.path("lab"), "lab", "tiny-bytes")
        .unwrap();
    let mark = || core.blocks_mark(&project).unwrap();
    let none = mark();
    assert_eq!(none, mark());
    describe(&project, "my.leaky", LEAKY);
    let made = mark();
    assert_ne!(made, none);
    assert_eq!(made, mark());
    // An editor saves a source of another length.
    fs::write(project.folder.join("blocks/my.leaky.formula"), "relu(x)").unwrap();
    let edited = mark();
    assert_ne!(edited, made);
    fs::remove_file(project.folder.join("blocks/my.leaky.formula")).unwrap();
    assert_ne!(mark(), edited);
}

/// A folder from elsewhere is read, never changed.
#[test]
fn a_folder_open_for_reading_only_keeps_its_blocks_as_they_are() {
    let scratch = Scratch::new("own-read-only");
    let maker = core(&scratch, "maker");
    let made = project_with_leaky(&maker, &scratch);
    let variant = maker
        .create_variant(&made, &BlockId::new("my.leaky"))
        .unwrap();
    let source = made.folder.join(&variant.file);
    fs::write(&source, "relu(x) * 2").unwrap();
    let state = || -> Vec<(String, Vec<u8>)> {
        names(&made.folder)
            .into_iter()
            .map(|name| {
                let bytes = fs::read(made.folder.join("blocks").join(&name)).unwrap();
                (name, bytes)
            })
            .collect()
    };
    let before = state();

    let other = core(&scratch, "other");
    let project = other.open_project(&made.folder).unwrap();
    assert_eq!(project.effective.profile(), None);
    let text = other
        .block_text(&project, &BlockId::new("my.leaky"))
        .unwrap();
    assert_eq!(text.unwrap().text, LEAKY);
    assert_eq!(
        other.variant_origin(&project, &variant.block).unwrap(),
        Some(BlockId::new("my.leaky"))
    );
    for error in [
        other
            .create_variant(&project, &BlockId::new("my.leaky"))
            .unwrap_err(),
        other
            .create_block(&project, &wanted("Mine", BlockKind::Loss))
            .unwrap_err(),
        other.discard_variant(&project, &variant.block).unwrap_err(),
        other.accept_edited_blocks(&project).unwrap_err(),
    ] {
        assert_eq!(error.code(), "EL-IR-321", "{error}");
    }
    assert_eq!(state(), before);
}
