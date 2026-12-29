use super::{CompleteVerification, InvalidateVerification};
use crate::{AccessLevel, CurrentPrincipal, MountPlan};
use alchemy_domain_test::aggregate::Transition;
use alchemy_domain_test::{Aggregate, Block, Envelope, Invariant, Message, Redacted, rule};

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum VerificationEvent {
    VerificationScheduled {
        by: CurrentPrincipal,
        target_session_id: String,
        verifier_profile_id: String,
        delta_digest: String,
        verification_mount_plan: MountPlan,
    },
    VerificationCompleted {
        by: CurrentPrincipal,
        target_session_id: String,
        delta_digest: String,
        passed: bool,
        failed_handles: Vec<String>,
        raw_detail: Redacted<String>,
    },
    VerificationInvalidated {
        by: CurrentPrincipal,
        target_session_id: String,
        reason: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct RunningVerification {
    pub target_session_id: String,
    pub verifier_profile_id: String,
    pub delta_digest: String,
    pub verification_mount_plan: MountPlan,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct CompletedVerification {
    pub target_session_id: String,
    pub verifier_profile_id: String,
    pub delta_digest: String,
    pub verification_mount_plan: MountPlan,
    pub passed: bool,
    pub failed_handles: Vec<String>,
    pub raw_detail: Redacted<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub enum VerificationState {
    #[default]
    Pending,
    Running(RunningVerification),
    Completed(CompletedVerification),
    Invalidated,
}

impl VerificationState {
    #[must_use]
    pub fn target_session_id(&self) -> Option<&str> {
        match self {
            Self::Running(r) => Some(r.target_session_id.as_str()),
            Self::Completed(c) => Some(c.target_session_id.as_str()),
            Self::Pending | Self::Invalidated => None,
        }
    }

    #[must_use]
    pub fn verification_mount_plan(&self) -> Option<&MountPlan> {
        match self {
            Self::Running(r) => Some(&r.verification_mount_plan),
            Self::Completed(c) => Some(&c.verification_mount_plan),
            Self::Pending | Self::Invalidated => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum VerificationRejection {
    Forbidden,
    NotRunning,
    AlreadyTerminal,
}

#[derive(Debug, Block)]
pub struct VerificationRun;

impl Aggregate for VerificationRun {
    type State = VerificationState;
    type Event = VerificationEvent;
    type Commands = (CompleteVerification, InvalidateVerification);

    fn evolve(
        state: VerificationState,
        event: &VerificationEvent,
        _: &Envelope<'_>,
    ) -> VerificationState {
        match (state, event) {
            (
                _,
                VerificationEvent::VerificationScheduled {
                    target_session_id,
                    verifier_profile_id,
                    delta_digest,
                    verification_mount_plan,
                    ..
                },
            ) => VerificationState::Running(RunningVerification {
                target_session_id: target_session_id.clone(),
                verifier_profile_id: verifier_profile_id.clone(),
                delta_digest: delta_digest.clone(),
                verification_mount_plan: verification_mount_plan.clone(),
            }),
            (
                VerificationState::Running(running),
                VerificationEvent::VerificationCompleted {
                    passed,
                    failed_handles,
                    raw_detail,
                    ..
                },
            ) => VerificationState::Completed(CompletedVerification {
                target_session_id: running.target_session_id,
                verifier_profile_id: running.verifier_profile_id,
                delta_digest: running.delta_digest,
                verification_mount_plan: running.verification_mount_plan,
                passed: *passed,
                failed_handles: failed_handles.clone(),
                raw_detail: raw_detail.clone(),
            }),
            (_, VerificationEvent::VerificationInvalidated { .. }) => {
                VerificationState::Invalidated
            }
            (state, _) => state,
        }
    }

    fn invariants() -> Vec<Invariant<VerificationState>> {
        vec![
            // covers: inv:verify.read_only_candidate
            Invariant::new(
                "VerifierMountsCandidateReadOnly",
                rule!(|state| match state.verification_mount_plan() {
                    Some(plan) => {
                        plan.upperdir.is_none()
                            && plan.lower_layers.len() >= 2
                            && plan
                                .rules
                                .iter()
                                .all(|r| r.access != AccessLevel::ReadWrite)
                            && plan
                                .overlays
                                .iter()
                                .all(|o| o.access != AccessLevel::ReadWrite)
                    }
                    None => true,
                }),
            ),
        ]
    }

    fn transitions() -> Vec<Transition<Self>> {
        vec![
            Transition::new(
                "OnlyVerifierCompletesRun",
                rule!(|step| {
                    step.events().iter().all(|ev| match ev {
                        VerificationEvent::VerificationCompleted { by, .. } => {
                            matches!(by, CurrentPrincipal::Verifier(_))
                        }
                        _ => true,
                    })
                }),
            ),
            Transition::new(
                "InvalidatedVerificationStaysInvalidated",
                rule!(|step| {
                    !matches!(step.before(), VerificationState::Invalidated)
                        || matches!(step.after(), VerificationState::Invalidated)
                }),
            ),
            Transition::new(
                "CompletedVerificationNeverRecompletes",
                rule!(|step| {
                    !matches!(step.before(), VerificationState::Completed(_))
                        || !step
                            .events()
                            .iter()
                            .any(|ev| matches!(ev, VerificationEvent::VerificationCompleted { .. }))
                }),
            ),
        ]
    }
}
