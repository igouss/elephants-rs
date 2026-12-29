use alchemy_domain_test::{Aggregate, InMemory, Redacted, Story, story};
use elephants_model::*;

fn in_memory() -> InMemory {
    InMemory::new(views().expect("valid elephants model"))
}

fn owner() -> CurrentPrincipal {
    CurrentPrincipal::Owner("alice".into())
}

fn agent(session_id: &str) -> CurrentPrincipal {
    CurrentPrincipal::SessionAgent {
        session_id: session_id.into(),
    }
}

fn verifier() -> CurrentPrincipal {
    CurrentPrincipal::Verifier("eval-runner".into())
}

fn coder_defined_event() -> ViewProfileEvent {
    ViewProfileEvent::ViewProfileDefined {
        by: owner(),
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

fn evaluator_defined_event() -> ViewProfileEvent {
    ViewProfileEvent::ViewProfileDefined {
        by: owner(),
        repo_id: "repo-a".into(),
        label: "evaluator".into(),
        base_mode: BaseMode::LiveWorkingTree,
        rules: vec![],
        overlays: vec![OverlaySpec {
            mount_point: "tests/holdout".into(),
            source_ref: "/private/holdout-repo-a".into(),
            access: AccessLevel::ReadOnly,
        }],
        seal_vcs: false,
        can_verify: true,
        promotion_gate: PromotionGate::None,
    }
}

fn architect_defined_event() -> ViewProfileEvent {
    ViewProfileEvent::ViewProfileDefined {
        by: owner(),
        repo_id: "repo-a".into(),
        label: "architect".into(),
        base_mode: BaseMode::LiveWorkingTree,
        rules: vec![
            PathRule::read_write("spec/**"),
            PathRule::hidden("tests/holdout/**"),
        ],
        overlays: vec![],
        seal_vcs: true,
        can_verify: false,
        promotion_gate: PromotionGate::None,
    }
}

fn compiled_coder_plan(upperdir: &str, scratch: &str) -> MountPlan {
    MountPlan {
        base_mode: BaseMode::LiveWorkingTree,
        lower_layers: vec!["/host/repo-a".into()],
        upperdir: Some(upperdir.into()),
        scratch_dir: Some(scratch.into()),
        rules: vec![
            PathRule::read_write("src/**"),
            PathRule::read_write("tests/public/**"),
            PathRule::read_only("spec/**"),
            PathRule::hidden("tests/holdout/**"),
            PathRule::hidden(".git/**"),
            PathRule::hidden(".jj/**"),
        ],
        overlays: vec![],
        seal_vcs: true,
    }
}

fn compiled_architect_plan(upperdir: &str, scratch: &str) -> MountPlan {
    MountPlan {
        base_mode: BaseMode::LiveWorkingTree,
        lower_layers: vec!["/host/repo-a".into()],
        upperdir: Some(upperdir.into()),
        scratch_dir: Some(scratch.into()),
        rules: vec![
            PathRule::read_write("spec/**"),
            PathRule::hidden("tests/holdout/**"),
            PathRule::hidden(".git/**"),
            PathRule::hidden(".jj/**"),
        ],
        overlays: vec![],
        seal_vcs: true,
    }
}

fn coder_opened_event(upperdir: &str, scratch: &str) -> ViewSessionEvent {
    ViewSessionEvent::SessionOpened {
        by: owner(),
        profile_id: "repo-a/coder".into(),
        label: "coder".into(),
        mount_plan: compiled_coder_plan(upperdir, scratch),
        promotion_gate: PromotionGate::RequiresVerification {
            verifier_profile_id: "repo-a/evaluator".into(),
        },
    }
}

fn expected_eval_plan(candidate_upperdir: &str, scratch_dir: &str) -> MountPlan {
    MountPlan {
        base_mode: BaseMode::LiveWorkingTree,
        lower_layers: vec!["/host/repo-a".into(), candidate_upperdir.into()],
        upperdir: None,
        scratch_dir: Some(scratch_dir.into()),
        rules: vec![PathRule::read_only("**")],
        overlays: vec![OverlaySpec {
            mount_point: "tests/holdout".into(),
            source_ref: "/private/holdout-repo-a".into(),
            access: AccessLevel::ReadOnly,
        }],
        seal_vcs: false,
    }
}

/// covers: req:profile.role_agnostic_definition, req:profile.seal_vcs_when_hiding, inv:view.vcs_store_sealed
#[test]
#[story]
fn owner_defines_role_agnostic_profile_and_enforces_sealed_vcs() {
    let custom_profile = DefineViewProfile {
        profile_id: "repo-a/doc-auditor".into(),
        repo_id: "repo-a".into(),
        label: "doc-auditor".into(),
        base_mode: BaseMode::LiveWorkingTree,
        rules: vec![
            PathRule::read_write("docs/**"),
            PathRule::hidden("tests/holdout/**"),
        ],
        overlays: vec![],
        seal_vcs: true,
        can_verify: false,
        promotion_gate: PromotionGate::None,
    };

    let mut unsealed = custom_profile.clone();
    unsealed.profile_id = "repo-a/bad".into();
    unsealed.seal_vcs = false;

    Story::new()
        .provide(agent("s-1"))
        .when(custom_profile.clone())
        .rejected(ProfileRejection::Forbidden)
        .provide(owner())
        .when(unsealed)
        .rejected(ProfileRejection::UnsealedVcsWithHiddenPaths)
        .when(custom_profile)
        .then(
            ViewProfile::at("repo-a/doc-auditor"),
            [ViewProfileEvent::ViewProfileDefined {
                by: owner(),
                repo_id: "repo-a".into(),
                label: "doc-auditor".into(),
                base_mode: BaseMode::LiveWorkingTree,
                rules: vec![
                    PathRule::read_write("docs/**"),
                    PathRule::hidden("tests/holdout/**"),
                ],
                overlays: vec![],
                seal_vcs: true,
                can_verify: false,
                promotion_gate: PromotionGate::None,
            }],
        )
        .check_on(&in_memory());
}

/// covers: req:session.launch_compiles_mount_plan, req:session.delta_enforces_write_boundary,
///         req:verify.zero_copy_stacked_plan, req:verify.sanitized_membrane,
///         req:foldback.gated_requires_fresh_passing_verification
#[test]
#[story]
fn gated_session_verifies_via_zero_copy_stack_and_folds_back_with_sanitized_membrane() {
    let delta = vec![DeltaEntry {
        path: "src/lib.rs".into(),
        kind: DeltaKind::Modified,
    }];
    let digest = compute_delta_digest(&delta);
    let eval_plan = expected_eval_plan("/cow/s-1", "/scratch/eval-1");

    Story::new()
        .given(ViewProfile::at("repo-a/coder"), [coder_defined_event()])
        .given(
            ViewProfile::at("repo-a/evaluator"),
            [evaluator_defined_event()],
        )
        .provide(owner())
        .when(LaunchViewSessionCmd {
            profile_id: "repo-a/coder".into(),
            session_id: "s-1".into(),
            host_repo_path: "/host/repo-a".into(),
            upperdir: Some("/cow/s-1".into()),
            scratch_dir: Some("/scratch/s-1".into()),
        })
        .then(
            ViewSession::at("s-1"),
            [coder_opened_event("/cow/s-1", "/scratch/s-1")],
        )
        .provide(agent("s-1"))
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: delta.clone(),
        })
        .then(
            ViewSession::at("s-1"),
            [ViewSessionEvent::DeltaRecorded {
                by: agent("s-1"),
                entries: delta,
                delta_digest: digest.clone(),
            }],
        )
        // Gated fold-back without a verification run is refused.
        .provide(owner())
        .when(FoldBackSessionCmd {
            session_id: "s-1".into(),
            target_vcs_ref: "jj:change-1".into(),
            verification_id: None,
        })
        .rejected(FoldBackRejection::VerificationRequired)
        // Schedule zero-copy verification stacking s-1's upperdir RO over host + private holdout.
        .when(ScheduleVerificationCmd {
            verification_id: "eval-1".into(),
            target_session_id: "s-1".into(),
            verifier_profile_id: "repo-a/evaluator".into(),
            host_repo_path: "/host/repo-a".into(),
            scratch_dir: "/scratch/eval-1".into(),
        })
        .then(
            VerificationRun::at("eval-1"),
            [VerificationEvent::VerificationScheduled {
                by: owner(),
                target_session_id: "s-1".into(),
                verifier_profile_id: "repo-a/evaluator".into(),
                delta_digest: digest.clone(),
                verification_mount_plan: eval_plan.clone(),
            }],
        )
        .provide(verifier())
        .when(CompleteVerification {
            verification_id: "eval-1".into(),
            passed: true,
            failed_handles: vec![],
            raw_detail: Redacted::new("secret holdout fixture #42 passed".into()),
        })
        .then(
            VerificationRun::at("eval-1"),
            [VerificationEvent::VerificationCompleted {
                by: verifier(),
                target_session_id: "s-1".into(),
                delta_digest: digest.clone(),
                passed: true,
                failed_handles: vec![],
                raw_detail: Redacted::new("secret holdout fixture #42 passed".into()),
            }],
        )
        // Security boundary: target SessionAgent sees ONLY SanitizedVerdictView, NEVER RawVerificationAuditView.
        .provide(agent("s-1"))
        .read(
            SanitizedVerdictView,
            "eval-1",
            SanitizedVerdict {
                target_session_id: Some("s-1".into()),
                delta_digest: Some(digest.clone()),
                status: VerdictStatus::Completed,
                passed: Some(true),
                failed_handles: vec![],
            },
        )
        .read_rejected(RawVerificationAuditView, "eval-1")
        .rejected(Forbidden::new(
            "raw verification audit is forbidden to session agents",
        ))
        // Owner can read RawVerificationAuditView and approve fold-back.
        .provide(owner())
        .read(
            RawVerificationAuditView,
            "eval-1",
            RawVerificationAudit {
                target_session_id: Some("s-1".into()),
                verifier_profile_id: Some("repo-a/evaluator".into()),
                delta_digest: Some(digest.clone()),
                verification_mount_plan: Some(eval_plan),
                status: VerdictStatus::Completed,
                passed: Some(true),
                failed_handles: vec![],
                raw_detail: Some(Redacted::new("secret holdout fixture #42 passed".into())),
            },
        )
        .when(FoldBackSessionCmd {
            session_id: "s-1".into(),
            target_vcs_ref: "jj:change-1".into(),
            verification_id: Some("eval-1".into()),
        })
        .then(
            ViewSession::at("s-1"),
            [ViewSessionEvent::SessionFoldedBack {
                by: owner(),
                target_vcs_ref: "jj:change-1".into(),
                delta_digest: digest,
                verification_id: Some("eval-1".into()),
            }],
        )
        .check_on(&in_memory());
}

