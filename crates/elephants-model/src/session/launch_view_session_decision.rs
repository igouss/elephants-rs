use super::{SessionState, ViewSession, ViewSessionEvent};
use crate::profile::{ProfileState, ViewProfile};
use crate::{CurrentPrincipal, MountPlan};
use alchemy_domain_test::decision::{Decision, DecisionTransition, Slot};
use alchemy_domain_test::{Command, Cx, Message, rule};
use elephants_core as core;

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = LaunchRejection)]
pub struct LaunchViewSessionCmd {
    pub profile_id: String,
    pub session_id: String,
    pub host_repo_path: String,
    pub upperdir: Option<String>,
    pub scratch_dir: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum LaunchRejection {
    Forbidden,
    ProfileNotActive,
    SessionAlreadyExists,
    InvalidMountConfig,
}

#[derive(Debug)]
pub struct LaunchViewSession;

impl Decision for LaunchViewSession {
    type Command = LaunchViewSessionCmd;
    type Reads = (Slot<ViewProfile>, Slot<ViewSession>);

    fn reads(cmd: &LaunchViewSessionCmd) -> (String, String) {
        (cmd.profile_id.clone(), cmd.session_id.clone())
    }

    fn decide(
        (profile, session): &mut Self::Reads,
        cmd: &LaunchViewSessionCmd,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<(), LaunchRejection> {
        if !matches!(cx.context(), CurrentPrincipal::Owner(_)) {
            return Err(LaunchRejection::Forbidden);
        }
        let ProfileState::Active(active) = profile.state() else {
            return Err(LaunchRejection::ProfileNotActive);
        };
        if !matches!(session.state(), SessionState::Uncreated) {
            return Err(LaunchRejection::SessionAlreadyExists);
        }
        let compiled = core::compile_mount_plan(
            &active.to_core_spec(),
            cmd.host_repo_path.clone(),
            cmd.upperdir.clone(),
            cmd.scratch_dir.clone(),
        )
        .map_err(|_| LaunchRejection::InvalidMountConfig)?;
        let mount_plan: MountPlan = compiled.into();
        session.record(ViewSessionEvent::SessionOpened {
            by: cx.context().clone(),
            profile_id: profile.id().into(),
            label: active.label.clone(),
            mount_plan,
            promotion_gate: active.promotion_gate.clone(),
        });
        Ok(())
    }

    fn transitions() -> Vec<DecisionTransition<Self>> {
        vec![DecisionTransition::new(
            "OpenedSessionDerivedFromActiveProfile",
            rule!(|step| {
                let (profile_before, _) = step.before();
                let (_, session_after) = step.after();
                matches!(profile_before.state(), ProfileState::Active(_))
                    && matches!(session_after.state(), SessionState::Active(_))
            }),
        )]
    }
}
