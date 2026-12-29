use std::collections::BTreeSet;

use crate::types::{
    AccessLevel, CoreError, DeltaEntry, DeltaKind, FoldBackSummary, MountPlan, OverlaySpec,
    PathRule, ProfileSpec, PromotionGate, VerificationSummary,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum ParsedPattern {
    All,
    Exact(String),
    Subtree(String),
}

impl ParsedPattern {
    fn matches(&self, canonical_path: &str) -> bool {
        match self {
            Self::All => true,
            Self::Exact(exact) => canonical_path == exact,
            Self::Subtree(prefix) => {
                canonical_path == prefix
                    || canonical_path
                        .strip_prefix(prefix.as_str())
                        .is_some_and(|rest| rest.starts_with('/'))
            }
        }
    }

    fn base_prefix(&self) -> Option<&str> {
        match self {
            Self::All => None,
            Self::Exact(p) | Self::Subtree(p) => Some(p.as_str()),
        }
    }
}

fn validate_segment(seg: &str) -> Result<(), &'static str> {
    if seg.is_empty() {
        return Err("empty path segment");
    }
    if seg == "." || seg == ".." {
        return Err("dot or parent traversal segment is forbidden");
    }
    if seg.contains('\0') {
        return Err("NUL byte is forbidden");
    }
    if seg.contains('\\') {
        return Err("backslash is forbidden");
    }
    if seg.contains('*') {
        return Err("wildcard inside non-glob segment is not supported");
    }
    Ok(())
}

/// Canonicalizes a relative path, rejecting absolute roots, `..`, `.`, empty
/// segments, backslashes, NUL bytes, and Windows drive prefixes (`inv:view.hidden_invisible`).
pub fn canonicalize_rel_path(path: &str) -> Result<String, CoreError> {
    if path.is_empty() {
        return Err(CoreError::InvalidPath {
            path: path.into(),
            reason: "path must not be empty".into(),
        });
    }
    if path.starts_with('/') {
        return Err(CoreError::InvalidPath {
            path: path.into(),
            reason: "absolute path is forbidden".into(),
        });
    }
    if path.len() >= 2 && path.as_bytes()[1] == b':' && path.as_bytes()[0].is_ascii_alphabetic() {
        return Err(CoreError::InvalidPath {
            path: path.into(),
            reason: "drive-qualified path is forbidden".into(),
        });
    }
    for seg in path.split('/') {
        if let Err(reason) = validate_segment(seg) {
            return Err(CoreError::InvalidPath {
                path: path.into(),
                reason: reason.into(),
            });
        }
    }
    Ok(path.to_owned())
}

fn parse_pattern(pattern: &str) -> Result<ParsedPattern, CoreError> {
    if pattern == "**" {
        return Ok(ParsedPattern::All);
    }
    if let Some(prefix) = pattern.strip_suffix("/**") {
        let canonical = canonicalize_rel_path(prefix).map_err(|_| CoreError::InvalidPattern {
            pattern: pattern.into(),
            reason: "invalid subtree prefix".into(),
        })?;
        return Ok(ParsedPattern::Subtree(canonical));
    }
    let canonical = canonicalize_rel_path(pattern).map_err(|_| CoreError::InvalidPattern {
        pattern: pattern.into(),
        reason: "must be a canonical relative path, `<prefix>/**`, or `**`".into(),
    })?;
    Ok(ParsedPattern::Exact(canonical))
}

/// Validates and canonicalizes a `PathRule` pattern (`inv:view.hidden_invisible`).
pub fn canonicalize_pattern(pattern: &str) -> Result<String, CoreError> {
    match parse_pattern(pattern)? {
        ParsedPattern::All => Ok("**".into()),
        ParsedPattern::Exact(p) => Ok(p),
        ParsedPattern::Subtree(p) => Ok(format!("{p}/**")),
    }
}

/// Returns `true` if `canonical_path` is `.git`, `.jj`, or any descendant beneath them.
#[must_use]
pub fn is_vcs_internal_path(canonical_path: &str) -> bool {
    matches!(canonical_path.split('/').next(), Some(".git" | ".jj"))
}

/// Returns `true` if any rule sets `AccessLevel::Hidden`.
#[must_use]
pub fn has_hidden_rules(rules: &[PathRule]) -> bool {
    rules.iter().any(|r| r.access == AccessLevel::Hidden)
}