/// covers: req:foldback.ungated_succeeds_without_verification, adr:unified-foldback-decision
#[test]
#[story]
fn ungated_session_folds_back_without_verification() {
    let delta = vec![DeltaEntry {
        path: "spec/README.md".into(),
        kind: DeltaKind::Modified,
    }];
    let digest = compute_delta_digest(&delta);

    Story::new()
        .given(
            ViewProfile::at("repo-a/architect"),
            [architect_defined_event()],
        )
        .provide(owner())
        .when(LaunchViewSessionCmd {
            profile_id: "repo-a/architect".into(),
            session_id: "arch-1".into(),
            host_repo_path: "/host/repo-a".into(),
            upperdir: Some("/cow/arch-1".into()),
            scratch_dir: Some("/scratch/arch-1".into()),
        })
        .then(
            ViewSession::at("arch-1"),
            [ViewSessionEvent::SessionOpened {
                by: owner(),
                profile_id: "repo-a/architect".into(),
                label: "architect".into(),
                mount_plan: compiled_architect_plan("/cow/arch-1", "/scratch/arch-1"),
                promotion_gate: PromotionGate::None,
            }],
        )
        .provide(agent("arch-1"))
        .when(RecordDelta {
            session_id: "arch-1".into(),
            entries: delta.clone(),
        })
        .then(
            ViewSession::at("arch-1"),
            [ViewSessionEvent::DeltaRecorded {
                by: agent("arch-1"),
                entries: delta,
                delta_digest: digest.clone(),
            }],
        )
        .provide(owner())
        .when(FoldBackSessionCmd {
            session_id: "arch-1".into(),
            target_vcs_ref: "jj:spec-update".into(),
            verification_id: None,
        })
        .then(
            ViewSession::at("arch-1"),
            [ViewSessionEvent::SessionFoldedBack {
                by: owner(),
                target_vcs_ref: "jj:spec-update".into(),
                delta_digest: digest,
                verification_id: None,
            }],
        )
        .check_on(&in_memory());
}

