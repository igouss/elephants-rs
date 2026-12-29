use super::{VerificationEvent, VerificationRun, VerificationState};
use crate::profile::{ProfileState, ViewProfile};
use crate::session::ViewSession;
use crate::{CurrentPrincipal, MountPlan};
use alchemy_domain_test::decision::{Decision, DecisionTransition, Slot};
use alchemy_domain_test::{Command, Cx, Message, rule};
use elephants_core as core;

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = ScheduleVerificationRejection)]
pub struct ScheduleVerificationCmd {
    pub verification_id: String,
    pub target_session_id: String,
    pub verifier_profile_id: String,
    pub host_repo_path: String,
    pub scratch_dir: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum ScheduleVerificationRejection {
    Forbidden,
    TargetNotVerifiable,
    ProfileCannotVerify,
    RunAlreadyExists,
    InvalidMountConfig,
}

#[derive(Debug)]
pub struct ScheduleVerification;

impl Decision for ScheduleVerification {
    type Command = ScheduleVerificationCmd;
    type Reads = (Slot<ViewSession>, Slot<ViewProfile>, Slot<VerificationRun>);

    fn reads(cmd: &ScheduleVerificationCmd) -> (String, String, String) {
        (
            cmd.target_session_id.clone(),
            cmd.verifier_profile_id.clone(),
            cmd.verification_id.clone(),
        )
    }

    fn decide(
        (session, profile, run): &mut Self::Reads,
        cmd: &ScheduleVerificationCmd,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<(), ScheduleVerificationRejection> {
        if !matches!(
            cx.context(),
            CurrentPrincipal::Owner(_) | CurrentPrincipal::System(_)
        ) {
            return Err(ScheduleVerificationRejection::Forbidden);
        }
        let Some(live) = session.state().as_live() else {
            return Err(ScheduleVerificationRejection::TargetNotVerifiable);
        };
        let Some(candidate_upperdir) = live.mount_plan.upperdir.clone() else {
            return Err(ScheduleVerificationRejection::TargetNotVerifiable);
        };
        let ProfileState::Active(verifier_profile) = profile.state() else {
            return Err(ScheduleVerificationRejection::ProfileCannotVerify);
        };
        if !verifier_profile.can_verify {
            return Err(ScheduleVerificationRejection::ProfileCannotVerify);
        }
        if !matches!(run.state(), VerificationState::Pending) {
            return Err(ScheduleVerificationRejection::RunAlreadyExists);
        }

        let compiled = core::compile_verification_plan(
            &verifier_profile.to_core_spec(),
            cmd.host_repo_path.clone(),
            candidate_upperdir,
            cmd.scratch_dir.clone(),
        )
        .map_err(|_| ScheduleVerificationRejection::InvalidMountConfig)?;
        let verification_mount_plan: MountPlan = compiled.into();

        run.record(VerificationEvent::VerificationScheduled {
            by: cx.context().clone(),
            target_session_id: session.id().into(),
            verifier_profile_id: profile.id().into(),
            delta_digest: live.delta_digest.clone(),
            verification_mount_plan,
        });
        Ok(())
    }

    fn transitions() -> Vec<DecisionTransition<Self>> {
        vec![DecisionTransition::new(
            "ScheduledVerificationPinsSessionDigest",
            rule!(|step| {
                let (session_before, _, _) = step.before();
                let (_, _, run_after) = step.after();
                match (session_before.state().as_live(), run_after.state()) {
                    (Some(live), VerificationState::Running(r)) => {
                        r.target_session_id == session_before.id()
                            && r.delta_digest == live.delta_digest
                    }
                    _ => false,
                }
            }),
        )]
    }
}
