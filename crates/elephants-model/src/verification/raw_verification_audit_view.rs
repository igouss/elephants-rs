use super::{VerdictStatus, VerificationEvent, VerificationRun};
use crate::{CurrentPrincipal, Forbidden, MountPlan};
use alchemy_domain_test::read::{ReadRequest, Validates};
use alchemy_domain_test::{Fold, Folds, Message, Redacted, View};

/// Full verification audit view including redacted raw holdout logs and
/// verification mount plans.
///
/// Security boundary (`inv:verify.no_raw_leak_to_agent`): readable ONLY by
/// `Owner` and `Verifier`; every `SessionAgent` read is rejected with `Forbidden`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub struct RawVerificationAudit {
    pub target_session_id: Option<String>,
    pub verifier_profile_id: Option<String>,
    pub delta_digest: Option<String>,
    pub verification_mount_plan: Option<MountPlan>,
    pub status: VerdictStatus,
    pub passed: Option<bool>,
    pub failed_handles: Vec<String>,
    pub raw_detail: Option<Redacted<String>>,
}

#[derive(Debug, View)]
#[view(
    state = RawVerificationAudit,
    event = VerificationEvent,
    sources(VerificationRun),
    context = CurrentPrincipal,
    rejection = Forbidden,
)]
pub struct RawVerificationAuditView;

impl Folds<VerificationRun> for RawVerificationAuditView {
    fn fold(
        mut audit: RawVerificationAudit,
        fold: &Fold<'_, VerificationRun>,
    ) -> RawVerificationAudit {
        match fold.event {
            VerificationEvent::VerificationScheduled {
                target_session_id,
                verifier_profile_id,
                delta_digest,
                verification_mount_plan,
                ..
            } => {
                audit.target_session_id = Some(target_session_id.clone());
                audit.verifier_profile_id = Some(verifier_profile_id.clone());
                audit.delta_digest = Some(delta_digest.clone());
                audit.verification_mount_plan = Some(verification_mount_plan.clone());
                audit.status = VerdictStatus::Running;
            }
            VerificationEvent::VerificationCompleted {
                passed,
                failed_handles,
                raw_detail,
                ..
            } => {
                audit.status = VerdictStatus::Completed;
                audit.passed = Some(*passed);
                audit.failed_handles.clone_from(failed_handles);
                audit.raw_detail = Some(raw_detail.clone());
            }
            VerificationEvent::VerificationInvalidated { .. } => {
                audit.status = VerdictStatus::Invalidated;
            }
        }
        audit
    }
}

impl Validates<RawVerificationAuditView> for RawVerificationAuditView {
    fn validate(
        &self,
        read: &ReadRequest<'_, CurrentPrincipal>,
        _: Option<&RawVerificationAudit>,
    ) -> Result<(), Forbidden> {
        match read.context() {
            CurrentPrincipal::Owner(_) | CurrentPrincipal::Verifier(_) => Ok(()),
            CurrentPrincipal::SessionAgent { .. } | CurrentPrincipal::System(_) => Err(
                Forbidden::new("raw verification audit is forbidden to session agents"),
            ),
        }
    }
}
