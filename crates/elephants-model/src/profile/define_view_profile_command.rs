use super::{ProfileRejection, ProfileState, ViewProfile, ViewProfileEvent};
use crate::{BaseMode, CurrentPrincipal, OverlaySpec, PathRule, PromotionGate};
use alchemy_domain_test::{Command, Cx, Handles, Message};
use elephants_core as core;

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = ProfileRejection)]
pub struct DefineViewProfile {
    pub profile_id: String,
    pub repo_id: String,
    pub label: String,
    pub base_mode: BaseMode,
    pub rules: Vec<PathRule>,
    pub overlays: Vec<OverlaySpec>,
    pub seal_vcs: bool,
    pub can_verify: bool,
    pub promotion_gate: PromotionGate,
}

impl Handles<DefineViewProfile> for ViewProfile {
    fn target(command: &DefineViewProfile) -> String {
        command.profile_id.clone()
    }

    fn decide(
        state: &ProfileState,
        cmd: &DefineViewProfile,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<ViewProfileEvent>, ProfileRejection> {
        if !matches!(cx.context(), CurrentPrincipal::Owner(_)) {
            return Err(ProfileRejection::Forbidden);
        }
        if !matches!(state, ProfileState::Undefined) {
            return Err(ProfileRejection::AlreadyDefined);
        }
        let spec = core::ProfileSpec {
            repo_id: cmd.repo_id.clone(),
            label: cmd.label.clone(),
            base_mode: cmd.base_mode.into(),
            rules: cmd.rules.iter().cloned().map(Into::into).collect(),
            overlays: cmd.overlays.iter().cloned().map(Into::into).collect(),
            seal_vcs: cmd.seal_vcs,
            can_verify: cmd.can_verify,
            promotion_gate: cmd.promotion_gate.clone().into(),
        };
        if let Err(err) = core::validate_profile(&spec) {
            return Err(match err {
                core::CoreError::UnsealedVcsWithHiddenPaths => {
                    ProfileRejection::UnsealedVcsWithHiddenPaths
                }
                _ => ProfileRejection::InvalidPathPattern,
            });
        }
        Ok(vec![ViewProfileEvent::ViewProfileDefined {
            by: cx.context().clone(),
            repo_id: cmd.repo_id.clone(),
            label: cmd.label.clone(),
            base_mode: cmd.base_mode,
            rules: cmd.rules.clone(),
            overlays: cmd.overlays.clone(),
            seal_vcs: cmd.seal_vcs,
            can_verify: cmd.can_verify,
            promotion_gate: cmd.promotion_gate.clone(),
        }])
    }
}
