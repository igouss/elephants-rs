use serde::{Deserialize, Serialize};

use crate::algebra::{
    compile_mount_plan, compile_verification_plan, effective_access, validate_delta,
    validate_foldback, validate_fork,
};
use crate::types::{
    AccessLevel, CoreError, DeltaEntry, FoldBackSummary, MountPlan, ProfileSpec, PromotionGate,
    VerificationSummary,
};

/// Canonical JSON-IR requests exported across the `elephants-wasm` boundary
/// (`adr:stateless-wasm-json-ir`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum IrRequest {
    CompileMountPlan {
        profile: ProfileSpec,
        host_repo_path: String,
        upperdir: Option<String>,
        scratch_dir: Option<String>,
    },
    ResolvePathAccess {
        plan: MountPlan,
        rel_path: String,
    },
    ValidateFork {
        parent_plan: MountPlan,
        parent_gate: PromotionGate,
        child_plan: MountPlan,
        child_gate: PromotionGate,
    },
    ValidateDelta {
        plan: MountPlan,
        entries: Vec<DeltaEntry>,
    },
    CompileVerificationPlan {
        verifier_profile: ProfileSpec,
        host_repo_path: String,
        candidate_upperdir: String,
        scratch_dir: String,
    },
    ValidateFoldback {
        session: FoldBackSummary,
        verification: Option<VerificationSummary>,
    },
}

/// Canonical JSON-IR responses returned by `dispatch` and `elephants-wasm`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum IrResponse {
    MountPlan { plan: MountPlan },
    PathAccess { access: AccessLevel },
    ForkAllowed,
    DeltaValid { digest: String },
    FoldbackAllowed,
    Refused { error: CoreError },
    MalformedInput { message: String },
}

/// Pure typed JSON-IR dispatcher.
#[must_use]
pub fn dispatch(request: IrRequest) -> IrResponse {
    match request {
        IrRequest::CompileMountPlan {
            profile,
            host_repo_path,
            upperdir,
            scratch_dir,
        } => match compile_mount_plan(&profile, host_repo_path, upperdir, scratch_dir) {
            Ok(plan) => IrResponse::MountPlan { plan },
            Err(error) => IrResponse::Refused { error },
        },
        IrRequest::ResolvePathAccess { plan, rel_path } => {
            match effective_access(&plan, &rel_path) {
                Ok(access) => IrResponse::PathAccess { access },
                Err(error) => IrResponse::Refused { error },
            }
        }
        IrRequest::ValidateFork {
            parent_plan,
            parent_gate,
            child_plan,
            child_gate,
        } => match validate_fork(&parent_plan, &parent_gate, &child_plan, &child_gate) {
            Ok(()) => IrResponse::ForkAllowed,
            Err(error) => IrResponse::Refused { error },
        },
        IrRequest::ValidateDelta { plan, entries } => match validate_delta(&plan, &entries) {
            Ok(digest) => IrResponse::DeltaValid { digest },
            Err(error) => IrResponse::Refused { error },
        },
        IrRequest::CompileVerificationPlan {
            verifier_profile,
            host_repo_path,
            candidate_upperdir,
            scratch_dir,
        } => match compile_verification_plan(
            &verifier_profile,
            host_repo_path,
            candidate_upperdir,
            scratch_dir,
        ) {
            Ok(plan) => IrResponse::MountPlan { plan },
            Err(error) => IrResponse::Refused { error },
        },
        IrRequest::ValidateFoldback {
            session,
            verification,
        } => match validate_foldback(&session, verification.as_ref()) {
            Ok(()) => IrResponse::FoldbackAllowed,
            Err(error) => IrResponse::Refused { error },
        },
    }
}

/// Pure JSON string entrypoint shared identically by native callers and `elephants-wasm`.
#[must_use]
pub fn dispatch_json(input: &str) -> String {
    let response = match serde_json::from_str::<IrRequest>(input) {
        Ok(request) => dispatch(request),
        Err(err) => IrResponse::MalformedInput {
            message: err.to_string(),
        },
    };
    serde_json::to_string(&response).unwrap_or_else(|err| {
        format!(r#"{{"status":"malformed_input","message":"serialization error: {err}"}}"#)
    })
}
