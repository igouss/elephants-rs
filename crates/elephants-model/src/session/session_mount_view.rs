use super::{ViewSession, ViewSessionEvent};
use crate::{CurrentPrincipal, Forbidden, MountPlan, PromotionGate, compute_delta_digest};
use alchemy_domain_test::read::{ReadRequest, Validates};
use alchemy_domain_test::{Fold, Folds, Message, View};

#[derive(Clone, Debug, Default, PartialEq, Eq, Message)]
pub struct SessionMountSummary {
    pub session_id: Option<String>,
    pub profile_id: Option<String>,
    pub label: Option<String>,
    pub mount_plan: Option<MountPlan>,
    pub promotion_gate: Option<PromotionGate>,
    pub delta_digest: String,
    pub frozen: bool,
    pub folded_back: bool,
    pub discarded: bool,
}

/// Guarded read view of a session's compiled `MountPlan` and status.
///
/// Security boundary: readable only by `Owner` or the session's own `SessionAgent`.
#[derive(Debug, View)]
#[view(
    state = SessionMountSummary,
    event = ViewSessionEvent,
    sources(ViewSession),
    context = CurrentPrincipal,
    rejection = Forbidden,
)]
pub struct SessionMountView;

impl Folds<ViewSession> for SessionMountView {
    fn fold(mut summary: SessionMountSummary, fold: &Fold<'_, ViewSession>) -> SessionMountSummary {
        summary.session_id = Some(fold.source.id().into());
        match fold.event {
            ViewSessionEvent::SessionOpened {
                profile_id,
                label,
                mount_plan,
                promotion_gate,
                ..
            }
            | ViewSessionEvent::SessionForked {
                profile_id,
                label,
                mount_plan,
                promotion_gate,
                ..
            } => {
                summary.profile_id = Some(profile_id.clone());
                summary.label = Some(label.clone());
                summary.mount_plan = Some(mount_plan.clone());
                summary.promotion_gate = Some(promotion_gate.clone());
                summary.delta_digest = compute_delta_digest(&[]);
            }
            ViewSessionEvent::DeltaRecorded { delta_digest, .. } => {
                summary.delta_digest.clone_from(delta_digest);
            }
            ViewSessionEvent::SessionFrozen { .. } => summary.frozen = true,
            ViewSessionEvent::SessionFoldedBack { .. } => summary.folded_back = true,
            ViewSessionEvent::SessionDiscarded { .. } => summary.discarded = true,
        }
        summary
    }
}

impl Validates<SessionMountView> for SessionMountView {
    fn validate(
        &self,
        read: &ReadRequest<'_, CurrentPrincipal>,
        summary: Option<&SessionMountSummary>,
    ) -> Result<(), Forbidden> {
        match read.context() {
            CurrentPrincipal::Owner(_) => Ok(()),
            CurrentPrincipal::SessionAgent { session_id }
                if summary
                    .and_then(|s| s.session_id.as_deref())
                    .is_some_and(|id| id == session_id) =>
            {
                Ok(())
            }
            _ => Err(Forbidden::new(
                "caller may not read this session mount view",
            )),
        }
    }
}