/// Validates a role-agnostic [`ProfileSpec`] before activation or compilation.
///
/// Enforces `inv:view.hidden_invisible` (canonical rules & overlay mount points)
/// and `inv:view.vcs_store_sealed` (hidden paths require `seal_vcs == true`).
pub fn validate_profile(profile: &ProfileSpec) -> Result<(), CoreError> {
    if profile.repo_id.trim().is_empty() {
        return Err(CoreError::EmptyLowerLayer);
    }
    for rule in &profile.rules {
        let _ = parse_pattern(&rule.pattern)?;
    }
    for overlay in &profile.overlays {
        let _ = canonicalize_rel_path(&overlay.mount_point)?;
        if overlay.source_ref.trim().is_empty() {
            return Err(CoreError::EmptyLowerLayer);
        }
    }
    if has_hidden_rules(&profile.rules) && !profile.seal_vcs {
        return Err(CoreError::UnsealedVcsWithHiddenPaths);
    }
    Ok(())
}

/// Compiles a validated [`ProfileSpec`] into a plain, role-agnostic [`MountPlan`].
///
/// Whenever `seal_vcs` is enabled (including automatically for any profile with
/// hidden paths), explicit `.git/**` and `.jj/**` `Hidden` rules are included in
/// the compiled plan (`inv:view.vcs_store_sealed`).
pub fn compile_mount_plan(
    profile: &ProfileSpec,
    host_repo_path: impl Into<String>,
    upperdir: Option<String>,
    scratch_dir: Option<String>,
) -> Result<MountPlan, CoreError> {
    validate_profile(profile)?;
    let host_repo_path = host_repo_path.into();
    if host_repo_path.trim().is_empty() {
        return Err(CoreError::EmptyLowerLayer);
    }

    let mut rules: Vec<PathRule> = Vec::with_capacity(profile.rules.len() + 2);
    for rule in &profile.rules {
        let canonical = canonicalize_pattern(&rule.pattern)?;
        rules.push(PathRule {
            pattern: canonical,
            access: rule.access,
        });
    }
    let seal_vcs = profile.seal_vcs || has_hidden_rules(&rules);
    if seal_vcs {
        for vcs_pattern in [".git/**", ".jj/**"] {
            if !rules
                .iter()
                .any(|r| r.pattern == vcs_pattern && r.access == AccessLevel::Hidden)
            {
                rules.push(PathRule::hidden(vcs_pattern));
            }
        }
    }

    let mut overlays = Vec::with_capacity(profile.overlays.len());
    for overlay in &profile.overlays {
        let mount_point = canonicalize_rel_path(&overlay.mount_point)?;
        overlays.push(OverlaySpec {
            mount_point,
            source_ref: overlay.source_ref.clone(),
            access: overlay.access,
        });
    }

    Ok(MountPlan {
        base_mode: profile.base_mode,
        lower_layers: vec![host_repo_path],
        upperdir,
        scratch_dir,
        rules,
        overlays,
        seal_vcs,
    })
}

/// Compiles a zero-copy verification [`MountPlan`] that mounts both the canonical
/// host repository and the candidate session's CoW upperdir strictly read-only
/// (`inv:verify.read_only_candidate`), plus the verifier's overlays and an
/// isolated ephemeral scratch directory.
pub fn compile_verification_plan(
    verifier_profile: &ProfileSpec,
    host_repo_path: impl Into<String>,
    candidate_upperdir: impl Into<String>,
    scratch_dir: impl Into<String>,
) -> Result<MountPlan, CoreError> {
    validate_profile(verifier_profile)?;
    if !verifier_profile.can_verify {
        return Err(CoreError::ProfileCannotVerify);
    }
    let host_repo_path = host_repo_path.into();
    let candidate_upperdir = candidate_upperdir.into();
    let scratch_dir = scratch_dir.into();
    if host_repo_path.trim().is_empty() || candidate_upperdir.trim().is_empty() {
        return Err(CoreError::EmptyLowerLayer);
    }

    // Verification plans never write to canonical host layers or the candidate upperdir.
    let mut rules: Vec<PathRule> = Vec::with_capacity(verifier_profile.rules.len() + 1);
    for rule in &verifier_profile.rules {
        let canonical = canonicalize_pattern(&rule.pattern)?;
        let clamped = rule.access.min(AccessLevel::ReadOnly);
        rules.push(PathRule {
            pattern: canonical,
            access: clamped,
        });
    }
    rules.push(PathRule::read_only("**"));

    let mut overlays = Vec::with_capacity(verifier_profile.overlays.len());
    for overlay in &verifier_profile.overlays {
        let mount_point = canonicalize_rel_path(&overlay.mount_point)?;
        overlays.push(OverlaySpec {
            mount_point,
            source_ref: overlay.source_ref.clone(),
            access: overlay.access.min(AccessLevel::ReadOnly),
        });
    }

    Ok(MountPlan {
        base_mode: verifier_profile.base_mode,
        lower_layers: vec![host_repo_path, candidate_upperdir],
        upperdir: None,
        scratch_dir: Some(scratch_dir),
        rules,
        overlays,
        seal_vcs: verifier_profile.seal_vcs,
    })
}

