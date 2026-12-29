#![forbid(unsafe_code)]

//! Pure, role-agnostic repository view and projection kernel.
//!
//! `elephants-core` compiles declarative capability profiles into plain
//! [`MountPlan`] specifications for generic sandbox/VFS engines, verifies
//! monotonic visibility attenuation across forks, checks copy-on-write deltas
//! against write boundaries, and exposes a canonical JSON-IR boundary for WASM
//! hosts.

pub mod algebra;
pub mod ir;
pub mod types;

pub use algebra::{
    canonicalize_pattern, canonicalize_rel_path, compile_mount_plan, compile_verification_plan,
    delta_digest, delta_within_write_boundary, effective_access, has_hidden_rules, is_attenuation,
    is_gate_attenuation, is_vcs_internal_path, validate_delta, validate_foldback, validate_fork,
    validate_profile,
};
pub use ir::{IrRequest, IrResponse, dispatch, dispatch_json};
pub use types::{
    AccessLevel, BaseMode, CoreError, DeltaEntry, DeltaKind, FoldBackSummary, MountPlan,
    OverlaySpec, PathRule, ProfileSpec, PromotionGate, VerificationSummary,
};
