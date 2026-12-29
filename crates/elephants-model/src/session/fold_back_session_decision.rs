use super::{ViewSession, ViewSessionEvent};
use crate::verification::{VerificationRun, VerificationState};
use crate::{CurrentPrincipal, PromotionGate, delta_within_write_boundary};
use alchemy_domain_test::decision::{Decision, DecisionTransition, Slot};
use alchemy_domain_test::{Command, Cx, Message, rule};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = FoldBackRejection)]
pub struct FoldBackSessionCmd {
    pub session_id: String,
    pub target_vcs_ref: String,
    pub verification_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum FoldBackRejection {
    Forbidden,
    NotFoldable,
    WriteBoundaryViolation,
    VerificationRequired,
    VerificationMismatch,
    VerificationNotPassed,
    StaleVerification,
}

/// Unified atomic fold-back decision (`adr:unified-foldback-decision`).
///
/// Uses `Vec<Slot<VerificationRun>>` so ungated sessions (`PromotionGate::None`)
/// lock zero verification slots while gated sessions atomically verify a fresh,
/// passing `VerificationRun` matching the session's current `delta_digest`.
#[derive(Debug)]
pub struct FoldBackSession;

impl Decision for FoldBackSession {
    type Command = FoldBackSessionCmd;
    type Reads = (Slot<ViewSession>, Vec<Slot<VerificationRun>>);

    fn reads(cmd: &FoldBackSessionCmd) -> (String, Vec<String>) {
        let runs = cmd.verification_id.clone().into_iter().collect();
        (cmd.session_id.clone(), runs)
    }

    fn decide(
        (session, runs): &mut Self::Reads,
        cmd: &FoldBackSessionCmd,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<(), FoldBackRejection> {
        if !matches!(cx.context(), CurrentPrincipal::Owner(_)) {
            return Err(FoldBackRejection::Forbidden);
        }
        let Some(live) = session.state().as_live() else {
            return Err(FoldBackRejection::NotFoldable);
        };
        if !delta_within_write_boundary(&live.mount_plan, &live.delta_entries) {
            return Err(FoldBackRejection::WriteBoundaryViolation);
        }

        let verified_id = match &live.promotion_gate {
            PromotionGate::None => None,
            PromotionGate::RequiresVerification {
                verifier_profile_id,
            } => {
                let Some(run_slot) = runs.first() else {
                    return Err(FoldBackRejection::VerificationRequired);
                };
                let VerificationState::Completed(completed) = run_slot.state() else {
                    return Err(FoldBackRejection::VerificationNotPassed);
                };
                if completed.target_session_id != session.id()
                    || &completed.verifier_profile_id != verifier_profile_id
                {
                    return Err(FoldBackRejection::VerificationMismatch);
                }
                if completed.delta_digest != live.delta_digest {
                    return Err(FoldBackRejection::StaleVerification);
                }
                if !completed.passed {
                    return Err(FoldBackRejection::VerificationNotPassed);
                }
                Some(run_slot.id().into())
            }
        };

        let digest = live.delta_digest.clone();
        session.record(ViewSessionEvent::SessionFoldedBack {
            by: cx.context().clone(),
            target_vcs_ref: cmd.target_vcs_ref.clone(),
            delta_digest: digest,
            verification_id: verified_id,
        });
        Ok(())
    }

    fn transitions() -> Vec<DecisionTransition<Self>> {
        vec![
            // covers: inv:foldback.fresh_passing_eval
            DecisionTransition::new(
                "FoldBackRequiresFreshPassingVerification",
                rule!(|step| {
                    let (session_before, runs_before) = step.before();
                    let Some(live) = session_before.state().as_live() else {
                        return false;
                    };
                    match &live.promotion_gate {
                        PromotionGate::None => true,
                        PromotionGate::RequiresVerification {
                            verifier_profile_id,
                        } => runs_before.first().is_some_and(|run| match run.state() {
                            VerificationState::Completed(c) => {
                                c.passed
                                    && c.target_session_id == session_before.id()
                                    && &c.verifier_profile_id == verifier_profile_id
                                    && c.delta_digest == live.delta_digest
                            }
                            _ => false,
                        }),
                    }
                }),
            ),
        ]
    }
}
