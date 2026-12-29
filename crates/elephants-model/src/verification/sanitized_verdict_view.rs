use super::{VerificationEvent, VerificationRun};
use crate::{CurrentPrincipal, Forbidden};
use alchemy_domain_test::read::{ReadRequest, Validates};
use alchemy_domain_test::{Fold, Folds, Message, View};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Message)]
pub enum VerdictStatus {
    #[default]
    Pending,
    Running,
    Completed,
    Invalidated,
}

/// Sanitized verification verdict exposed across the membrane (`inv:verify.no_raw_leak_to_agent`).
///
/// Structurally omits `raw_detail` and verification mount plans so a candidate
/// agent reading this view can never observe holdout inputs or logs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub struct SanitizedVerdict {
    pub target_session_id: Option<String>,
    pub delta_digest: Option<String>,
    pub status: VerdictStatus,
    pub passed: Option<bool>,
    pub failed_handles: Vec<String>,
}

#[derive(Debug, View)]
#[view(
    state = SanitizedVerdict,
    event = VerificationEvent,
    sources(VerificationRun),
    context = CurrentPrincipal,
    rejection = Forbidden,
)]
pub struct SanitizedVerdictView;

impl Folds<VerificationRun> for SanitizedVerdictView {
    fn fold(mut verdict: SanitizedVerdict, fold: &Fold<'_, VerificationRun>) -> SanitizedVerdict {
        match fold.event {
            VerificationEvent::VerificationScheduled {
                target_session_id,
                delta_digest,
                ..
            } => {
                verdict.target_session_id = Some(target_session_id.clone());
                verdict.delta_digest = Some(delta_digest.clone());
                verdict.status = VerdictStatus::Running;
            }
            VerificationEvent::VerificationCompleted {
                passed,
                failed_handles,
                ..
            } => {
                verdict.status = VerdictStatus::Completed;
                verdict.passed = Some(*passed);
                verdict.failed_handles.clone_from(failed_handles);
            }
            VerificationEvent::VerificationInvalidated { .. } => {
                verdict.status = VerdictStatus::Invalidated;
            }
        }
        verdict
    }
}

impl Validates<SanitizedVerdictView> for SanitizedVerdictView {
    fn validate(
        &self,
        read: &ReadRequest<'_, CurrentPrincipal>,
        verdict: Option<&SanitizedVerdict>,
    ) -> Result<(), Forbidden> {
        match read.context() {
            CurrentPrincipal::Owner(_) | CurrentPrincipal::Verifier(_) => Ok(()),
            CurrentPrincipal::SessionAgent { session_id }
                if verdict
                    .and_then(|v| v.target_session_id.as_deref())
                    .is_some_and(|id| id == session_id) =>
            {
                Ok(())
            }
            _ => Err(Forbidden::new(
                "caller may not read this verification verdict",
            )),
        }
    }
}