/// Resolves effective access for a relative path under a [`MountPlan`].
///
/// Follows `adr:most-restrictive-ro-default`:
/// - Unmatched paths default to `AccessLevel::ReadOnly`.
/// - When multiple rules match, the minimum (most restrictive) `AccessLevel` wins.
/// - When `plan.seal_vcs` is `true` (or any rule is `Hidden`), `.git` and `.jj`
///   and all descendants unconditionally resolve to `AccessLevel::Hidden`.
/// - When `plan.upperdir` is `None`, effective access is clamped to at most `ReadOnly`.
pub fn effective_access(plan: &MountPlan, rel_path: &str) -> Result<AccessLevel, CoreError> {
    let canonical = canonicalize_rel_path(rel_path)?;
    Ok(effective_access_canonical(plan, &canonical))
}

fn effective_access_canonical(plan: &MountPlan, canonical: &str) -> AccessLevel {
    let must_seal_vcs = plan.seal_vcs || has_hidden_rules(&plan.rules);
    if must_seal_vcs && is_vcs_internal_path(canonical) {
        return AccessLevel::Hidden;
    }

    let mut matched: Option<AccessLevel> = None;
    for rule in &plan.rules {
        if let Ok(parsed) = parse_pattern(&rule.pattern)
            && parsed.matches(canonical)
        {
            matched = Some(match matched {
                Some(prev) => prev.min(rule.access),
                None => rule.access,
            });
        }
    }

    let mut access = matched.unwrap_or(AccessLevel::ReadOnly);
    if plan.upperdir.is_none() {
        access = access.min(AccessLevel::ReadOnly);
    }
    access
}

/// Checks whether `child` is a monotonic attenuation of `parent` (`inv:view.no_visibility_widening`).
///
/// Sound and complete over all canonical paths via finite witness partitioning:
/// - Every `child` lower layer must already exist in `parent.lower_layers`.
/// - If `parent` seals VCS (or hides any path), `child` must also seal VCS.
/// - Every non-hidden `child` overlay must match a `parent` overlay with `child.access <= parent.access`.
/// - For every canonical path `p`, `effective_access(child, p) <= effective_access(parent, p)`.
#[must_use]
pub fn is_attenuation(parent: &MountPlan, child: &MountPlan) -> bool {
    // Reject invalid patterns in child outright.
    if child
        .rules
        .iter()
        .any(|r| parse_pattern(&r.pattern).is_err())
    {
        return false;
    }
    if parent
        .rules
        .iter()
        .any(|r| parse_pattern(&r.pattern).is_err())
    {
        return false;
    }

    // Child cannot add lower host layers not already authorized by parent.
    if !child
        .lower_layers
        .iter()
        .all(|l| parent.lower_layers.contains(l))
    {
        return false;
    }

    // Sealing VCS is monotonic: once sealed, child cannot unseal.
    let parent_seals = parent.seal_vcs || has_hidden_rules(&parent.rules);
    let child_seals = child.seal_vcs || has_hidden_rules(&child.rules);
    if parent_seals && !child_seals {
        return false;
    }

    // Overlays cannot be added or widened by a child.
    for c_ov in &child.overlays {
        let Ok(c_mp) = canonicalize_rel_path(&c_ov.mount_point) else {
            return false;
        };
        if c_ov.access == AccessLevel::Hidden {
            continue;
        }
        let allowed = parent.overlays.iter().any(|p_ov| {
            canonicalize_rel_path(&p_ov.mount_point).is_ok_and(|p_mp| p_mp == c_mp)
                && p_ov.source_ref == c_ov.source_ref
                && c_ov.access <= p_ov.access
        });
        if !allowed {
            return false;
        }
    }

    // Construct a fresh witness segment guaranteed not to collide with any segment in either plan.
    let mut used_segments: BTreeSet<String> = BTreeSet::new();
    let mut prefixes: BTreeSet<String> = BTreeSet::new();
    prefixes.insert(".git".into());
    prefixes.insert(".jj".into());
    used_segments.insert(".git".into());
    used_segments.insert(".jj".into());

    for rule in parent.rules.iter().chain(child.rules.iter()) {
        if let Ok(parsed) = parse_pattern(&rule.pattern)
            && let Some(base) = parsed.base_prefix()
        {
            prefixes.insert(base.to_owned());
            let mut acc = String::new();
            for seg in base.split('/') {
                used_segments.insert(seg.to_owned());
                if !acc.is_empty() {
                    acc.push('/');
                }
                acc.push_str(seg);
                prefixes.insert(acc.clone());
            }
        }
    }

    let mut fresh = String::from("__elephants_witness");
    while used_segments.contains(fresh.as_str()) {
        fresh.push('_');
    }

    let mut witnesses: BTreeSet<String> = BTreeSet::new();
    witnesses.insert(fresh.clone());
    for prefix in &prefixes {
        witnesses.insert(prefix.clone());
        witnesses.insert(format!("{prefix}/{fresh}"));
    }

    witnesses
        .iter()
        .all(|w| effective_access_canonical(child, w) <= effective_access_canonical(parent, w))
}

