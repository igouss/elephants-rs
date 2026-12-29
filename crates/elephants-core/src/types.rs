use serde::{Deserialize, Serialize};

/// Capability level for a projected path or overlay.
///
/// Ordered strictly from most restrictive to most permissive:
/// `Hidden < ReadOnly < ReadWrite`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AccessLevel {
    /// Absent from the guest (`ENOENT`, omitted from directory listings).
    Hidden,
    /// Readable from lower layers; mutations fail with `EROFS`.
    ReadOnly,
    /// Mutations routed to the per-session copy-on-write upperdir.
    ReadWrite,
}

/// How the read-only lower layer sources repository files.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BaseMode {
    /// Spike default: zero-copy read-only reads from the live host working tree.
    LiveWorkingTree,
}

/// Fold-back admission rule on a profile or session.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PromotionGate {
    /// Owner may fold back directly without a verification run.
    None,
    /// Fold-back requires a fresh, passing verification run executed under `verifier_profile_id`.
    RequiresVerification { verifier_profile_id: String },
}

/// Normalized path capability rule.
///
/// Patterns are either exact relative paths (`"Cargo.toml"`), subtree globs
/// (`"src/**"`), or the whole-tree wildcard (`"**"`).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PathRule {
    pub pattern: String,
    pub access: AccessLevel,
}

impl PathRule {
    #[must_use]
    pub fn new(pattern: impl Into<String>, access: AccessLevel) -> Self {
        Self {
            pattern: pattern.into(),
            access,
        }
    }

    #[must_use]
    pub fn hidden(pattern: impl Into<String>) -> Self {
        Self::new(pattern, AccessLevel::Hidden)
    }

    #[must_use]
    pub fn read_only(pattern: impl Into<String>) -> Self {
        Self::new(pattern, AccessLevel::ReadOnly)
    }

    #[must_use]
    pub fn read_write(pattern: impl Into<String>) -> Self {
        Self::new(pattern, AccessLevel::ReadWrite)
    }
}

/// Additive mount overlay (e.g. a private holdout dataset mounted only in verifier views).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OverlaySpec {
    pub mount_point: String,
    pub source_ref: String,
    pub access: AccessLevel,
}

/// Role-agnostic capability profile defined as data by a consuming workspace.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ProfileSpec {
    pub repo_id: String,
    /// Opaque workspace-chosen label (e.g. `"coder"`, `"architect"`, `"evaluator"`).
    pub label: String,
    pub base_mode: BaseMode,
    pub rules: Vec<PathRule>,
    pub overlays: Vec<OverlaySpec>,
    pub seal_vcs: bool,
    pub can_verify: bool,
    pub promotion_gate: PromotionGate,
}

/// Plain, role-agnostic mount specification passed to a generic sandbox/VFS engine.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct MountPlan {
    pub base_mode: BaseMode,
    /// Ordered read-only host layers (e.g. `[host_repo]` or `[host_repo, holdout, candidate_upperdir]`).
    pub lower_layers: Vec<String>,
    /// Per-sandbox writable copy-on-write delta directory (`None` for pure read-only mounts).
    pub upperdir: Option<String>,
    /// Separate ephemeral scratch mount (e.g. `/scratch`) excluded from CoW deltas.
    pub scratch_dir: Option<String>,
    pub rules: Vec<PathRule>,
    pub overlays: Vec<OverlaySpec>,
    pub seal_vcs: bool,
}

/// Kind of mutation recorded inside a session's copy-on-write upperdir.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum DeltaKind {
    Created,
    Modified,
    Deleted,
}

/// Normalized mutation entry extracted from a sandbox's CoW upperdir.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DeltaEntry {
    pub path: String,
    pub kind: DeltaKind,
}

/// Summary of a session's fold-back state for stateless validation over JSON-IR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldBackSummary {
    pub session_id: String,
    pub mount_plan: MountPlan,
    pub promotion_gate: PromotionGate,
    pub delta_entries: Vec<DeltaEntry>,
    pub delta_digest: String,
}

/// Summary of a verification run for stateless fold-back validation over JSON-IR.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationSummary {
    pub verification_id: String,
    pub target_session_id: String,
    pub verifier_profile_id: String,
    pub delta_digest: String,
    pub completed: bool,
    pub passed: bool,
}

/// Typed refusals produced by pure validation and planning functions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoreError {
    InvalidPath { path: String, reason: String },
    InvalidPattern { pattern: String, reason: String },
    UnsealedVcsWithHiddenPaths,
    VisibilityWidening,
    PromotionGateWeakening,
    WriteBoundaryViolation { path: String, access: AccessLevel },
    DuplicateDeltaPath { path: String },
    ProfileCannotVerify,
    EmptyLowerLayer,
    VerificationRequired,
    VerificationMismatch,
    VerificationNotCompleted,
    VerificationNotPassed,
    StaleVerification,
    DigestMismatch,
}
