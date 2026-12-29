use alchemy_domain_test::{Message, RequestContext};

/// Caller identity supplied by request middleware for authorization and
/// guarded view reads (`docs/views.md`).
///
/// `elephants-rs` is completely role-agnostic: no hardcoded workflow roles
/// appear in `CurrentPrincipal`.
#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum CurrentPrincipal {
    /// Human workspace owner: manages profiles, launches/discards sessions,
    /// approves fold-backs, and reads raw verification audits.
    Owner(String),
    /// AI agent confined inside one projected sandbox session.
    SessionAgent { session_id: String },
    /// Ephemeral verification runner authorized to complete `VerificationRun`s
    /// and read raw verification audits.
    Verifier(String),
    /// Internal model policy/system actor.
    System(String),
}

impl RequestContext for CurrentPrincipal {}