/// covers: req:session.fork_attenuates_only, inv:view.no_visibility_widening
#[test]
#[story]
fn fork_allows_narrowing_and_rejects_widening_or_gate_weakening() {
    let gate = PromotionGate::RequiresVerification {
        verifier_profile_id: "repo-a/evaluator".into(),
    };

    let narrowed = MountPlan {
        base_mode: BaseMode::LiveWorkingTree,
        lower_layers: vec!["/host/repo-a".into()],
        upperdir: Some("/cow/s-1-sub".into()),
        scratch_dir: Some("/scratch/s-1-sub".into()),
        rules: vec![
            PathRule::read_write("src/parser/**"),
            PathRule::hidden("tests/holdout/**"),
            PathRule::hidden(".git/**"),
            PathRule::hidden(".jj/**"),
        ],
        overlays: vec![],
        seal_vcs: true,
    };

    let mut widened_unhide = compiled_coder_plan("/cow/bad-1", "/scratch/bad-1");
    widened_unhide
        .rules
        .retain(|r| r.pattern != "tests/holdout/**");

    Story::new()
        .given(ViewProfile::at("repo-a/coder"), [coder_defined_event()])
        .given(
            ViewSession::at("s-1"),
            [coder_opened_event("/cow/s-1", "/scratch/s-1")],
        )
        // Owning agent can fork a narrower sub-session.
        .provide(agent("s-1"))
        .when(ForkViewSession {
            parent_session_id: "s-1".into(),
            child_session_id: "s-1-sub".into(),
            child_label: "parser-helper".into(),
            child_mount_plan: narrowed.clone(),
            child_promotion_gate: gate.clone(),
        })
        .then(
            ViewSession::at("s-1-sub"),
            [ViewSessionEvent::SessionForked {
                by: agent("s-1"),
                parent_session_id: "s-1".into(),
                profile_id: "repo-a/coder".into(),
                label: "parser-helper".into(),
                mount_plan: narrowed.clone(),
                promotion_gate: gate.clone(),
            }],
        )
        // Guarded SessionMountView: s-1 reads its own view; s-1-sub is refused s-1's view.
        .read(
            SessionMountView,
            "s-1",
            SessionMountSummary {
                session_id: Some("s-1".into()),
                profile_id: Some("repo-a/coder".into()),
                label: Some("coder".into()),
                mount_plan: Some(compiled_coder_plan("/cow/s-1", "/scratch/s-1")),
                promotion_gate: Some(gate.clone()),
                delta_digest: compute_delta_digest(&[]),
                frozen: false,
                folded_back: false,
                discarded: false,
            },
        )
        .provide(agent("s-1-sub"))
        .read_rejected(SessionMountView, "s-1")
        .rejected(Forbidden::new(
            "caller may not read this session mount view",
        ))
        // Attempting to un-hide holdout tests on fork is rejected.
        .provide(agent("s-1"))
        .when(ForkViewSession {
            parent_session_id: "s-1".into(),
            child_session_id: "s-1-bad-hide".into(),
            child_label: "evil".into(),
            child_mount_plan: widened_unhide,
            child_promotion_gate: gate,
        })
        .rejected(ForkRejection::VisibilityWidening)
        // Attempting to drop the verification gate on fork is rejected.
        .when(ForkViewSession {
            parent_session_id: "s-1".into(),
            child_session_id: "s-1-bad-gate".into(),
            child_label: "ungated-evil".into(),
            child_mount_plan: narrowed,
            child_promotion_gate: PromotionGate::None,
        })
        .rejected(ForkRejection::PromotionGateWeakening)
        .check_on(&in_memory());
}