/// Checks that a child's `PromotionGate` does not weaken the parent's gate.
#[must_use]
pub fn is_gate_attenuation(parent: &PromotionGate, child: &PromotionGate) -> bool {
    match (parent, child) {
        (PromotionGate::None, _) => true,
        (
            PromotionGate::RequiresVerification {
                verifier_profile_id: p,
            },
            PromotionGate::RequiresVerification {
                verifier_profile_id: c,
            },
        ) => p == c,
        (PromotionGate::RequiresVerification { .. }, PromotionGate::None) => false,
    }
}

/// Checks whether every `DeltaEntry` is canonical, unique, and resolves to
/// `AccessLevel::ReadWrite` under `plan` (`inv:view.write_boundary`).
pub fn validate_delta(plan: &MountPlan, entries: &[DeltaEntry]) -> Result<String, CoreError> {
    let mut seen = BTreeSet::new();
    let mut normalized = Vec::with_capacity(entries.len());
    for entry in entries {
        let canonical = canonicalize_rel_path(&entry.path)?;
        if !seen.insert(canonical.clone()) {
            return Err(CoreError::DuplicateDeltaPath { path: canonical });
        }
        let access = effective_access_canonical(plan, &canonical);
        if access != AccessLevel::ReadWrite {
            return Err(CoreError::WriteBoundaryViolation {
                path: canonical,
                access,
            });
        }
        normalized.push(DeltaEntry {
            path: canonical,
            kind: entry.kind,
        });
    }
    Ok(delta_digest(&normalized))
}

/// Boolean helper checking `inv:view.write_boundary`.
#[must_use]
pub fn delta_within_write_boundary(plan: &MountPlan, entries: &[DeltaEntry]) -> bool {
    validate_delta(plan, entries).is_ok()
}

/// Validates fork attenuation (mount plan + promotion gate).
pub fn validate_fork(
    parent_plan: &MountPlan,
    parent_gate: &PromotionGate,
    child_plan: &MountPlan,
    child_gate: &PromotionGate,
) -> Result<(), CoreError> {
    if !is_attenuation(parent_plan, child_plan) {
        return Err(CoreError::VisibilityWidening);
    }
    if !is_gate_attenuation(parent_gate, child_gate) {
        return Err(CoreError::PromotionGateWeakening);
    }
    Ok(())
}

