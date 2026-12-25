//! The answers of [`FakeCore`] that are set per part of the core, and calls held back.
//!
//! Each part has its own file with its own type ([`FakeStart`], [`FakeLora`], …). Its
//! `Default` offers nothing: every method answers "not available", as a core does that
//! does not have the part yet; only [`FakeHoldOut`], [`FakeRunRemoval`], the datasets that
//! cannot be used ([`FakeCore::fake_unusable`]) and what uses a dataset
//! ([`FakeCore::fake_dataset_use`]) answer without being set. A test sets a part before the
//! core is built ([`FakeCoreBuilder::fake_start`], …) and looks at it or changes it later
//! ([`FakeCore::fake_start`], …).

use super::{
    FakeCore, FakeCoreBuilder, evaluate::FakeEvaluate, export::FakeExport, hold_out::FakeHoldOut,
    lora::FakeLora, machines::FakeMachines, media::FakeMedia, old_project::FakeOldProject,
    preference::FakePreference, run_removal::FakeRunRemoval, seed_groups::FakeSeedGroups,
    start::FakeStart, try_out::FakeTryOut,
};
use crate::{CoreFailure, CoreMethod, DatasetUse, UnusableDatasets, WbError};
use std::{
    collections::BTreeSet,
    sync::{MutexGuard, PoisonError},
    time::Duration,
};

/// What was set per part, how long every call waits, and the methods held back.
#[derive(Default)]
pub(super) struct Planned {
    pub(super) delay: Duration,
    pub(super) held: BTreeSet<CoreMethod>,
    pub(super) start: FakeStart,
    pub(super) lora: FakeLora,
    pub(super) preference: FakePreference,
    pub(super) export: FakeExport,
    pub(super) seed_groups: FakeSeedGroups,
    pub(super) evaluate: FakeEvaluate,
    pub(super) media: FakeMedia,
    pub(super) try_out: FakeTryOut,
    pub(super) hold_out: FakeHoldOut,
    pub(super) unusable: UnusableDatasets,
    pub(super) dataset_use: DatasetUse,
    pub(super) run_removal: FakeRunRemoval,
    pub(super) old_project: FakeOldProject,
    pub(super) machines: FakeMachines,
}

/// The value set for `method`, or the answer of a core that does not offer it.
pub(super) fn offered<T>(set: Option<T>, method: CoreMethod) -> Result<T, CoreFailure> {
    set.ok_or_else(|| {
        WbError::NotAvailable {
            method: method.name(),
        }
        .into()
    })
}

impl FakeCore {
    pub(super) fn planned(&self) -> MutexGuard<'_, Planned> {
        self.planned.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets every call wait `delay` from now on, instead of the delay set before the core was
    /// built ([`FakeCoreBuilder::delay`]).
    pub fn set_delay(&self, delay: Duration) {
        self.planned().delay = delay;
    }

    /// Holds every call of `method` back until [`release`](Self::release), so that a test
    /// can look at the window while it loads. A held call ends early when its task is
    /// cancelled. Only for methods that are called from a background task.
    pub fn hold(&self, method: CoreMethod) {
        self.planned().held.insert(method);
    }

    /// Lets the calls of `method` go on, those that wait and those to come.
    pub fn release(&self, method: CoreMethod) {
        self.planned().held.remove(&method);
    }

    /// Looks at or changes what is set for what a run can start from; see [`FakeStart`].
    pub fn fake_start<R>(&self, with: impl FnOnce(&mut FakeStart) -> R) -> R {
        with(&mut self.planned().start)
    }

    /// Looks at or changes what is set for the check of a recipe; see [`FakeLora`].
    pub fn fake_lora<R>(&self, with: impl FnOnce(&mut FakeLora) -> R) -> R {
        with(&mut self.planned().lora)
    }

    /// Looks at or changes what is set for datasets of preference pairs; see [`FakePreference`].
    pub fn fake_preference<R>(&self, with: impl FnOnce(&mut FakePreference) -> R) -> R {
        with(&mut self.planned().preference)
    }

    /// Looks at or changes what is set for the export of runs; see [`FakeExport`].
    pub fn fake_export<R>(&self, with: impl FnOnce(&mut FakeExport) -> R) -> R {
        with(&mut self.planned().export)
    }

    /// Looks at or changes what is set for groups of seeds; see [`FakeSeedGroups`].
    pub fn fake_seed_groups<R>(&self, with: impl FnOnce(&mut FakeSeedGroups) -> R) -> R {
        with(&mut self.planned().seed_groups)
    }

    /// Looks at or changes what is set for the evaluation of runs; see [`FakeEvaluate`].
    pub fn fake_evaluate<R>(&self, with: impl FnOnce(&mut FakeEvaluate) -> R) -> R {
        with(&mut self.planned().evaluate)
    }

    /// Looks at or changes what is set for media datasets; see [`FakeMedia`].
    pub fn fake_media<R>(&self, with: impl FnOnce(&mut FakeMedia) -> R) -> R {
        with(&mut self.planned().media)
    }

