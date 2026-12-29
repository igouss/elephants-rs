use super::{SessionState, ViewSession, ViewSessionEvent};
use crate::{CurrentPrincipal, MountPlan, PromotionGate, is_attenuation, is_gate_attenuation};
use alchemy_domain_test::decision::{Decision, DecisionTransition, Slot};
use alchemy_domain_test::{Command, Cx, Message, rule};

#[derive(Clone, Debug, PartialEq, Eq, Message, Command)]
#[command(context = CurrentPrincipal, rejection = ForkRejection)]
pub struct ForkViewSession {
    pub parent_session_id: String,
    pub child_session_id: String,
    pub child_label: String,
    pub child_mount_plan: MountPlan,
    pub child_promotion_gate: PromotionGate,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum ForkRejection {
    Forbidden,
    ParentNotForkable,
    ChildAlreadyExists,
    VisibilityWidening,
    PromotionGateWeakening,
}

#[derive(Debug)]
pub struct ForkSession;

impl Decision for ForkSession {
    type Command = ForkViewSession;
    type Reads = (Slot<ViewSession>, Slot<ViewSession>);

    fn reads(cmd: &ForkViewSession) -> (String, String) {
        (cmd.parent_session_id.clone(), cmd.child_session_id.clone())
    }

    fn decide(
        (parent, child): &mut Self::Reads,
        cmd: &ForkViewSession,
        cx: &Cx<'_, CurrentPrincipal>,
    ) -> Result<(), ForkRejection> {
        let Some(live_parent) = parent.state().as_live() else {
            return Err(ForkRejection::ParentNotForkable);
        };
        if !matches!(child.state(), SessionState::Uncreated) {
            return Err(ForkRejection::ChildAlreadyExists);
        }
        match cx.context() {
            CurrentPrincipal::Owner(_) => {}
            CurrentPrincipal::SessionAgent { session_id } if session_id == parent.id() => {}
            _ => return Err(ForkRejection::Forbidden),
        }
        if !is_attenuation(&live_parent.mount_plan, &cmd.child_mount_plan) {
            return Err(ForkRejection::VisibilityWidening);
        }
        if !is_gate_attenuation(&live_parent.promotion_gate, &cmd.child_promotion_gate) {
            return Err(ForkRejection::PromotionGateWeakening);
        }
        child.record(ViewSessionEvent::SessionForked {
            by: cx.context().clone(),
            parent_session_id: parent.id().into(),
            profile_id: live_parent.profile_id.clone(),
            label: cmd.child_label.clone(),
            mount_plan: cmd.child_mount_plan.clone(),
            promotion_gate: cmd.child_promotion_gate.clone(),
        });
        Ok(())
    }

    fn transitions() -> Vec<DecisionTransition<Self>> {
        vec![
            // covers: inv:view.no_visibility_widening
            DecisionTransition::new(
                "ChildNeverWidensParentVisibility",
                rule!(|step| {
                    let (parent, child) = step.after();
                    match (
                        parent.state().as_live(),
                        child.state().mount_plan(),
                        child.state().promotion_gate(),
                    ) {
                        (Some(p), Some(c_plan), Some(c_gate)) => {
                            is_attenuation(&p.mount_plan, c_plan)
                                && is_gate_attenuation(&p.promotion_gate, c_gate)
                        }
                        _ => false,
                    }
                }),
            ),
        ]
    }
}
