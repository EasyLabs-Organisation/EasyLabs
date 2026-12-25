//! What to do when a limit of the project stands in the way of a run: the button that changes the
//! limits, if a profile the project may get allows more, else what can be made smaller. The window
//! shows that button at its bottom as well then ([`AreaContext::meet_limits`]).

use crate::dialogs::{profile_key, profiles_up_to};
use crate::{AreaContext, UiTexts};
use easylabs_api::PlanError;
use easylabs_egui_kit::CardContent;
use easylabs_ir::{GraphError, GraphLimits, Hardware, LimitKind, Limits, SafetyProfile};
use easylabs_workbench::{CoreFailure, FailureDetail, ProjectInfo, RecipeForm};

/// The message of the recipe form for a value over a limit of the project.
const OVER_LIMIT: &str = "form.recipe.over_limit";

/// The profiles freer than the one in effect that the user can choose for `project`, the
/// strictest first.
fn freer(project: &ProjectInfo) -> impl Iterator<Item = SafetyProfile> {
    let current = project.profile.profile();
    profiles_up_to(project.file.safety_profile.wish())
        .iter()
        .copied()
        .skip_while(move |profile| Some(*profile) != current)
        .skip(1)
}

/// What `profile` allows at least on this machine. The window does not know how much memory
/// the machine has, only what a run of `project` may use of it: in "Learning" that is at most
/// a quarter, so the machine has at least four times as much.
fn least_limits(profile: SafetyProfile, project: &ProjectInfo) -> Limits {
    let memory_mib = u64::from(project.limits.worker.memory_mib).saturating_mul(4);
    profile.limits(&Hardware { memory_mib })
}

/// The sentence that names the way to `profile`, with the label of the button as it is.
fn way_to(profile: SafetyProfile, texts: &UiTexts) -> String {
    texts.format(
        "limit_way.change",
        &[
            ("profile", texts.text(profile_key(profile)).as_str()),
            ("button", texts.text("approve.change_button").as_str()),
        ],
    )
}

/// The sentence that names the way to `profile`, which lets the person go on.
fn open_way(profile: SafetyProfile, ctx: &AreaContext<'_>) -> String {
    ctx.meet_limits();
    way_to(profile, ctx.texts)
}

/// What helps with the values of `form` that are over a limit of `project`, if there are any:
/// the strictest profile that allows the most of them, else smaller values.
pub(super) fn form_way(
    form: &RecipeForm,
    project: &ProjectInfo,
    ctx: &AreaContext<'_>,
) -> Option<String> {
    let over = |limits: &Limits| {
        let problems = form.check(limits);
        problems
            .iter()
            .filter(|(_, msg)| msg.key() == OVER_LIMIT)
            .count()
    };
    let now = over(&project.limits);
    if now == 0 {
        return None;
    }
    let best = freer(project)
        .map(|profile| (profile, over(&least_limits(profile, project))))
        .min_by_key(|(_, left)| *left)
        .filter(|(_, left)| *left < now);
    Some(match best {
        Some((profile, _)) => open_way(profile, ctx),
        None => ctx.texts.text("limit_way.smaller_value"),
    })
}

/// What helps with `failure`, if it says that the graph or the model is over a limit of
/// `project`: a freer profile, or else the text with this key, which says what to make smaller.
/// Where the core did not say how large it is, a freer profile counts as help: each allows more of
/// all of these.
fn failure_way(
    failure: &CoreFailure,
    project: &ProjectInfo,
) -> Option<Result<SafetyProfile, &'static str>> {
    let smaller = match failure.code.as_str() {
        "EL-IR-103" => "limit_way.smaller_graph",
        "EL-IR-104" => "limit_way.smaller_node",
        "EL-API-239" => "limit_way.smaller_model",
        _ => return None,
    };
    let helps = |limits: &Limits| match &*failure.detail {
        FailureDetail::Graph(
            GraphError::TooLarge { what, found, .. } | GraphError::NodeTooLarge { what, found, .. },
        ) => *found <= bound(&limits.graph, *what),
        FailureDetail::Plan(PlanError::TooManyParameters { found, .. }) => {
            *found <= limits.training.max_parameters
        }
        _ => true,
    };
    let profile = freer(project).find(|profile| helps(&least_limits(*profile, project)));
    Some(profile.ok_or(smaller))
}

/// The bound of `limits` that `what` names.
fn bound(limits: &GraphLimits, what: LimitKind) -> usize {
    match what {
        LimitKind::Nodes => limits.max_nodes,
        LimitKind::Outputs => limits.max_outputs,
        LimitKind::InputsPerNode => limits.max_inputs_per_node,
        LimitKind::ParamsPerNode => limits.max_params_per_node,
        LimitKind::TextBytes => limits.max_text_bytes,
    }
}

