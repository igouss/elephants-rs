use super::{DiscardSession, FreezeSession, RecordDelta};
use crate::{
    CurrentPrincipal, DeltaEntry, MountPlan, PromotionGate, compute_delta_digest,
    delta_within_write_boundary,
};
use alchemy_domain_test::aggregate::Transition;
use alchemy_domain_test::{Aggregate, Block, Envelope, Invariant, Message, rule};
use elephants_core as core;

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum ViewSessionEvent {
    SessionOpened {
        by: CurrentPrincipal,
        profile_id: String,
        label: String,
        mount_plan: MountPlan,
        promotion_gate: PromotionGate,
    },
    SessionForked {
        by: CurrentPrincipal,
        parent_session_id: String,
        profile_id: String,
        label: String,
        mount_plan: MountPlan,
        promotion_gate: PromotionGate,
    },
    DeltaRecorded {
        by: CurrentPrincipal,
        entries: Vec<DeltaEntry>,
        delta_digest: String,
    },
    SessionFrozen {
        by: CurrentPrincipal,
    },
    SessionFoldedBack {
        by: CurrentPrincipal,
        target_vcs_ref: String,
        delta_digest: String,
        verification_id: Option<String>,
    },
    SessionDiscarded {
        by: CurrentPrincipal,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct LiveSession {
    pub profile_id: String,
    pub label: String,
    pub parent_session_id: Option<String>,
    pub mount_plan: MountPlan,
    pub promotion_gate: PromotionGate,
    pub delta_entries: Vec<DeltaEntry>,
    pub delta_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct FoldedSession {
    pub profile_id: String,
    pub parent_session_id: Option<String>,
    pub mount_plan: MountPlan,
    pub promotion_gate: PromotionGate,
    pub target_vcs_ref: String,
    pub delta_digest: String,
    pub verification_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub enum SessionState {
    #[default]
    Uncreated,
    Active(LiveSession),
    Frozen(LiveSession),
    FoldedBack(FoldedSession),
    Discarded,
}

impl SessionState {
    #[must_use]
    pub fn as_live(&self) -> Option<&LiveSession> {
        match self {
            Self::Active(s) | Self::Frozen(s) => Some(s),
            Self::Uncreated | Self::FoldedBack(_) | Self::Discarded => None,
        }
    }

    #[must_use]
    pub fn mount_plan(&self) -> Option<&MountPlan> {
        match self {
            Self::Active(s) | Self::Frozen(s) => Some(&s.mount_plan),
            Self::FoldedBack(s) => Some(&s.mount_plan),
            Self::Uncreated | Self::Discarded => None,
        }
    }

    #[must_use]
    pub fn promotion_gate(&self) -> Option<&PromotionGate> {
        match self {
            Self::Active(s) | Self::Frozen(s) => Some(&s.promotion_gate),
            Self::FoldedBack(s) => Some(&s.promotion_gate),
            Self::Uncreated | Self::Discarded => None,
        }
    }

    #[must_use]
    pub fn parent_session_id(&self) -> Option<&str> {
        match self {
            Self::Active(s) | Self::Frozen(s) => s.parent_session_id.as_deref(),
            Self::FoldedBack(s) => s.parent_session_id.as_deref(),
            Self::Uncreated | Self::Discarded => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum SessionRejection {
    NotActive,
    NotDiscardable,
    Forbidden,
    WriteBoundaryViolation,
    InvalidPathPattern,
}

#[derive(Debug, Block)]
pub struct ViewSession;

impl Aggregate for ViewSession {
    type State = SessionState;
    type Event = ViewSessionEvent;
    type Commands = (RecordDelta, FreezeSession, DiscardSession);

    fn evolve(state: SessionState, event: &ViewSessionEvent, _: &Envelope<'_>) -> SessionState {
        match (state, event) {
            (
                _,
                ViewSessionEvent::SessionOpened {
                    profile_id,
                    label,
                    mount_plan,
                    promotion_gate,
                    ..
                },
            ) => SessionState::Active(LiveSession {
                profile_id: profile_id.clone(),
                label: label.clone(),
                parent_session_id: None,
                mount_plan: mount_plan.clone(),
                promotion_gate: promotion_gate.clone(),
                delta_entries: Vec::new(),
                delta_digest: compute_delta_digest(&[]),
            }),
            (
                _,
                ViewSessionEvent::SessionForked {
                    parent_session_id,
                    profile_id,
                    label,
                    mount_plan,
                    promotion_gate,
                    ..
                },
            ) => SessionState::Active(LiveSession {
                profile_id: profile_id.clone(),
                label: label.clone(),
                parent_session_id: Some(parent_session_id.clone()),
                mount_plan: mount_plan.clone(),
                promotion_gate: promotion_gate.clone(),
                delta_entries: Vec::new(),
                delta_digest: compute_delta_digest(&[]),
            }),
            (
                SessionState::Active(mut live),
                ViewSessionEvent::DeltaRecorded {
                    entries,
                    delta_digest,
                    ..
                },
            ) => {
                live.delta_entries.clone_from(entries);
                live.delta_digest.clone_from(delta_digest);
                SessionState::Active(live)
            }
            (SessionState::Active(live), ViewSessionEvent::SessionFrozen { .. }) => {
                SessionState::Frozen(live)
            }
            (
                SessionState::Active(live) | SessionState::Frozen(live),
                ViewSessionEvent::SessionFoldedBack {
                    target_vcs_ref,
                    delta_digest,
                    verification_id,
                    ..
                },
            ) => SessionState::FoldedBack(FoldedSession {
                profile_id: live.profile_id,
                parent_session_id: live.parent_session_id,
                mount_plan: live.mount_plan,
                promotion_gate: live.promotion_gate,
                target_vcs_ref: target_vcs_ref.clone(),
                delta_digest: delta_digest.clone(),
                verification_id: verification_id.clone(),
            }),
            (_, ViewSessionEvent::SessionDiscarded { .. }) => SessionState::Discarded,
            (state, _) => state,
        }
    }

    fn invariants() -> Vec<Invariant<SessionState>> {
        vec![
            // covers: inv:view.write_boundary
            Invariant::new(
                "DeltaRespectsWriteBoundary",
                rule!(|state| match state {
                    SessionState::Active(live) | SessionState::Frozen(live) => {
                        delta_within_write_boundary(&live.mount_plan, &live.delta_entries)
                    }
                    SessionState::Uncreated
                    | SessionState::FoldedBack(_)
                    | SessionState::Discarded => true,
                }),
            ),
            // covers: inv:view.vcs_store_sealed
            Invariant::new(
                "SealedVcsNeverExposed",
                rule!(|state| match state.mount_plan() {
                    Some(plan) => {
                        let core_plan: core::MountPlan = plan.clone().into();
                        if core::has_hidden_rules(&core_plan.rules) {
                            core::effective_access(&core_plan, ".git/HEAD")
                                == Ok(core::AccessLevel::Hidden)
                                && core::effective_access(&core_plan, ".jj/repo/store")
                                    == Ok(core::AccessLevel::Hidden)
                        } else {
                            true
                        }
                    }
                    None => true,
                }),
            ),
        ]
    }

    fn transitions() -> Vec<Transition<Self>> {
        vec![
            Transition::new(
                "DiscardedSessionStaysDiscarded",
                rule!(|step| {
                    !matches!(step.before(), SessionState::Discarded)
                        || matches!(step.after(), SessionState::Discarded)
                }),
            ),
            Transition::new(
                "FoldedSessionNeverMutates",
                rule!(|step| {
                    !matches!(step.before(), SessionState::FoldedBack(_))
                        || step.before() == step.after()
                }),
            ),
            Transition::new(
                "OnlyOwnerApprovesFoldBack",
                rule!(|step| {
                    step.events().iter().all(|ev| match ev {
                        ViewSessionEvent::SessionFoldedBack { by, .. } => {
                            matches!(by, CurrentPrincipal::Owner(_))
                        }
                        _ => true,
                    })
                }),
            ),
        ]
    }
}
