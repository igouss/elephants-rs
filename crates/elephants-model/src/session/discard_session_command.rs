use super::{SessionRejection, SessionState, ViewSession, ViewSessionEvent};
use crate::CurrentPrincipal;
use alchemy_domain_test::{Command, Cx, Handles, Message};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = SessionRejection)]
pub struct DiscardSession {
    pub session_id: String,
}

impl Handles<DiscardSession> for ViewSession {
    fn target(command: &DiscardSession) -> String {
        command.session_id.clone()
    }

    fn decide(
        state: &SessionState,
        _: &DiscardSession,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<ViewSessionEvent>, SessionRejection> {
        if !matches!(cx.context(), CurrentPrincipal::Owner(_)) {
            return Err(SessionRejection::Forbidden);
        }
        if !matches!(state, SessionState::Active(_) | SessionState::Frozen(_)) {
            return Err(SessionRejection::NotDiscardable);
        }
        Ok(vec![ViewSessionEvent::SessionDiscarded {
            by: cx.context().clone(),
        }])
    }
}