/// The way to the strictest freer profile that `allows` what the one in effect does not, if
/// `project` may get one.
pub(super) fn profile_way(
    project: &ProjectInfo,
    ctx: &AreaContext<'_>,
    allows: impl Fn(SafetyProfile) -> bool,
) -> Option<String> {
    freer(project)
        .find(|profile| allows(*profile))
        .map(|profile| open_way(profile, ctx))
}

/// What helps when a graph of `project` is to get one more node than the `maximum` its profile
/// allows.
pub(crate) fn more_nodes_way(
    maximum: usize,
    project: &ProjectInfo,
    ctx: &AreaContext<'_>,
) -> String {
    freer(project)
        .find(|profile| least_limits(*profile, project).graph.max_nodes > maximum)
        .map_or_else(
            || ctx.texts.text("limit_way.smaller_graph"),
            |profile| open_way(profile, ctx),
        )
}

/// `content`, the card of `failure`, with the way that helps in the open project in place of
/// the general advice, if the failure is about a limit of its profile.
pub(super) fn with_way(
    mut content: CardContent,
    failure: &CoreFailure,
    ctx: &AreaContext<'_>,
) -> CardContent {
    let project = ctx.state.project.as_ref().map(|open| &open.info);
    if let Some(way) = project.and_then(|project| failure_way(failure, project)) {
        content.fix = match way {
            Ok(profile) => open_way(profile, ctx),
            Err(smaller) => ctx.texts.text(smaller),
        };
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use easylabs_i18n::Language;
    use easylabs_ir::{EffectiveProfile, ProjectFile, ProjectTrust, RequestedProfile};
    use easylabs_workbench::ActionId;

    fn project(wish: SafetyProfile, up_to: SafetyProfile) -> ProjectInfo {
        let mut file = ProjectFile::new("Demo".to_owned());
        file.safety_profile = RequestedProfile::new(wish);
        let profile =
            EffectiveProfile::decide(file.safety_profile, ProjectTrust::Approved { up_to });
        let hardware = Hardware { memory_mib: 8_192 };
        ProjectInfo {
            folder: "lab".into(),
            file,
            profile,
            limits: up_to.limits(&hardware),
            graphs: Vec::new(),
            recipes: Vec::new(),
        }
    }

    fn too_many_nodes(found: usize) -> CoreFailure {
        CoreFailure::from(GraphError::TooLarge {
            what: LimitKind::Nodes,
            found,
            maximum: 64,
        })
    }

    #[test]
    fn the_strictest_profile_that_is_enough_is_named_with_the_button_that_is_there() {
        let lab = project(SafetyProfile::Free, SafetyProfile::Learning);
        for (nodes, profile) in [
            (100, SafetyProfile::Standard),
            (10_000, SafetyProfile::Free),
        ] {
            let way = failure_way(&too_many_nodes(nodes), &lab);
            assert_eq!(way, Some(Ok(profile)), "{nodes}");
            for language in [Language::En, Language::De] {
                let texts = UiTexts::new(language).unwrap();
                let said = way_to(profile, &texts);
                assert!(said.contains(&texts.text(profile_key(profile))), "{said}");
                // The entry of the menu of the project, as it is called there.
                let button = ActionId::ChangeLimits.title().render(texts.actions());
                assert!(said.contains(&button), "{said}");
            }
        }
    }

    #[test]
    fn without_a_profile_that_helps_it_says_what_to_make_smaller() {
        // The project gets no freer profile, or the freest it gets is not enough.
        for (lab, nodes) in [
            (
                project(SafetyProfile::Learning, SafetyProfile::Learning),
                100,
            ),
            (
                project(SafetyProfile::Standard, SafetyProfile::Learning),
                10_000,
            ),
            (
                project(SafetyProfile::Standard, SafetyProfile::Standard),
                10_000,
            ),
        ] {
            let way = failure_way(&too_many_nodes(nodes), &lab);
            assert_eq!(way, Some(Err("limit_way.smaller_graph")));
        }
    }

    #[test]
    fn a_failure_that_is_about_no_limit_keeps_its_own_advice() {
        let lab = project(SafetyProfile::Free, SafetyProfile::Learning);
        let failure = CoreFailure::other("EL-WB-999", "the disk is full");
        assert_eq!(failure_way(&failure, &lab), None);
        // The worker says only the code: a freer profile allows more.
        let model = CoreFailure::worker("EL-API-239", "too many", None);
        let way = failure_way(&model, &lab);
        assert_eq!(way, Some(Ok(SafetyProfile::Standard)));
    }
}