/// Validates fold-back eligibility for both ungated and verification-gated sessions
/// (`inv:view.write_boundary`, `inv:foldback.fresh_passing_eval`).
pub fn validate_foldback(
    session: &FoldBackSummary,
    verification: Option<&VerificationSummary>,
) -> Result<(), CoreError> {
    let computed_digest = validate_delta(&session.mount_plan, &session.delta_entries)?;
    if computed_digest != session.delta_digest {
        return Err(CoreError::DigestMismatch);
    }
    match &session.promotion_gate {
        PromotionGate::None => Ok(()),
        PromotionGate::RequiresVerification {
            verifier_profile_id,
        } => {
            let Some(run) = verification else {
                return Err(CoreError::VerificationRequired);
            };
            if run.target_session_id != session.session_id
                || &run.verifier_profile_id != verifier_profile_id
            {
                return Err(CoreError::VerificationMismatch);
            }
            if !run.completed {
                return Err(CoreError::VerificationNotCompleted);
            }
            if run.delta_digest != session.delta_digest {
                return Err(CoreError::StaleVerification);
            }
            if !run.passed {
                return Err(CoreError::VerificationNotPassed);
            }
            Ok(())
        }
    }
}

/// Computes a deterministic, order-independent SHA-256 hex digest of a delta set.
#[must_use]
pub fn delta_digest(entries: &[DeltaEntry]) -> String {
    let mut sorted: Vec<(&str, u8)> = entries
        .iter()
        .map(|e| {
            let tag = match e.kind {
                DeltaKind::Created => b'C',
                DeltaKind::Modified => b'M',
                DeltaKind::Deleted => b'D',
            };
            (e.path.as_str(), tag)
        })
        .collect();
    sorted.sort_unstable();

    let mut payload = Vec::new();
    for (path, tag) in sorted {
        payload.push(tag);
        payload.push(b':');
        payload.extend_from_slice(path.as_bytes());
        payload.push(0);
    }
    sha256_hex(&payload)
}

