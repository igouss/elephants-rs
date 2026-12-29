use super::{SessionRejection, SessionState, ViewSession, ViewSessionEvent};
use crate::{CurrentPrincipal, DeltaEntry, to_core_entries};
use alchemy_domain_test::{Command, Cx, Handles, Message};
use elephants_core as core;

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = SessionRejection)]
pub struct RecordDelta {
    pub session_id: String,
    pub entries: Vec<DeltaEntry>,
}

impl Handles<RecordDelta> for ViewSession {
    fn target(command: &RecordDelta) -> String {
        command.session_id.clone()
    }

    fn decide(
        state: &SessionState,
        cmd: &RecordDelta,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<ViewSessionEvent>, SessionRejection> {
        let SessionState::Active(live) = state else {
            return Err(SessionRejection::NotActive);
        };
        match cx.context() {
            CurrentPrincipal::Owner(_) => {}
            CurrentPrincipal::SessionAgent { session_id } if session_id == &cmd.session_id => {}
            _ => return Err(SessionRejection::Forbidden),
        }
        let core_plan: core::MountPlan = live.mount_plan.clone().into();
        let digest = match core::validate_delta(&core_plan, &to_core_entries(&cmd.entries)) {
            Ok(d) => d,
            Err(
                core::CoreError::InvalidPath { .. } | core::CoreError::DuplicateDeltaPath { .. },
            ) => {
                return Err(SessionRejection::InvalidPathPattern);
            }
            Err(_) => return Err(SessionRejection::WriteBoundaryViolation),
        };
        Ok(vec![ViewSessionEvent::DeltaRecorded {
            by: cx.context().clone(),
            entries: cmd.entries.clone(),
            delta_digest: digest,
        }])
    }
}
