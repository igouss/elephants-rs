use super::{VerificationEvent, VerificationRun};
use alchemy_domain_test::aggregate::Ref;
use alchemy_domain_test::view::To;
use alchemy_domain_test::{Fold, Folds, Message, View};

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct TrackedVerification {
    pub verification_id: String,
    pub delta_digest: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub struct SessionVerificationsState {
    pub active_runs: Vec<TrackedVerification>,
}

/// Internal index view mapping `target_session_id` -> live/completed verification runs,
/// used by `InvalidateStaleVerification` to invalidate runs when a session records a new delta.
#[derive(Debug, View)]
#[view(
    state = SessionVerificationsState,
    event = VerificationEvent,
    sources(VerificationRun),
)]
pub struct SessionVerifications;

impl Folds<VerificationRun> for SessionVerifications {
    fn keys(_: &Ref<VerificationRun>, event: &VerificationEvent, (): &()) -> Vec<To> {
        let target = match event {
            VerificationEvent::VerificationScheduled {
                target_session_id, ..
            }
            | VerificationEvent::VerificationCompleted {
                target_session_id, ..
            }
            | VerificationEvent::VerificationInvalidated {
                target_session_id, ..
            } => target_session_id,
        };
        vec![To::key(target)]
    }

    fn fold(
        mut state: SessionVerificationsState,
        fold: &Fold<'_, VerificationRun>,
    ) -> SessionVerificationsState {
        let run_id = String::from(fold.source.id());
        match fold.event {
            VerificationEvent::VerificationScheduled { delta_digest, .. } => {
                if !state
                    .active_runs
                    .iter()
                    .any(|r| r.verification_id == run_id)
                {
                    state.active_runs.push(TrackedVerification {
                        verification_id: run_id,
                        delta_digest: delta_digest.clone(),
                    });
                }
            }
            VerificationEvent::VerificationInvalidated { .. } => {
                state.active_runs.retain(|r| r.verification_id != run_id);
            }
            VerificationEvent::VerificationCompleted { .. } => {}
        }
        state
    }
}