/// Minimal pure-Rust SHA-256 (FIPS 180-4) to avoid external crypto crate dependencies.
fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let bit_len = (input.len() as u64) * 8;
    let mut msg = input.to_vec();
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in msg.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{word:08x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::BaseMode;
    use proptest::prelude::*;

    fn coder_profile() -> ProfileSpec {
        ProfileSpec {
            repo_id: "repo-a".into(),
            label: "coder".into(),
            base_mode: BaseMode::LiveWorkingTree,
            rules: vec![
                PathRule::read_write("src/**"),
                PathRule::read_write("tests/public/**"),
                PathRule::read_only("spec/**"),
                PathRule::hidden("tests/holdout/**"),
            ],
            overlays: vec![],
            seal_vcs: true,
            can_verify: false,
            promotion_gate: PromotionGate::RequiresVerification {
                verifier_profile_id: "repo-a/evaluator".into(),
            },
        }
    }

    #[test]
    fn unsealed_vcs_with_hidden_paths_is_rejected() {
        let mut p = coder_profile();
        p.seal_vcs = false;
        assert_eq!(
            validate_profile(&p),
            Err(CoreError::UnsealedVcsWithHiddenPaths)
        );
    }

    #[test]
    fn most_restrictive_wins_and_default_is_read_only() {
        let plan = compile_mount_plan(
            &coder_profile(),
            "/host/repo-a",
            Some("/cow/s1".into()),
            Some("/scratch/s1".into()),
        )
        .unwrap();

        assert_eq!(
            effective_access(&plan, "src/lib.rs"),
            Ok(AccessLevel::ReadWrite)
        );
        assert_eq!(
            effective_access(&plan, "tests/public/unit.rs"),
            Ok(AccessLevel::ReadWrite)
        );
        assert_eq!(
            effective_access(&plan, "Cargo.toml"),
            Ok(AccessLevel::ReadOnly)
        );
        assert_eq!(
            effective_access(&plan, "spec/README.md"),
            Ok(AccessLevel::ReadOnly)
        );
        assert_eq!(
            effective_access(&plan, "tests/holdout/secret.rs"),
            Ok(AccessLevel::Hidden)
        );
        assert_eq!(
            effective_access(&plan, ".git/HEAD"),
            Ok(AccessLevel::Hidden)
        );
        assert_eq!(
            effective_access(&plan, ".jj/repo/store"),
            Ok(AccessLevel::Hidden)
        );
        assert!(effective_access(&plan, "src/../tests/holdout/secret.rs").is_err());
    }

    #[test]
    fn attenuation_accepts_narrowing_and_rejects_widening() {
        let parent = compile_mount_plan(
            &coder_profile(),
            "/host/repo-a",
            Some("/cow/p".into()),
            Some("/scratch/p".into()),
        )
        .unwrap();

        let mut narrowed = parent.clone();
        narrowed.rules = vec![
            PathRule::read_write("src/parser/**"),
            PathRule::hidden("tests/holdout/**"),
            PathRule::hidden(".git/**"),
            PathRule::hidden(".jj/**"),
        ];
        assert!(is_attenuation(&parent, &narrowed));

        let mut widened_unhide = parent.clone();
        widened_unhide
            .rules
            .retain(|r| r.pattern != "tests/holdout/**");
        assert!(!is_attenuation(&parent, &widened_unhide));

        // Under most-restrictive-wins, adding RW alongside an existing RO rule stays RO.
        let mut still_ro = parent.clone();
        still_ro.rules.push(PathRule::read_write("spec/**"));
        assert_eq!(
            effective_access(&still_ro, "spec/README.md"),
            Ok(AccessLevel::ReadOnly)
        );
        assert!(is_attenuation(&parent, &still_ro));

        // Replacing RO with RW widens access and must be rejected.
        let mut widened_ro_to_rw = parent.clone();
        widened_ro_to_rw.rules.retain(|r| r.pattern != "spec/**");
        widened_ro_to_rw.rules.push(PathRule::read_write("spec/**"));
        assert!(!is_attenuation(&parent, &widened_ro_to_rw));

        // Granting RW on an unmatched (default RO) path widens access and must be rejected.
        let mut widened_default_ro = parent.clone();
        widened_default_ro
            .rules
            .push(PathRule::read_write("Cargo.toml"));
        assert!(!is_attenuation(&parent, &widened_default_ro));

        let mut widened_unseal = parent.clone();
        widened_unseal.seal_vcs = false;
        widened_unseal.rules.clear();
        assert!(!is_attenuation(&parent, &widened_unseal));
    }

    fn arb_pattern() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("**".to_owned()),
            Just("src/**".to_owned()),
            Just("src/a/**".to_owned()),
            Just("src/a/file.rs".to_owned()),
            Just("spec/**".to_owned()),
            Just("tests/**".to_owned()),
            Just("tests/holdout/**".to_owned()),
            Just("tests/public/**".to_owned()),
            Just("Cargo.toml".to_owned()),
            Just(".git/**".to_owned()),
            Just(".jj/**".to_owned()),
        ]
    }

    fn arb_access() -> impl Strategy<Value = AccessLevel> {
        prop_oneof![
            Just(AccessLevel::Hidden),
            Just(AccessLevel::ReadOnly),
            Just(AccessLevel::ReadWrite),
        ]
    }

    fn arb_plan() -> impl Strategy<Value = MountPlan> {
        (
            prop::collection::vec((arb_pattern(), arb_access()), 0..6),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(pairs, seal_vcs, writable)| {
                let rules: Vec<PathRule> = pairs
                    .into_iter()
                    .map(|(pattern, access)| PathRule { pattern, access })
                    .collect();
                MountPlan {
                    base_mode: BaseMode::LiveWorkingTree,
                    lower_layers: vec!["/host/repo".into()],
                    upperdir: writable.then(|| "/cow/u".into()),
                    scratch_dir: Some("/scratch/u".into()),
                    seal_vcs: seal_vcs || has_hidden_rules(&rules),
                    rules,
                    overlays: vec![],
                }
            })
    }

    proptest! {
        // covers: prop:path.attenuation_preorder, inv:view.no_visibility_widening
        #[test]
        fn attenuation_is_reflexive_and_sound_on_sampled_paths(a in arb_plan(), b in arb_plan()) {
            prop_assert!(is_attenuation(&a, &a));
            if is_attenuation(&a, &b) {
                for probe in [
                    "src/a/file.rs",
                    "src/a/other.rs",
                    "src/b.rs",
                    "spec/README.md",
                    "tests/holdout/x.rs",
                    "tests/public/y.rs",
                    "Cargo.toml",
                    ".git/HEAD",
                    ".jj/op_store",
                    "unmatched/file.txt",
                ] {
                    let acc_a = effective_access(&a, probe).unwrap();
                    let acc_b = effective_access(&b, probe).unwrap();
                    prop_assert!(acc_b <= acc_a, "probe={probe} acc_b={acc_b:?} acc_a={acc_a:?}");
                }
            }
        }

        // covers: prop:path.attenuation_preorder
        #[test]
        fn attenuation_is_transitive(a in arb_plan(), b in arb_plan(), c in arb_plan()) {
            if is_attenuation(&a, &b) && is_attenuation(&b, &c) {
                prop_assert!(is_attenuation(&a, &c));
            }
        }
    }
}