/// covers: req:session.delta_enforces_write_boundary, inv:view.write_boundary, inv:view.hidden_invisible
#[test]
#[story]
fn delta_rejects_readonly_hidden_vcs_and_traversal_paths() {
    Story::new()
        .given(
            ViewSession::at("s-1"),
            [coder_opened_event("/cow/s-1", "/scratch/s-1")],
        )
        .provide(agent("s-1"))
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: vec![DeltaEntry {
                path: "spec/README.md".into(),
                kind: DeltaKind::Modified,
            }],
        })
        .rejected(SessionRejection::WriteBoundaryViolation)
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: vec![DeltaEntry {
                path: "tests/holdout/secret.rs".into(),
                kind: DeltaKind::Modified,
            }],
        })
        .rejected(SessionRejection::WriteBoundaryViolation)
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: vec![DeltaEntry {
                path: ".git/HEAD".into(),
                kind: DeltaKind::Modified,
            }],
        })
        .rejected(SessionRejection::WriteBoundaryViolation)
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: vec![DeltaEntry {
                path: "src/../tests/holdout/secret.rs".into(),
                kind: DeltaKind::Modified,
            }],
        })
        .rejected(SessionRejection::InvalidPathPattern)
        .check_on(&in_memory());
}

/// covers: req:foldback.gated_requires_fresh_passing_verification, inv:foldback.fresh_passing_eval
#[test]
#[story]
fn post_verification_edit_invalidates_run_and_blocks_stale_foldback() {
    let delta_1 = vec![DeltaEntry {
        path: "src/lib.rs".into(),
        kind: DeltaKind::Modified,
    }];
    let digest_1 = compute_delta_digest(&delta_1);
    let delta_2 = vec![
        DeltaEntry {
            path: "src/lib.rs".into(),
            kind: DeltaKind::Modified,
        },
        DeltaEntry {
            path: "src/backdoor.rs".into(),
            kind: DeltaKind::Created,
        },
    ];
    let digest_2 = compute_delta_digest(&delta_2);
    let eval_plan = expected_eval_plan("/cow/s-1", "/scratch/eval-1");

    Story::new()
        .given(ViewProfile::at("repo-a/coder"), [coder_defined_event()])
        .given(
            ViewProfile::at("repo-a/evaluator"),
            [evaluator_defined_event()],
        )
        .given(
            ViewSession::at("s-1"),
            [coder_opened_event("/cow/s-1", "/scratch/s-1")],
        )
        .provide(agent("s-1"))
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: delta_1.clone(),
        })
        .then(
            ViewSession::at("s-1"),
            [ViewSessionEvent::DeltaRecorded {
                by: agent("s-1"),
                entries: delta_1,
                delta_digest: digest_1.clone(),
            }],
        )
        .provide(owner())
        .when(ScheduleVerificationCmd {
            verification_id: "eval-1".into(),
            target_session_id: "s-1".into(),
            verifier_profile_id: "repo-a/evaluator".into(),
            host_repo_path: "/host/repo-a".into(),
            scratch_dir: "/scratch/eval-1".into(),
        })
        .then(
            VerificationRun::at("eval-1"),
            [VerificationEvent::VerificationScheduled {
                by: owner(),
                target_session_id: "s-1".into(),
                verifier_profile_id: "repo-a/evaluator".into(),
                delta_digest: digest_1.clone(),
                verification_mount_plan: eval_plan,
            }],
        )
        .provide(verifier())
        .when(CompleteVerification {
            verification_id: "eval-1".into(),
            passed: true,
            failed_handles: vec![],
            raw_detail: Redacted::new("ok".into()),
        })
        .then(
            VerificationRun::at("eval-1"),
            [VerificationEvent::VerificationCompleted {
                by: verifier(),
                target_session_id: "s-1".into(),
                delta_digest: digest_1,
                passed: true,
                failed_handles: vec![],
                raw_detail: Redacted::new("ok".into()),
            }],
        )
        // Sneaky edit after eval passed triggers InvalidateStaleVerification policy.
        .provide(agent("s-1"))
        .when(RecordDelta {
            session_id: "s-1".into(),
            entries: delta_2.clone(),
        })
        .then(
            ViewSession::at("s-1"),
            [ViewSessionEvent::DeltaRecorded {
                by: agent("s-1"),
                entries: delta_2,
                delta_digest: digest_2,
            }],
        )
        .then(
            VerificationRun::at("eval-1"),
            [VerificationEvent::VerificationInvalidated {
                by: CurrentPrincipal::System("InvalidateStaleVerification".into()),
                target_session_id: "s-1".into(),
                reason: "session delta changed".into(),
            }],
        )
        // Attempting to fold back with the invalidated/stale run is refused.
        .provide(owner())
        .when(FoldBackSessionCmd {
            session_id: "s-1".into(),
            target_vcs_ref: "jj:sneaky".into(),
            verification_id: Some("eval-1".into()),
        })
        .rejected(FoldBackRejection::VerificationNotPassed)
        .check_on(&in_memory());
}
