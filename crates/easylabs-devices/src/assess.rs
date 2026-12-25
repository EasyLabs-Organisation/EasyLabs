//! Judging the devices of an inventory by the rules, and picking the standard device.

use crate::model::{Accelerator, DeviceStatus, GraphicsDevice, GraphicsKind, Inventory, Route};
use crate::rules::{Preference, RouteStatus, Rules, SoftwareRule};
use crate::verdict::{
    Assessment, DeviceRef, Note, ProbeProblem, Reason, RecommendReason, Recommendation,
    RouteVerdict, Usability, Verdict,
};
use easylabs_components::Os;

/// Judges every device of `inventory` by `rules` and picks the standard device.
pub fn assess(inventory: &Inventory, rules: &Rules) -> Assessment {
    let mut verdicts = vec![Verdict {
        device: DeviceRef::Processor,
        usability: Usability::Yes,
        best_backend: None,
        reasons: Vec::new(),
        routes: Vec::new(),
        may_be_same_as: Vec::new(),
    }];
    verdicts.extend(
        inventory
            .graphics
            .iter()
            .map(|device| graphics_verdict(device, inventory.os, rules)),
    );
    verdicts.extend(inventory.accelerators.iter().map(accelerator_verdict));
    let problems = inventory
        .probes
        .iter()
        .filter(|report| !report.outcome.is_completed())
        .map(|report| ProbeProblem {
            probe: report.probe,
            outcome: report.outcome.clone(),
        })
        .collect();
    let recommendation = recommend(inventory, &verdicts, rules);
    Assessment {
        undetermined: inventory.undetermined.clone(),
        verdicts,
        problems,
        recommendation,
    }
}

/// The verdict for a graphics device: the best of its routes. A device without routes was
/// listed by the operating system and reached by no interface: it is not usable.
fn graphics_verdict(device: &GraphicsDevice, os: Option<Os>, rules: &Rules) -> Verdict {
    let mut routes: Vec<RouteVerdict> = device
        .routes
        .iter()
        .map(|route| route_verdict(device, route, os, rules))
        .collect();
    // Best first: usability, then the order of the rules.
    routes.sort_by_key(|verdict| {
        let rank = os.map_or(usize::MAX, |os| rules.route_rank(os, verdict.backend));
        (std::cmp::Reverse(verdict.usability), rank)
    });
    let usability = routes
        .first()
        .map_or(Usability::No, |verdict| verdict.usability);
    let best_backend = routes
        .first()
        .filter(|verdict| verdict.usability != Usability::No)
        .map(|verdict| verdict.backend);
    let reasons = if usability == Usability::Yes {
        Vec::new()
    } else {
        let mut all: Vec<Reason> = Vec::new();
        for reason in routes.iter().flat_map(|verdict| verdict.reasons.iter()) {
            if !all.contains(reason) {
                all.push(reason.clone());
            }
        }
        if routes.is_empty() {
            all.push(Reason::NotReachedByInterface);
            if let Some(DeviceStatus::Problem { code }) = device
                .listed_by_system
                .as_ref()
                .map(|listing| listing.status)
            {
                all.push(Reason::DeviceProblem { code });
            }
        }
        all
    };
    Verdict {
        device: DeviceRef::Graphics {
            id: device.id.clone(),
        },
        usability,
        best_backend,
        reasons,
        routes,
        may_be_same_as: device
            .may_be_same_as
            .iter()
            .map(|id| DeviceRef::Graphics { id: id.clone() })
            .collect(),
    }
}

