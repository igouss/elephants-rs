use super::{VerificationEvent, VerificationRejection, VerificationRun, VerificationState};
use crate::CurrentPrincipal;
use alchemy_domain_test::{Command, Cx, Handles, Message};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = VerificationRejection)]
pub struct InvalidateVerification {
    pub verification_id: String,
    pub reason: String,
}

impl Handles<InvalidateVerification> for VerificationRun {
    fn target(command: &InvalidateVerification) -> String {
        command.verification_id.clone()
    }

    fn decide(
        state: &VerificationState,
        cmd: &InvalidateVerification,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<VerificationEvent>, VerificationRejection> {
        if !matches!(
            cx.context(),
            CurrentPrincipal::Owner(_) | CurrentPrincipal::System(_)
        ) {
            return Err(VerificationRejection::Forbidden);
        }
        let target_session_id = match state {
            VerificationState::Running(r) => r.target_session_id.clone(),
            VerificationState::Completed(c) => c.target_session_id.clone(),
            VerificationState::Pending | VerificationState::Invalidated => {
                return Err(VerificationRejection::AlreadyTerminal);
            }
        };
        Ok(vec![VerificationEvent::VerificationInvalidated {
            by: cx.context().clone(),
            target_session_id,
            reason: cmd.reason.clone(),
        }])
    }
}
