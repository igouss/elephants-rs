use crate::profile::ViewProfile;
use crate::session::{
    FoldBackSession, ForkSession, LaunchViewSession, SessionMountView, SessionState, ViewSession,
    ViewSessionEvent,
};
use crate::verification::{
    InvalidateStaleVerification, RawVerificationAuditView, SanitizedVerdictView,
    ScheduleVerification, SessionVerifications, VerificationRun, VerificationState,
};
use crate::{PromotionGate, is_attenuation, is_gate_attenuation};
use alchemy_domain_test::model::ModelBuilder;
use alchemy_domain_test::{DefinitionError, Model, rule};

/// Builds the complete `elephants-rs` reference domain model.
///
/// # Errors
/// Returns [`DefinitionError`] if the model declaration has any structural defect.
pub fn views() -> Result<Model, DefinitionError> {
    let blocks = Model::builder("Elephants")
        .aggregate(ViewProfile)
        .aggregate(ViewSession)
        .aggregate(VerificationRun)
        .decision(LaunchViewSession)
        .decision(ForkSession)
        .decision(ScheduleVerification)
        .decision(FoldBackSession)
        .view(SessionMountView)
        .view(SessionVerifications)
        .view(SanitizedVerdictView)
        .view(RawVerificationAuditView)
        .policy(|_| InvalidateStaleVerification);
    kept_by(blocks).build()
}

fn kept_by(blocks: ModelBuilder) -> ModelBuilder {
    blocks
        // covers: inv:view.no_visibility_widening
        .invariant(
            "ForksNeverWidenVisibility",
            rule!(|world| {
                let sessions: Vec<(String, SessionState)> = world
                    .instances(ViewSession)
                    .map(|(id, state)| (String::from(id.id()), state.clone()))
                    .collect();
                sessions.iter().all(|(_, child)| {
                    let Some(parent_id) = child.parent_session_id() else {
                        return true;
                    };
                    let Some((_, parent)) = sessions.iter().find(|(id, _)| id == parent_id) else {
                        return false;
                    };
                    match (
                        parent.mount_plan(),
                        child.mount_plan(),
                        parent.promotion_gate(),
                        child.promotion_gate(),
                    ) {
                        (Some(pp), Some(cp), Some(pg), Some(cg)) => {
                            is_attenuation(pp, cp) && is_gate_attenuation(pg, cg)
                        }
                        _ => true,
                    }
                })
            }),
        )
        // covers: inv:foldback.fresh_passing_eval
        .invariant(
            "NoFoldBackWithStaleOrFailedVerification",
            rule!(|world| {
                world.instances(ViewSession).all(|(session_id, state)| {
                    let SessionState::FoldedBack(folded) = state else {
                        return true;
                    };
                    match &folded.promotion_gate {
                        PromotionGate::None => true,
                        PromotionGate::RequiresVerification {
                            verifier_profile_id,
                        } => {
                            let Some(run_id) = folded.verification_id.as_deref() else {
                                return false;
                            };
                            world.instances(VerificationRun).any(|(id, vstate)| {
                                id.id() == run_id
                                    && matches!(
                                        vstate,
                                        VerificationState::Completed(c)
                                            if c.passed
                                                && c.target_session_id == session_id.id()
                                                && &c.verifier_profile_id == verifier_profile_id
                                                && c.delta_digest == folded.delta_digest
                                    )
                            })
                        }
                    }
                })
            }),
        )
        // covers: inv:view.write_boundary
        .invariant(
            "NoFoldBackViolatesWriteBoundary",
            rule!(|world| {
                world.events(ViewSession).all(|(session_id, event)| {
                    if !matches!(event, ViewSessionEvent::SessionFoldedBack { .. }) {
                        return true;
                    }
                    world.instances(ViewSession).any(|(id, state)| {
                        id.id() == session_id.id() && state.mount_plan().is_some()
                    })
                })
            }),
        )
        .relation(
            "VerificationTargetsExistingSession",
            (ViewSession, VerificationRun),
            rule!(|(session, run)| match run.state.target_session_id() {
                Some(target) if target == session.id() => {
                    !matches!(session.state, SessionState::Uncreated)
                }
                _ => true,
            }),
        )
        // Liveness sanity check: rules are not vacuously rejecting valid workflows.
        .sometimes(
            "SessionCanVerifyAndFoldBack",
            rule!(|world| {
                world.instances(ViewSession).any(|(_, state)| {
                    matches!(
                        state,
                        SessionState::FoldedBack(f) if f.verification_id.is_some()
                    )
                })
            }),
        )
}
