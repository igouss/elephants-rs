use std::path::PathBuf;

use alchemy_domain_test::{Aggregate, InMemory, Redacted, Verify, act, story};
use elephants_model::*;

fn lock_file() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("verify.lock")
}

/// covers: prop:model.verify_exhaustive_faults, inv:view.no_visibility_widening,
///         inv:view.write_boundary, inv:foldback.fresh_passing_eval, inv:view.vcs_store_sealed
#[test]
#[story]
fn elephants_model_keeps_every_rule_under_faults_and_walks() {
    let model = InMemory::new(views().expect("valid elephants model"));

    let owner = CurrentPrincipal::Owner("alice".into());
    let gate = PromotionGate::RequiresVerification {
        verifier_profile_id: "repo-a/evaluator".into(),
    };

    let narrowed_child_plan = MountPlan {
        base_mode: BaseMode::LiveWorkingTree,
        lower_layers: vec!["/host/repo-a".into()],
        upperdir: Some("/cow/s-child".into()),
        scratch_dir: Some("/scratch/s-child".into()),
        rules: vec![
            PathRule::read_write("src/sub/**"),
            PathRule::hidden("tests/holdout/**"),
            PathRule::hidden(".git/**"),
            PathRule::hidden(".jj/**"),
        ],
        overlays: vec![],
        seal_vcs: true,
    };

    let widened_child_plan = MountPlan {
        base_mode: BaseMode::LiveWorkingTree,
        lower_layers: vec!["/host/repo-a".into()],
        upperdir: Some("/cow/s-evil".into()),
        scratch_dir: Some("/scratch/s-evil".into()),
        rules: vec![PathRule::read_write("src/**")],
        overlays: vec![],
        seal_vcs: false,
    };

    let report = Verify::new(&model)
        .given(
            ViewProfile::at("repo-a/coder"),
            [ViewProfileEvent::ViewProfileDefined {
                by: owner.clone(),
                repo_id: "repo-a".into(),
                label: "coder".into(),
                base_mode: BaseMode::LiveWorkingTree,
                rules: vec![
                    PathRule::read_write("src/**"),
                    PathRule::read_only("spec/**"),
                    PathRule::hidden("tests/holdout/**"),
                ],
                overlays: vec![],
                seal_vcs: true,
                can_verify: false,
                promotion_gate: gate.clone(),
            }],
        )
        .given(
            ViewProfile::at("repo-a/evaluator"),
            [ViewProfileEvent::ViewProfileDefined {
                by: owner.clone(),
                repo_id: "repo-a".into(),
                label: "evaluator".into(),
                base_mode: BaseMode::LiveWorkingTree,
                rules: vec![],
                overlays: vec![OverlaySpec {
                    mount_point: "tests/holdout".into(),
                    source_ref: "/private/holdout".into(),
                    access: AccessLevel::ReadOnly,
                }],
                seal_vcs: false,
                can_verify: true,
                promotion_gate: PromotionGate::None,
            }],
        )
        .provide(owner)
        .provide(CurrentPrincipal::SessionAgent {
            session_id: "s-1".into(),
        })
        .provide(CurrentPrincipal::Verifier("eval-runner".into()))
        .commands([
            act(DefineViewProfile {
                profile_id: "repo-a/custom".into(),
                repo_id: "repo-a".into(),
                label: "custom-writer".into(),
                base_mode: BaseMode::LiveWorkingTree,
                rules: vec![
                    PathRule::read_write("docs/**"),
                    PathRule::hidden("tests/holdout/**"),
                ],
                overlays: vec![],
                seal_vcs: true,
                can_verify: false,
                promotion_gate: PromotionGate::None,
            }),
            act(RetireViewProfile {
                profile_id: "repo-a/custom".into(),
            }),
            act(LaunchViewSessionCmd {
                profile_id: "repo-a/coder".into(),
                session_id: "s-1".into(),
                host_repo_path: "/host/repo-a".into(),
                upperdir: Some("/cow/s-1".into()),
                scratch_dir: Some("/scratch/s-1".into()),
            }),
            act(ForkViewSession {
                parent_session_id: "s-1".into(),
                child_session_id: "s-child".into(),
                child_label: "narrow-sub".into(),
                child_mount_plan: narrowed_child_plan,
                child_promotion_gate: gate.clone(),
            }),
            act(ForkViewSession {
                parent_session_id: "s-1".into(),
                child_session_id: "s-evil".into(),
                child_label: "wide-sub".into(),
                child_mount_plan: widened_child_plan,
                child_promotion_gate: PromotionGate::None,
            }),
            act(RecordDelta {
                session_id: "s-1".into(),
                entries: vec![DeltaEntry {
                    path: "src/lib.rs".into(),
                    kind: DeltaKind::Modified,
                }],
            }),
            act(RecordDelta {
                session_id: "s-1".into(),
                entries: vec![
                    DeltaEntry {
                        path: "src/lib.rs".into(),
                        kind: DeltaKind::Modified,
                    },
                    DeltaEntry {
                        path: "src/extra.rs".into(),
                        kind: DeltaKind::Created,
                    },
                ],
            }),
            act(RecordDelta {
                session_id: "s-1".into(),
                entries: vec![DeltaEntry {
                    path: "tests/holdout/secret.rs".into(),
                    kind: DeltaKind::Modified,
                }],
            }),
            act(ScheduleVerificationCmd {
                verification_id: "eval-1".into(),
                target_session_id: "s-1".into(),
                verifier_profile_id: "repo-a/evaluator".into(),
                host_repo_path: "/host/repo-a".into(),
                scratch_dir: "/scratch/eval-1".into(),
            }),
            act(ScheduleVerificationCmd {
                verification_id: "eval-2".into(),
                target_session_id: "s-1".into(),
                verifier_profile_id: "repo-a/evaluator".into(),
                host_repo_path: "/host/repo-a".into(),
                scratch_dir: "/scratch/eval-2".into(),
            }),
            act(CompleteVerification {
                verification_id: "eval-1".into(),
                passed: true,
                failed_handles: vec![],
                raw_detail: Redacted::new("all holdout cases green".into()),
            }),
            act(CompleteVerification {
                verification_id: "eval-2".into(),
                passed: true,
                failed_handles: vec![],
                raw_detail: Redacted::new("re-verification green".into()),
            }),
            act(CompleteVerification {
                verification_id: "eval-1".into(),
                passed: false,
                failed_handles: vec!["inv:view.hidden_invisible".into()],
                raw_detail: Redacted::new("holdout #3 failed".into()),
            }),
            act(FoldBackSessionCmd {
                session_id: "s-1".into(),
                target_vcs_ref: "jj:verified".into(),
                verification_id: Some("eval-1".into()),
            }),
            act(FoldBackSessionCmd {
                session_id: "s-1".into(),
                target_vcs_ref: "jj:verified-2".into(),
                verification_id: Some("eval-2".into()),
            }),
            act(FoldBackSessionCmd {
                session_id: "s-1".into(),
                target_vcs_ref: "jj:ungated-attempt".into(),
                verification_id: None,
            }),
            act(DiscardSession {
                session_id: "s-child".into(),
            }),
        ])
        .depth(2)
        .walks(3000, 30)
        .lock(lock_file())
        .run()
        .expect("every invariant, transition, relation, and sometimes rule holds");

    println!("{report}");
    assert!(report.to_string().contains("SessionCanVerifyAndFoldBack"));
}
