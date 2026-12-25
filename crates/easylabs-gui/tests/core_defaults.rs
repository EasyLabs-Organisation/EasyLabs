//! A core that does not know the newer methods of the gateway still works with the window:
//! each of them answers "not available", with a text the window can show in both languages.

mod common;
mod train_support;

use common::{create_project, fake_core, gated::GatedCore, project_folder, scratch_folder};
use easylabs_api::BlockKind;
use easylabs_i18n::{LANGUAGES, Language, Translator};
use easylabs_workbench::{
    Core, CoreFailure, CoreMethod as M, EvaluationChoice, ExportChoice, MediaChoice, MediaLabels,
    ModelOffer, NewBlock, RunId, SeedGroupId, TaskContext,
};
use std::path::Path;
use std::time::Duration;

#[test]
fn a_core_without_the_newer_methods_says_that_they_are_not_available() {
    let scratch = scratch_folder("defaults");
    let inner = fake_core(Duration::ZERO);
    create_project(&inner, &scratch);
    let project = &inner.open_project(&project_folder(&scratch)).unwrap();
    // This core passes on only what every core has to answer.
    let (core, _gate) = GatedCore::new(inner);
    let task = &TaskContext::detached();
    let recipe = &train_support::recipe(3);
    let (run, group) = (&RunId::new("run-1"), &SeedGroupId::new("group-1"));
    let out = Path::new("out");
    let offer = &ModelOffer {
        entry: "model.tiny".to_owned(),
        name: "model.tiny".to_owned(),
        version: "1".to_owned(),
        folder: "components/model.tiny".into(),
    };
    let media = &MediaChoice {
        name: "cats".to_owned(),
        labels: MediaLabels::FirstFolder,
        depth: None,
    };
    let export = &ExportChoice::default();
    let evaluation = &EvaluationChoice::default();
    let block = &NewBlock {
        name: "Mine".to_owned(),
        kind: BlockKind::Loss,
        language: Language::En,
    };
    let failures: [(M, Option<CoreFailure>); 29] = [
        (M::RunMarks, core.run_marks(project).err()),
        (M::CreateBlock, core.create_block(project, block).err()),
        (M::StartChoices, core.start_choices(project, task).err()),
        (M::TakeModel, core.take_model(project, offer, task).err()),
        (
            M::CheckRecipe,
            core.check_recipe(project, recipe, task).err(),
        ),
        (
            M::PreferenceDatasets,
            core.preference_datasets(project, task).err(),
        ),
        (
            M::DescribePreferences,
            core.describe_preferences(project, "pairs", task).err(),
        ),
        (
            M::ExportRun,
            core.export_run(project, run, out, export, task).err(),
        ),
        (M::ParseSeeds, core.parse_seeds("1,2").err()),
        (
            M::CreateSeedGroup,
            core.create_seed_group(project, recipe, &[1, 2], task).err(),
        ),
        (
            M::NextSeedGroupRun,
            core.next_seed_group_run(project, group, false).err(),
        ),
        (M::SeedGroups, core.seed_groups(project, task).err()),
        (M::SeedGroup, core.seed_group(project, group, task).err()),
        (
            M::EvaluateRun,
            core.evaluate_run(project, run, evaluation, task).err(),
        ),
        (M::MediaDatasets, core.media_datasets(project, task).err()),
        (
            M::InspectMedia,
            core.inspect_media(project, out, None, task).err(),
        ),
        (
            M::ImportMedia,
            core.import_media(project, out, media, task).err(),
        ),
        (
            M::DescribeMedia,
            core.describe_media(project, "cats", task).err(),
        ),
        (M::CheckMedia, core.check_media(project, "cats", task).err()),
        (
            M::RemoveMedia,
            core.remove_media(project, "cats", task).err(),
        ),
        (
            M::RemoveMediaLeftovers,
            core.remove_media_leftovers(project, "cats", task).err(),
        ),
        (M::TryOutModel, core.try_out_model(project, run, task).err()),
        (
            M::UnusableDatasets,
            core.unusable_datasets(project, task).err(),
        ),
        (
            M::DatasetUse,
            core.dataset_use(project, "story", task).err(),
        ),
        (
            M::RemoveDataset,
            core.remove_dataset(project, "story", task).err(),
        ),
        (
            M::RunUse,
            core.run_use(project, std::slice::from_ref(run), task).err(),
        ),
        (M::RemoveRun, core.remove_run(project, run, task).err()),
        (
            M::SpareCheckpoints,
            core.spare_checkpoints(project, run, None, task).err(),
        ),
        (
            M::RemoveSpareCheckpoints,
            core.remove_spare_checkpoints(project, run, &[], task).err(),
        ),
    ];
    for (method, failure) in failures {
        let failure = failure.unwrap_or_else(|| panic!("{} answered", method.name()));
        assert_eq!(failure.code, "EL-WB-107", "{}", method.name());
        assert!(failure.message.contains(method.name()), "{failure}");
    }
    for language in LANGUAGES {
        let translator = Translator::builtin(language).unwrap();
        assert!(
            translator.explained_codes().any(|code| code == "EL-WB-107"),
            "{language:?}"
        );
    }
}
