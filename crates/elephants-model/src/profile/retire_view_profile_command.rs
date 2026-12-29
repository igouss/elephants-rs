use super::{ProfileRejection, ProfileState, ViewProfile, ViewProfileEvent};
use crate::CurrentPrincipal;
use alchemy_domain_test::{Command, Cx, Handles, Message};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = ProfileRejection)]
pub struct RetireViewProfile {
    pub profile_id: String,
}

impl Handles<RetireViewProfile> for ViewProfile {
    fn target(command: &RetireViewProfile) -> String {
        command.profile_id.clone()
    }

    fn decide(
        state: &ProfileState,
        _: &RetireViewProfile,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<Vec<ViewProfileEvent>, ProfileRejection> {
        if !matches!(cx.context(), CurrentPrincipal::Owner(_)) {
            return Err(ProfileRejection::Forbidden);
        }
        if !matches!(state, ProfileState::Active(_)) {
            return Err(ProfileRejection::NotActive);
        }
        Ok(vec![ViewProfileEvent::ViewProfileRetired {
            by: cx.context().clone(),
        }])
    }
}
