use alchemy_domain_test::Message;
use elephants_core as core;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Message)]
pub enum AccessLevel {
    Hidden,
    ReadOnly,
    ReadWrite,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Message)]
pub enum BaseMode {
    LiveWorkingTree,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub enum PromotionGate {
    None,
    RequiresVerification { verifier_profile_id: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct PathRule {
    pub pattern: String,
    pub access: AccessLevel,
}

impl PathRule {
    #[must_use]
    pub fn hidden(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            access: AccessLevel::Hidden,
        }
    }

    #[must_use]
    pub fn read_only(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            access: AccessLevel::ReadOnly,
        }
    }

    #[must_use]
    pub fn read_write(pattern: impl Into<String>) -> Self {
        Self {
            pattern: pattern.into(),
            access: AccessLevel::ReadWrite,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct OverlaySpec {
    pub mount_point: String,
    pub source_ref: String,
    pub access: AccessLevel,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct MountPlan {
    pub base_mode: BaseMode,
    pub lower_layers: Vec<String>,
    pub upperdir: Option<String>,
    pub scratch_dir: Option<String>,
    pub rules: Vec<PathRule>,
    pub overlays: Vec<OverlaySpec>,
    pub seal_vcs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Message)]
pub enum DeltaKind {
    Created,
    Modified,
    Deleted,
}

#[derive(Clone, Debug, PartialEq, Eq, Message)]
pub struct DeltaEntry {
    pub path: String,
    pub kind: DeltaKind,
}

impl From<AccessLevel> for core::AccessLevel {
    fn from(v: AccessLevel) -> Self {
        match v {
            AccessLevel::Hidden => Self::Hidden,
            AccessLevel::ReadOnly => Self::ReadOnly,
            AccessLevel::ReadWrite => Self::ReadWrite,
        }
    }
}

impl From<core::AccessLevel> for AccessLevel {
    fn from(v: core::AccessLevel) -> Self {
        match v {
            core::AccessLevel::Hidden => Self::Hidden,
            core::AccessLevel::ReadOnly => Self::ReadOnly,
            core::AccessLevel::ReadWrite => Self::ReadWrite,
        }
    }
}

impl From<BaseMode> for core::BaseMode {
    fn from(v: BaseMode) -> Self {
        match v {
            BaseMode::LiveWorkingTree => Self::LiveWorkingTree,
        }
    }
}

impl From<core::BaseMode> for BaseMode {
    fn from(v: core::BaseMode) -> Self {
        match v {
            core::BaseMode::LiveWorkingTree => Self::LiveWorkingTree,
        }
    }
}

impl From<PromotionGate> for core::PromotionGate {
    fn from(v: PromotionGate) -> Self {
        match v {
            PromotionGate::None => Self::None,
            PromotionGate::RequiresVerification {
                verifier_profile_id,
            } => Self::RequiresVerification {
                verifier_profile_id,
            },
        }
    }
}

impl From<core::PromotionGate> for PromotionGate {
    fn from(v: core::PromotionGate) -> Self {
        match v {
            core::PromotionGate::None => Self::None,
            core::PromotionGate::RequiresVerification {
                verifier_profile_id,
            } => Self::RequiresVerification {
                verifier_profile_id,
            },
        }
    }
}

impl From<PathRule> for core::PathRule {
    fn from(v: PathRule) -> Self {
        Self {
            pattern: v.pattern,
            access: v.access.into(),
        }
    }
}

impl From<core::PathRule> for PathRule {
    fn from(v: core::PathRule) -> Self {
        Self {
            pattern: v.pattern,
            access: v.access.into(),
        }
    }
}

impl From<OverlaySpec> for core::OverlaySpec {
    fn from(v: OverlaySpec) -> Self {
        Self {
            mount_point: v.mount_point,
            source_ref: v.source_ref,
            access: v.access.into(),
        }
    }
}

impl From<core::OverlaySpec> for OverlaySpec {
    fn from(v: core::OverlaySpec) -> Self {
        Self {
            mount_point: v.mount_point,
            source_ref: v.source_ref,
            access: v.access.into(),
        }
    }
}

impl From<MountPlan> for core::MountPlan {
    fn from(v: MountPlan) -> Self {
        Self {
            base_mode: v.base_mode.into(),
            lower_layers: v.lower_layers,
            upperdir: v.upperdir,
            scratch_dir: v.scratch_dir,
            rules: v.rules.into_iter().map(Into::into).collect(),
            overlays: v.overlays.into_iter().map(Into::into).collect(),
            seal_vcs: v.seal_vcs,
        }
    }
}

impl From<core::MountPlan> for MountPlan {
    fn from(v: core::MountPlan) -> Self {
        Self {
            base_mode: v.base_mode.into(),
            lower_layers: v.lower_layers,
            upperdir: v.upperdir,
            scratch_dir: v.scratch_dir,
            rules: v.rules.into_iter().map(Into::into).collect(),
            overlays: v.overlays.into_iter().map(Into::into).collect(),
            seal_vcs: v.seal_vcs,
        }
    }
}

impl From<DeltaKind> for core::DeltaKind {
    fn from(v: DeltaKind) -> Self {
        match v {
            DeltaKind::Created => Self::Created,
            DeltaKind::Modified => Self::Modified,
            DeltaKind::Deleted => Self::Deleted,
        }
    }
}

impl From<DeltaEntry> for core::DeltaEntry {
    fn from(v: DeltaEntry) -> Self {
        Self {
            path: v.path,
            kind: v.kind.into(),
        }
    }
}

#[must_use]
pub fn to_core_entries(entries: &[DeltaEntry]) -> Vec<core::DeltaEntry> {
    entries.iter().cloned().map(Into::into).collect()
}

#[must_use]
pub fn is_attenuation(parent: &MountPlan, child: &MountPlan) -> bool {
    core::is_attenuation(&parent.clone().into(), &child.clone().into())
}

#[must_use]
pub fn is_gate_attenuation(parent: &PromotionGate, child: &PromotionGate) -> bool {
    core::is_gate_attenuation(&parent.clone().into(), &child.clone().into())
}

#[must_use]
pub fn delta_within_write_boundary(plan: &MountPlan, entries: &[DeltaEntry]) -> bool {
    core::delta_within_write_boundary(&plan.clone().into(), &to_core_entries(entries))
}

#[must_use]
pub fn compute_delta_digest(entries: &[DeltaEntry]) -> String {
    core::delta_digest(&to_core_entries(entries))
}
