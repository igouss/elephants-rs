use super::{DefineViewProfile, RetireViewProfile, UpdateViewProfile};
use crate::{BaseMode, CurrentPrincipal, OverlaySpec, PathRule, PromotionGate};
use alchemy_domain_test::aggregate::Transition;
use alchemy_domain_test::{Aggregate, Block, Envelope, Invariant, Message, rule};
use elephants_core as core;

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum ViewProfileEvent {
    ViewProfileDefined {
        by: CurrentPrincipal,
        repo_id: String,
        label: String,
        base_mode: BaseMode,
        rules: Vec<PathRule>,
        overlays: Vec<OverlaySpec>,
        seal_vcs: bool,
        can_verify: bool,
        promotion_gate: PromotionGate,
    },
    ViewProfileUpdated {
        by: CurrentPrincipal,
        label: String,
        base_mode: BaseMode,
        rules: Vec<PathRule>,
        overlays: Vec<OverlaySpec>,
        seal_vcs: bool,
        can_verify: bool,
        promotion_gate: PromotionGate,
        revision: u32,
    },
    ViewProfileRetired {
        by: CurrentPrincipal,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct ActiveProfile {
    pub repo_id: String,
    pub label: String,
    pub base_mode: BaseMode,
    pub rules: Vec<PathRule>,
    pub overlays: Vec<OverlaySpec>,
    pub seal_vcs: bool,
    pub can_verify: bool,
    pub promotion_gate: PromotionGate,
    pub revision: u32,
}

impl ActiveProfile {
    #[must_use]
    pub fn to_core_spec(&self) -> core::ProfileSpec {
        core::ProfileSpec {
            repo_id: self.repo_id.clone(),
            label: self.label.clone(),
            base_mode: self.base_mode.into(),
            rules: self.rules.iter().cloned().map(Into::into).collect(),
            overlays: self.overlays.iter().cloned().map(Into::into).collect(),
            seal_vcs: self.seal_vcs,
            can_verify: self.can_verify,
            promotion_gate: self.promotion_gate.clone().into(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub enum ProfileState {
    #[default]
    Undefined,
    Active(ActiveProfile),
    Retired,
}

impl ProfileState {
    #[must_use]
    pub fn as_active(&self) -> Option<&ActiveProfile> {
        match self {
            Self::Active(p) => Some(p),
            Self::Undefined | Self::Retired => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum ProfileRejection {
    AlreadyDefined,
    NotActive,
    Forbidden,
    InvalidPathPattern,
    UnsealedVcsWithHiddenPaths,
}

#[derive(Debug, Block)]
pub struct ViewProfile;

impl Aggregate for ViewProfile {
    type State = ProfileState;
    type Event = ViewProfileEvent;
    type Commands = (DefineViewProfile, UpdateViewProfile, RetireViewProfile);

    fn evolve(state: ProfileState, event: &ViewProfileEvent, _: &Envelope<'_>) -> ProfileState {
        match (state, event) {
            (
                _,
                ViewProfileEvent::ViewProfileDefined {
                    repo_id,
                    label,
                    base_mode,
                    rules,
                    overlays,
                    seal_vcs,
                    can_verify,
                    promotion_gate,
                    ..
                },
            ) => ProfileState::Active(ActiveProfile {
                repo_id: repo_id.clone(),
                label: label.clone(),
                base_mode: *base_mode,
                rules: rules.clone(),
                overlays: overlays.clone(),
                seal_vcs: *seal_vcs,
                can_verify: *can_verify,
                promotion_gate: promotion_gate.clone(),
                revision: 1,
            }),
            (
                ProfileState::Active(mut active),
                ViewProfileEvent::ViewProfileUpdated {
                    label,
                    base_mode,
                    rules,
                    overlays,
                    seal_vcs,
                    can_verify,
                    promotion_gate,
                    revision,
                    ..
                },
            ) => {
                active.label.clone_from(label);
                active.base_mode = *base_mode;
                active.rules.clone_from(rules);
                active.overlays.clone_from(overlays);
                active.seal_vcs = *seal_vcs;
                active.can_verify = *can_verify;
                active.promotion_gate.clone_from(promotion_gate);
                active.revision = *revision;
                ProfileState::Active(active)
            }
            (_, ViewProfileEvent::ViewProfileRetired { .. }) => ProfileState::Retired,
            (state, _) => state,
        }
    }

    fn invariants() -> Vec<Invariant<ProfileState>> {
        vec![
            // covers: inv:view.vcs_store_sealed
            Invariant::new(
                "HiddenPathsSealVcs",
                rule!(|state| match state {
                    ProfileState::Active(p) => {
                        let core_rules: Vec<core::PathRule> =
                            p.rules.iter().cloned().map(Into::into).collect();
                        !core::has_hidden_rules(&core_rules) || p.seal_vcs
                    }
                    ProfileState::Undefined | ProfileState::Retired => true,
                }),
            ),
            // covers: inv:view.hidden_invisible
            Invariant::new(
                "CanonicalPatternsOnly",
                rule!(|state| match state {
                    ProfileState::Active(p) => core::validate_profile(&p.to_core_spec()).is_ok(),
                    ProfileState::Undefined | ProfileState::Retired => true,
                }),
            ),
        ]
    }

    fn transitions() -> Vec<Transition<Self>> {
        vec![
            Transition::new(
                "RetiredProfileStaysRetired",
                rule!(|step| {
                    !matches!(step.before(), ProfileState::Retired)
                        || matches!(step.after(), ProfileState::Retired)
                }),
            ),
            Transition::new(
                "OnlyOwnerChangesProfile",
                rule!(|step| {
                    step.events().iter().all(|event| match event {
                        ViewProfileEvent::ViewProfileDefined { by, .. }
                        | ViewProfileEvent::ViewProfileUpdated { by, .. }
                        | ViewProfileEvent::ViewProfileRetired { by } => {
                            matches!(by, CurrentPrincipal::Owner(_))
                        }
                    })
                }),
            ),
        ]
    }
}