    /// Looks at or changes what is set for trying a model out; see [`FakeTryOut`].
    pub fn fake_try_out<R>(&self, with: impl FnOnce(&mut FakeTryOut) -> R) -> R {
        with(&mut self.planned().try_out)
    }

    /// Looks at or changes what is set for parts held back for checking; see [`FakeHoldOut`].
    pub fn fake_hold_out<R>(&self, with: impl FnOnce(&mut FakeHoldOut) -> R) -> R {
        with(&mut self.planned().hold_out)
    }

    /// Looks at or changes the datasets of text that are there and cannot be used; none if not
    /// set. Removing what is left of a stopped one takes it away.
    pub fn fake_unusable<R>(&self, with: impl FnOnce(&mut UnusableDatasets) -> R) -> R {
        with(&mut self.planned().unusable)
    }

    /// Looks at or changes what uses the datasets of text, whichever is asked about; nothing
    /// if not set. While something is computed with them, none is removed.
    pub fn fake_dataset_use<R>(&self, with: impl FnOnce(&mut DatasetUse) -> R) -> R {
        with(&mut self.planned().dataset_use)
    }

    /// Looks at or changes what is set for runs that are removed; see [`FakeRunRemoval`].
    pub fn fake_run_removal<R>(&self, with: impl FnOnce(&mut FakeRunRemoval) -> R) -> R {
        with(&mut self.planned().run_removal)
    }

    /// Looks at or changes what is set for old projects; see [`FakeOldProject`].
    pub fn fake_old_project<R>(&self, with: impl FnOnce(&mut FakeOldProject) -> R) -> R {
        with(&mut self.planned().old_project)
    }

    /// Looks at or changes what is set for other machines; see [`FakeMachines`].
    pub fn fake_machines<R>(&self, with: impl FnOnce(&mut FakeMachines) -> R) -> R {
        with(&mut self.planned().machines)
    }
}

impl FakeCoreBuilder {
    /// Sets what a run can start from; see [`FakeStart`].
    #[must_use]
    pub fn fake_start(mut self, start: FakeStart) -> Self {
        self.planned.start = start;
        self
    }

    /// Sets the check of a recipe; see [`FakeLora`].
    #[must_use]
    pub fn fake_lora(mut self, lora: FakeLora) -> Self {
        self.planned.lora = lora;
        self
    }

    /// Sets datasets of preference pairs; see [`FakePreference`].
    #[must_use]
    pub fn fake_preference(mut self, preference: FakePreference) -> Self {
        self.planned.preference = preference;
        self
    }

    /// Sets the export of runs; see [`FakeExport`].
    #[must_use]
    pub fn fake_export(mut self, export: FakeExport) -> Self {
        self.planned.export = export;
        self
    }

    /// Sets groups of seeds; see [`FakeSeedGroups`].
    #[must_use]
    pub fn fake_seed_groups(mut self, seed_groups: FakeSeedGroups) -> Self {
        self.planned.seed_groups = seed_groups;
        self
    }

    /// Sets the evaluation of runs; see [`FakeEvaluate`].
    #[must_use]
    pub fn fake_evaluate(mut self, evaluate: FakeEvaluate) -> Self {
        self.planned.evaluate = evaluate;
        self
    }

    /// Sets media datasets; see [`FakeMedia`].
    #[must_use]
    pub fn fake_media(mut self, media: FakeMedia) -> Self {
        self.planned.media = media;
        self
    }

    /// Sets what can be tried out; see [`FakeTryOut`].
    #[must_use]
    pub fn fake_try_out(mut self, try_out: FakeTryOut) -> Self {
        self.planned.try_out = try_out;
        self
    }

    /// Sets what becomes of parts held back for checking; see [`FakeHoldOut`].
    #[must_use]
    pub fn fake_hold_out(mut self, hold_out: FakeHoldOut) -> Self {
        self.planned.hold_out = hold_out;
        self
    }

    /// Sets the datasets of text that are there and cannot be used.
    #[must_use]
    pub fn fake_unusable(mut self, unusable: UnusableDatasets) -> Self {
        self.planned.unusable = unusable;
        self
    }

    /// Sets what uses the datasets of text.
    #[must_use]
    pub fn fake_dataset_use(mut self, dataset_use: DatasetUse) -> Self {
        self.planned.dataset_use = dataset_use;
        self
    }

    /// Sets what becomes of runs that are removed; see [`FakeRunRemoval`].
    #[must_use]
    pub fn fake_run_removal(mut self, run_removal: FakeRunRemoval) -> Self {
        self.planned.run_removal = run_removal;
        self
    }

    /// Sets the old projects that can be taken over; see [`FakeOldProject`].
    #[must_use]
    pub fn fake_old_project(mut self, old_project: FakeOldProject) -> Self {
        self.planned.old_project = old_project;
        self
    }

    /// Sets other machines that compute runs; see [`FakeMachines`].
    #[must_use]
    pub fn fake_machines(mut self, machines: FakeMachines) -> Self {
        self.planned.machines = machines;
        self
    }
}