/// The verdict for one route of a graphics device.
fn route_verdict(
    device: &GraphicsDevice,
    route: &Route,
    os: Option<Os>,
    rules: &Rules,
) -> RouteVerdict {
    let backend = route.backend;
    let mut reasons = Vec::new();
    let mut usability = Usability::Yes;
    let mut lower = |to: Usability, reason: Reason, reasons: &mut Vec<Reason>| {
        usability = usability.min(to);
        reasons.push(reason);
    };

    match os {
        None => lower(Usability::No, Reason::UnknownSystem, &mut reasons),
        Some(os) => match rules.route_status(os, backend) {
            Some(RouteStatus::Allowed) => {}
            Some(RouteStatus::Limited { why }) => lower(
                Usability::Limited,
                Reason::RouteLimited { backend, why },
                &mut reasons,
            ),
            Some(RouteStatus::Blocked { why }) => lower(
                Usability::No,
                Reason::RouteBlocked { backend, os, why },
                &mut reasons,
            ),
            None => lower(
                Usability::No,
                Reason::RouteNotListed { backend, os },
                &mut reasons,
            ),
        },
    }
    if device.kind == GraphicsKind::Software {
        let rule = rules.software_adapters;
        let to = match rule {
            SoftwareRule::TestsOnly => Usability::Limited,
            SoftwareRule::Refused => Usability::No,
        };
        lower(to, Reason::SoftwareAdapter { rule }, &mut reasons);
    }
    let offered = route.capabilities;
    let required = rules.required;
    if required.compute_shaders && !offered.compute_shaders {
        lower(
            Usability::No,
            Reason::NoComputeShaders { backend },
            &mut reasons,
        );
    }
    if offered.max_storage_buffers_per_shader_stage < required.min_storage_buffers_per_shader_stage
    {
        lower(
            Usability::No,
            Reason::TooFewStorageBuffers {
                backend,
                found: offered.max_storage_buffers_per_shader_stage,
                needed: required.min_storage_buffers_per_shader_stage,
            },
            &mut reasons,
        );
    }
    if offered.max_compute_invocations_per_workgroup
        < required.min_compute_invocations_per_workgroup
    {
        lower(
            Usability::No,
            Reason::TooFewComputeInvocations {
                backend,
                found: offered.max_compute_invocations_per_workgroup,
                needed: required.min_compute_invocations_per_workgroup,
            },
            &mut reasons,
        );
    }

    let verified = os.is_some_and(|os| {
        rules.verified.iter().any(|seen| {
            seen.os == os
                && seen.backend == backend
                && seen.vendor == device.vendor
                && seen.kind == device.kind
        })
    });
    let notes = if verified || usability == Usability::No {
        Vec::new()
    } else {
        vec![Note::NotVerifiedOnSuchHardware {
            backend,
            vendor: device.vendor,
            kind: device.kind,
        }]
    };
    RouteVerdict {
        backend,
        usability,
        reasons,
        notes,
    }
}

/// The verdict for an accelerator: EasyLabs has no way to compute on one yet.
fn accelerator_verdict(device: &Accelerator) -> Verdict {
    let mut reasons = vec![Reason::NoComputePath];
    if let DeviceStatus::Problem { code } = device.status {
        reasons.push(Reason::DeviceProblem { code });
    }
    Verdict {
        device: DeviceRef::Accelerator {
            id: device.id.clone(),
        },
        usability: Usability::No,
        best_backend: None,
        reasons,
        routes: Vec::new(),
        may_be_same_as: Vec::new(),
    }
}

/// The standard device: the first fully usable device in the order of preference.
fn recommend(inventory: &Inventory, verdicts: &[Verdict], rules: &Rules) -> Recommendation {
    for preference in &rules.preference {
        if *preference == Preference::Processor {
            return Recommendation {
                device: DeviceRef::Processor,
                backend: None,
                because: RecommendReason::Preferred {
                    preference: Preference::Processor,
                },
            };
        }
        let best = inventory
            .graphics
            .iter()
            .filter(|device| Preference::of_graphics(device.kind) == Some(*preference))
            .filter_map(|device| {
                let verdict = verdicts.iter().find(|verdict| {
                    verdict.device
                        == DeviceRef::Graphics {
                            id: device.id.clone(),
                        }
                })?;
                (verdict.usability == Usability::Yes).then_some((device, verdict))
            })
            // The most known memory first; unknown counts as none. Ties keep their order.
            .min_by_key(|(device, _)| std::cmp::Reverse(device.memory.bytes().unwrap_or(0)));
        if let Some((_, verdict)) = best {
            return Recommendation {
                device: verdict.device.clone(),
                backend: verdict.best_backend,
                because: RecommendReason::Preferred {
                    preference: *preference,
                },
            };
        }
    }
    Recommendation {
        device: DeviceRef::Processor,
        backend: None,
        because: RecommendReason::ProcessorFallback,
    }
}
