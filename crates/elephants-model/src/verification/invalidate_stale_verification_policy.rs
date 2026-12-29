use super::{InvalidateVerification, SessionVerifications};
use crate::CurrentPrincipal;
use crate::session::{ViewSession, ViewSessionEvent};
use alchemy_domain_test::{Effects, Policy, Reacts, Trigger};

/// Whenever a `ViewSession` records a new delta, invalidate any verification
/// run targeting that session bound to an older `delta_digest`.
#[derive(Debug, Policy)]
#[policy(sources(ViewSession))]
pub struct InvalidateStaleVerification;

impl Reacts<ViewSession> for InvalidateStaleVerification {
    fn reacts_to(event: &ViewSessionEvent) -> bool {
        matches!(event, ViewSessionEvent::DeltaRecorded { .. })
    }

    async fn react(&self, cx: Effects, trigger: Trigger<ViewSession>) {
        let ViewSessionEvent::DeltaRecorded { delta_digest, .. } = trigger.event else {
            return;
        };
        let session_id = String::from(trigger.source.id());
        let Some(tracked) = cx.view(SessionVerifications, &session_id).await else {
            return;
        };
        for run in tracked.active_runs {
            if run.delta_digest != delta_digest {
                let _ = cx
                    .with(CurrentPrincipal::System(
                        "InvalidateStaleVerification".into(),
                    ))
                    .send(InvalidateVerification {
                        verification_id: run.verification_id,
                        reason: "session delta changed".into(),
                    })
                    .await;
            }
        }
    }
}
