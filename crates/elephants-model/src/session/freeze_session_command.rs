use super::{SessionRejection, SessionState, ViewSession, ViewSessionEvent};
use crate::CurrentPrincipal;
use alchemy_domain_test::{Command, Cx, Handles, Message};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = SessionRejection)]
pub struct FreezeSession {
    pub session_id: String,
}

impl Handles<FreezeSession> for ViewSession {
    fn target(command: &FreezeSession) -> String {
        command.session_id.clone()
    }

    fn decide(
        state: &SessionState,
        cmd: &FreezeSession,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<ViewSessionEvent>, SessionRejection> {
        if !matches!(state, SessionState::Active(_)) {
            return Err(SessionRejection::NotActive);
        }
        match cx.context() {
            CurrentPrincipal::Owner(_) => {}
            CurrentPrincipal::SessionAgent { session_id } if session_id == &cmd.session_id => {}
            _ => return Err(SessionRejection::Forbidden),
        }
        Ok(vec![ViewSessionEvent::SessionFrozen {
            by: cx.context().clone(),
        }])
    }
}
