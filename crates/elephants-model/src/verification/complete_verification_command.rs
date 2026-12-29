use super::{VerificationEvent, VerificationRejection, VerificationRun, VerificationState};
use crate::CurrentPrincipal;
use alchemy_domain_test::{Command, Cx, Handles, Message, Redacted};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = VerificationRejection)]
pub struct CompleteVerification {
    pub verification_id: String,
    pub passed: bool,
    pub failed_handles: Vec<String>,
    pub raw_detail: Redacted<String>,
}

impl Handles<CompleteVerification> for VerificationRun {
    fn target(command: &CompleteVerification) -> String {
        command.verification_id.clone()
    }

    fn decide(
        state: &VerificationState,
        cmd: &CompleteVerification,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<VerificationEvent>, VerificationRejection> {
        if !matches!(cx.context(), CurrentPrincipal::Verifier(_)) {
            return Err(VerificationRejection::Forbidden);
        }
        let VerificationState::Running(running) = state else {
            return Err(VerificationRejection::NotRunning);
        };
        Ok(vec![VerificationEvent::VerificationCompleted {
            by: cx.context().clone(),
            target_session_id: running.target_session_id.clone(),
            delta_digest: running.delta_digest.clone(),
            passed: cmd.passed,
            failed_handles: cmd.failed_handles.clone(),
            raw_detail: cmd.raw_detail.clone(),
        }])
    }
}
