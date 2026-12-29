# `elephants-rs` — Role-Agnostic Repository View & Projection Kernel

Tier: 2 · Language(s): Rust (pure core + WASM boundary + `alchemy-domain-test` reference model)

---

## Purpose & Glossary

- **Problem:** AI agents operating on existing `git` / `jj` repositories need distinct, mechanically enforced projections of the same codebase—such as hiding holdout test suites from an implementation agent, constraining write scopes, or stacking an agent's unmerged edits into a separate verifier—without duplicating repositories on disk, breaking host VCS workflows, or hardcoding workflow roles into the core engine.
- **Success:** Consuming workspaces define arbitrary named profiles as data; `elephants-rs` compiles any profile into a deterministic, role-agnostic `MountPlan` (with zero-copy read-only lowers, a copy-on-write delta upperdir, and sealed VCS internals), proves visibility attenuation across forks, enforces write boundaries and fresh passing verification on fold-back, and enforces type-level redaction membranes on reads—verified via `alchemy-domain-test` stories, exhaustive `Verify` search, and a locked rule file (`verify.lock`).
- **Terms:**
  - **`ViewProfile`** = Declarative, role-agnostic capability policy owned by a consuming project (path visibility rules, additive overlays, VCS sealing, verification authority, and fold-back promotion gate). `elephants-rs` never hardcodes role names like "coder" or "architect".
  - **`MountPlan`** = Plain, serializable, role-agnostic filesystem mount specification compiled from a `ViewProfile` (ordered read-only lower layers, optional CoW upperdir, normalized path rules, additive overlays) handed to a generic sandbox/VFS engine.
  - **`ViewSession`** = Active, frozen, folded-back, or discarded projected workspace session derived from a `ViewProfile` or forked from a parent `ViewSession`.
  - **`DeltaEntry` / `delta_digest`** = Normalized record of files created, modified, or deleted (whiteouts) inside a session's CoW upperdir, fingerprinted by a deterministic digest.
  - **`VerificationRun`** = Ephemeral verification execution mounting a candidate session's CoW upperdir read-only on top of the canonical base plus protected verification overlays, emitting both a redacted raw audit record and a structurally stripped sanitized verdict.
  - **`PromotionGate`** = Fold-back admission rule on a `ViewProfile`: either `None` (direct owner-approved fold-back) or `RequiresVerification { verifier_profile_id }` (requires a fresh passing `VerificationRun` matching the session's current `delta_digest`).
  - **`CurrentPrincipal`** = Request context identifying the caller (`Owner`, `SessionAgent`, `Verifier`, `System`) for command authorization and guarded `View` reads.

---

## Domain Model (`alchemy-domain-test-rs`)

Modeled per `alchemy-domain-test-rs` conventions (`docs/conventions.md`): pure domain crate depending only on `alchemy-domain-test` and `std` (plus optional `serde`/WASM boundary), with zero runtime, filesystem, VCS, or sandbox dependencies.

```mermaid
flowchart TB
  Principal["CurrentPrincipal (RequestContext)<br/>Owner | SessionAgent | Verifier | System"]

  subgraph ProfileSubdomain["profile subdomain"]
    VP["ViewProfile (Aggregate)<br/>Undefined → Active → Retired"]
  end

  subgraph SessionSubdomain["session subdomain"]
    LVS["LaunchViewSession (Decision)<br/>ViewProfile + ViewSession"]
    VS["ViewSession (Aggregate)<br/>Uncreated → Active → Frozen → FoldedBack | Discarded"]
    FS["ForkSession (Decision)<br/>Parent ViewSession + Child ViewSession"]
    FB["FoldBackSession (Decision)<br/>ViewSession + Vec&lt;VerificationRun&gt;"]
  end

  subgraph VerifySubdomain["verification subdomain"]
    SV["ScheduleVerification (Decision)<br/>ViewSession + ViewProfile(verifier) + VerificationRun"]
    VR["VerificationRun (Aggregate)<br/>Pending → Running → Completed | Invalidated"]
    Pol["InvalidateStaleVerification (Policy)<br/>DeltaRecorded → InvalidateVerification"]
  end

  subgraph GuardedViews["Guarded Views (Compile-Time Security Boundaries)"]
    V1["SessionMountView<br/>Owner + owning SessionAgent"]
    V2["SanitizedVerdictView<br/>Owner + Verifier + target SessionAgent (no raw details)"]
    V3["RawVerificationAuditView<br/>Owner + Verifier ONLY"]
  end

  Principal --> LVS & FS & SV & FB
  Principal -. "Validates" .-> V1 & V2 & V3
  VP --> LVS & SV
  LVS --> VS
  VS --> FS & SV & FB & V1
  SV --> VR
  VS -. "DeltaRecorded" .-> Pol
  Pol -. "InvalidateVerification" .-> VR
  VR --> FB & V2 & V3
```

### Value Types & Path Capability Algebra

- **`AccessLevel`** *(strict total order)*: `Hidden < ReadOnly < ReadWrite`.
  - `Hidden` → absent (`ENOENT`), omitted from directory listings (`readdir`), non-interfering on counts.
  - `ReadOnly` → readable from lower layer(s), mutations refused (`EROFS`).
  - `ReadWrite` → mutations routed to per-session CoW upperdir.
- **`BaseMode`**:
  - `LiveWorkingTree` *(spike default)* — lower read-only layer reads directly from the canonical host working tree with zero copying.
  - *(Deferred TODO)* `PinnedVcsTree { rev }` — lower read-only layer pinned to a `git` tree or `jj` revision.
- **`PromotionGate`**: `None` | `RequiresVerification { verifier_profile_id: String }`.
- **`PathRule`**: `{ pattern: String, access: AccessLevel }` (canonical relative path/prefix/glob; rejects `..`, NUL bytes, leading `/`, or symlink escapes).
- **`OverlaySpec`**: `{ mount_point: String, source_ref: String, access: AccessLevel }`.
- **`MountPlan`**: `{ base_mode, lower_layers, upperdir, rules, overlays, seal_vcs }`.
- **`DeltaEntry`**: `{ path: String, kind: Created | Modified | Deleted }`.
- **Pure Algebra Operations** *(shared by deciders and exported over the WASM boundary)*:
  - `canonicalize_rel_path(path)` → normalized relative path or `PathError`.
  - `effective_access(plan, rel_path)` → `AccessLevel` (unmatched paths default conservatively; `.git` and `.jj` always resolve to `Hidden` whenever `plan.seal_vcs` is `true`).
  - `is_attenuation(parent_plan, child_plan)` → `bool` (every path and overlay under `child` has `AccessLevel <= parent`, zero new host lower layers or overlays are introduced, and `parent.seal_vcs` cannot be relaxed to `false`).
  - `delta_within_write_boundary(plan, entries)` → `bool` (every entry canonicalizes cleanly and resolves to `ReadWrite`).
  - `delta_digest(entries)` → deterministic fingerprint binding a `VerificationRun` to an exact delta.

### Aggregates, Decisions, Views & Policies

- **`ViewProfile` Aggregate** (`profile/`):
  - **Lifecycle:** `Undefined` → `Active(ActiveProfile)` → `Retired`.
  - **Fields:** `repo_id`, `label` *(opaque caller-defined name, e.g. `"coder"`, `"architect"`, `"qa"`)*, `base_mode`, `rules`, `overlays`, `seal_vcs`, `can_verify`, `promotion_gate`, `revision`.
  - **Commands:**
    - `DefineViewProfile` (`Owner`) → `ViewProfileDefined` | `AlreadyDefined`, `Forbidden`, `InvalidPathPattern`, `UnsealedVcsWithHiddenPaths`.
    - `UpdateViewProfile` (`Owner`) → `ViewProfileUpdated` | `NotActive`, `Forbidden`, `InvalidPathPattern`, `UnsealedVcsWithHiddenPaths`.
    - `RetireViewProfile` (`Owner`) → `ViewProfileRetired` | `NotActive`, `Forbidden`.
- **`ViewSession` Aggregate** (`session/`):
  - **Lifecycle:** `Uncreated` → `Active(ActiveSession)` → `Frozen(FrozenSession)` → `FoldedBack(FoldedSession)` | `Discarded`.
  - **Fields:** `profile_id`, `parent_session_id`, `mount_plan`, `promotion_gate`, `delta_entries`, `delta_digest`.
  - **Commands (direct on aggregate):**
    - `RecordDelta` (`Owner` or owning `SessionAgent`) → `DeltaRecorded` | `NotActive`, `Forbidden`, `WriteBoundaryViolation`, `InvalidPathPattern`.
    - `FreezeSession` (`Owner` or owning `SessionAgent`) → `SessionFrozen` | `NotActive`, `Forbidden`.
    - `DiscardSession` (`Owner`) → `SessionDiscarded` | `NotDiscardable`, `Forbidden`.
- **`LaunchViewSession` Decision** (`Reads = (Slot<ViewProfile>, Slot<ViewSession>)`):
  - `LaunchViewSession` (`Owner`) → `SessionOpened` on `ViewSession` (compiles `ViewProfile` into a concrete `MountPlan`, pinning `promotion_gate` and `seal_vcs` at launch) | `ProfileNotActive`, `SessionAlreadyExists`, `Forbidden`.
- **`ForkSession` Decision** (`Reads = (Slot<ViewSession>, Slot<ViewSession>)`):
  - `ForkViewSession` (`Owner` or parent's owning `SessionAgent`) → `SessionForked` on child `ViewSession` (inherits parent's `promotion_gate` without weakening it and enforces `is_attenuation(parent, child)`) | `ParentNotForkable`, `ChildAlreadyExists`, `Forbidden`, `VisibilityWidening`, `PromotionGateWeakening`.
- **`VerificationRun` Aggregate & `ScheduleVerification` Decision** (`verification/`):
  - **Lifecycle:** `Pending` → `Running(RunningVerification)` → `Completed(CompletedVerification)` | `Invalidated`.
  - **`ScheduleVerification` Decision** (`Reads = (Slot<ViewSession>, Slot<ViewProfile>, Slot<VerificationRun>)`):
    - Verifies target session is `Active` or `Frozen`, verifier profile is `Active` with `can_verify == true`, and verification slot is `Pending`.
    - Compiles a zero-copy stacked verification `MountPlan` (`lower_layers = [canonical_base, verifier_overlays..., target_session_upperdir]` all `ReadOnly`, writes restricted to ephemeral scratch) bound to `target.delta_digest`.
    - Emits `VerificationScheduled` | `TargetNotVerifiable`, `ProfileCannotVerify`, `RunAlreadyExists`, `Forbidden`.
  - **`CompleteVerification`** (`Verifier`) → `VerificationCompleted { passed, failed_handles, raw_detail: Redacted<String> }` | `NotRunning`, `Forbidden`.
  - **`InvalidateVerification`** (`System` | `Owner`) → `VerificationInvalidated` | `AlreadyTerminal`, `Forbidden`.
- **`InvalidateStaleVerification` Policy**:
  - Reacts to `ViewSessionEvent::DeltaRecorded` → dispatches `InvalidateVerification` for any active/completed `VerificationRun` targeting that session with an older `delta_digest`.
- **`FoldBackSession` Decision** (`Reads = (Slot<ViewSession>, Vec<Slot<VerificationRun>>)`):
  - Uses `alchemy-domain-test-rs`'s built-in `Vec<Slot<A>>` support in `Decision::Reads` so one uniform command handles both ungated and verification-gated sessions without dummy slots:
    - When `session.promotion_gate == PromotionGate::None`: `verification_id` is `None` (`reads()` returns `vec![]`); requires `Owner`, `Active`/`Frozen` session, and valid `delta_within_write_boundary`.
    - When `session.promotion_gate == PromotionGate::RequiresVerification { verifier_profile_id }`: `verification_id` MUST be `Some(id)` (`reads()` returns `vec![id]`); atomically requires `VerificationRun` to be `Completed`, `passed == true`, `target_session_id == session.id()`, `verifier_profile_id` matching, and `verification.delta_digest == session.delta_digest()`.
  - Emits `SessionFoldedBack { target_vcs_ref, delta_digest }` | `NotFoldable`, `Forbidden`, `WriteBoundaryViolation`, `VerificationRequired`, `VerificationMismatch`, `VerificationNotPassed`, `StaleVerification`.
- **Guarded `View`s (Security Boundaries via `Validates`):**
  - **`SessionMountView`** (`context = CurrentPrincipal`, `rejection = Forbidden`): Exposes session status, `MountPlan`, and `delta_digest`. Readable by `Owner` and owning `SessionAgent` only.
  - **`SanitizedVerdictView`** (`context = CurrentPrincipal`, `rejection = Forbidden`): Exposes `{ target_session_id, delta_digest, status, passed, failed_handles }`—**structurally omits `raw_detail`**. Readable by `Owner`, `Verifier`, and target `SessionAgent`.
  - **`RawVerificationAuditView`** (`context = CurrentPrincipal`, `rejection = Forbidden`): Exposes full verification audit record including `raw_detail: Redacted<String>` and stacked verification `MountPlan`. Readable by **`Owner` and `Verifier` only**; every `SessionAgent` read is rejected with `Forbidden`.

### Outbound Ports / Boundary Exports

`elephants-rs` itself performs zero I/O. It exposes two pure boundaries:

- **Rust library + `alchemy-domain-test` model (`views()`):** Used directly by unit stories, `Verify`, `proptest`/`bolero`, and differential conformance drivers (`AppDriver`/`WireApp`).
- **Canonical WASM boundary (`elephants_wasm.wasm`, JSON-IR):** Pure functions for host adapters (`pi-roam-elephants`):
  - `compile_mount_plan(profile, session_opts)` → `MountPlan` | typed refusal
  - `resolve_path_access(plan, rel_path)` → `AccessLevel` | `PathError`
  - `validate_fork(parent_plan, parent_gate, child_plan, child_gate)` → `Ok` | typed refusal
  - `validate_delta(plan, delta_entries)` → `delta_digest` | typed refusal
  - `compile_verification_plan(verifier_profile, target_session_upperdir)` → `MountPlan` | typed refusal
  - `validate_foldback(session_summary, verification_summary)` → `Ok` | typed refusal

---

## Requirements & Stories

- **`req:profile.role_agnostic_definition`** Given an `Owner`, when defining a `ViewProfile` with an arbitrary label, path rules, overlays, and `PromotionGate`, then the profile becomes `Active` without requiring any built-in role taxonomy; non-owners are rejected with `Forbidden`.
- **`req:profile.seal_vcs_when_hiding`** Given a `ViewProfile` containing at least one `AccessLevel::Hidden` path rule, when `seal_vcs` is `false`, then `DefineViewProfile` / `UpdateViewProfile` rejects with `UnsealedVcsWithHiddenPaths`.
- **`req:session.launch_compiles_mount_plan`** Given an `Active` `ViewProfile`, when `Owner` executes `LaunchViewSession`, then a `ViewSession` opens with a deterministic `MountPlan` (using `BaseMode::LiveWorkingTree` and sealed `.git`/`.jj` whenever any path is hidden); launching from an `Undefined` or `Retired` profile rejects with `ProfileNotActive`.
- **`req:session.fork_attenuates_only`** Given an `Active` or `Frozen` parent `ViewSession`, when `Owner` or the parent's `SessionAgent` forks a child session whose `MountPlan` narrows or preserves visibility and preserves or strengthens `PromotionGate`, then the child opens; any attempt to un-hide a path, upgrade `ReadOnly` → `ReadWrite`, unseal VCS, add unpermitted overlays/lowers, or weaken `PromotionGate` rejects with `VisibilityWidening` or `PromotionGateWeakening`.
- **`req:session.delta_enforces_write_boundary`** Given an `Active` `ViewSession`, when `RecordDelta` submits entries strictly within `ReadWrite` paths, then `DeltaRecorded` updates the session's `delta_digest`; any entry touching `Hidden`, `ReadOnly`, `.git`, `.jj`, or traversal paths (`..`) rejects with `WriteBoundaryViolation` or `InvalidPathPattern`.
- **`req:verify.zero_copy_stacked_plan`** Given a `ViewSession` and an `Active` verifier profile (`can_verify == true`), when `ScheduleVerification` runs, then a `VerificationRun` starts pinned to `session.delta_digest` with both canonical base and target session upperdir mounted `ReadOnly`.
- **`req:verify.sanitized_membrane`** Given a `Completed` `VerificationRun` with `raw_detail: Redacted<String>`, when the target `SessionAgent` reads `SanitizedVerdictView`, then it receives only `{ passed, failed_handles }` with zero raw details; when any `SessionAgent` reads `RawVerificationAuditView`, the read rejects with `Forbidden`.
- **`req:foldback.ungated_succeeds_without_verification`** Given an `Active` or `Frozen` `ViewSession` with `PromotionGate::None` and valid delta, when `Owner` executes `FoldBackSession` with `verification_id: None`, then `SessionFoldedBack` is recorded.
- **`req:foldback.gated_requires_fresh_passing_verification`** Given a `ViewSession` with `PromotionGate::RequiresVerification`, when `Owner` executes `FoldBackSession`, then it succeeds only if the named `VerificationRun` is `Completed`, `passed == true`, matches `target_session_id` and `verifier_profile_id`, and matches the session's current `delta_digest`; missing, failed, mismatched, or post-edit stale runs are rejected (even if `FoldBackSession` races ahead of `InvalidateStaleVerification`).

---

## Invariants & Properties

- **`inv:view.hidden_invisible`** Every `PathRule`, `OverlaySpec.mount_point`, and `DeltaEntry` is canonically normalized (zero `..`, absolute roots, or traversal escapes), and any path matching a `Hidden` rule resolves to `AccessLevel::Hidden`.
- **`inv:view.vcs_store_sealed`** Whenever a `ViewProfile` or `MountPlan` hides at least one path, `.git` and `.jj` (and all paths beneath them) resolve to `AccessLevel::Hidden`.
- **`inv:view.write_boundary`** Every `DeltaEntry` recorded on a `ViewSession` or promoted in `SessionFoldedBack` resolves to `AccessLevel::ReadWrite` under that session's `MountPlan`.
- **`inv:view.no_visibility_widening`** Every forked `ViewSession` satisfies `is_attenuation(parent.mount_plan, child.mount_plan)` and never weakens `parent.promotion_gate`.
- **`inv:verify.read_only_candidate`** Every `VerificationRun`'s compiled `MountPlan` places both canonical base layers and the target session's upperdir in `ReadOnly` lower layers only.
- **`inv:verify.no_raw_leak_to_agent`** No `SessionAgent` read can ever succeed on `RawVerificationAuditView`, and `SanitizedVerdictView` structurally contains zero raw verification detail fields.
- **`inv:foldback.fresh_passing_eval`** Every `SessionFoldedBack` on a gated session corresponds to a `Completed` `VerificationRun` with `passed == true` and matching `target_session_id`, `verifier_profile_id`, and `delta_digest`.
- **`prop:path.attenuation_preorder`** (`invariant`, covers `req:session.fork_attenuates_only, inv:view.no_visibility_widening`): `is_attenuation` is reflexive and transitive across arbitrary rule sets and path queries (`is_attenuation(a, b) && is_attenuation(b, c) => is_attenuation(a, c)`).
- **`prop:model.verify_exhaustive_faults`** (`model`, covers `req:session.fork_attenuates_only, req:foldback.gated_requires_fresh_passing_verification, inv:view.write_boundary, inv:foldback.fresh_passing_eval`): `alchemy_domain_test::Verify` with default redelivery and reaction-reordering faults passes all aggregate, decision, and model rules (including `.sometimes("SessionCanVerifyAndFoldBack")`) and matches `verify.lock`.
- **`prop:wasm.parity_with_native`** (`round-trip`, covers `req:session.launch_compiles_mount_plan, req:session.fork_attenuates_only, req:session.delta_enforces_write_boundary`): Every exported WASM JSON-IR decision produces results identical to the native Rust core across all story fixtures.

---

## Slices

| Slice | Goal | Covers | Verification | Status |
| :--- | :--- | :--- | :--- | :--- |
| **`slice:elephants-path-algebra`** | Pure path canonicalization, capability lattice, `MountPlan` compilation, attenuation & write-boundary algebra | `req:profile.seal_vcs_when_hiding`, `inv:view.hidden_invisible`, `inv:view.vcs_store_sealed`, `prop:path.attenuation_preorder` | `cargo test` + `proptest` | `done` |
| **`slice:elephants-domain-model`** | Full `alchemy-domain-test` model (`ViewProfile`, `ViewSession`, `VerificationRun`, 4 `Decision`s, 3 guarded `View`s, `InvalidateStaleVerification` policy), executable `Story` suite, and locked `Verify` rules | `req:profile.role_agnostic_definition`, `req:session.*`, `req:verify.*`, `req:foldback.*`, `inv:*`, `prop:model.verify_exhaustive_faults` | `cargo test` + `Verify::lock` | `done` |
| **`slice:elephants-wasm-boundary`** | Canonical JSON-IR WASM build (`elephants_wasm.wasm`) with parity tests against the native Rust core | `prop:wasm.parity_with_native` | `cargo test` + `wasm_parity.mjs` | `done` |
| **`slice:elephants-wire-conformance`** | `AppDriver` / `WireApp` differential conformance running the `elephants-rs` `Story` suite against `pi-roam-elephants` + `pi-roam-gondolin` | All `req:*` end-to-end | `WireApp` story suite | `planned` |

---

## Decisions & Non-Goals

- **`adr:role-agnostic-core`** *(Decided)*: `elephants-rs` models capability policies, not workflow roles; consuming workspaces (`pi-roam-workspace`) define concrete roles as data.
- **`adr:unified-foldback-decision`** *(Decided)*: `FoldBackSession` uses `Reads = (Slot<ViewSession>, Vec<Slot<VerificationRun>>)` in `alchemy-domain-test-rs`, supporting both ungated (`vec![]`) and verification-gated (`vec![run_id]`) sessions through one atomic decision.
- **`adr:most-restrictive-ro-default`** *(Decided — resolves `q:rule-matching-precedence` & `q:default-unmatched-access`)*: Overlapping `PathRule` patterns resolve by **most-restrictive-wins** (`Hidden` < `ReadOnly` < `ReadWrite`, minimum dominates), and unmatched paths default to **`ReadOnly`** (with `.git` and `.jj` auto-sealed to `Hidden` whenever any path is `Hidden`).
- **`adr:stateless-wasm-json-ir`** *(Decided — resolves `q:wasm-stateful-vs-stateless`)*: `elephants_wasm.wasm` exports pure JSON-IR policy and validation functions sharing core types with the `alchemy-domain-test` reference model; host adapters persist runtime state natively.
- **Non-goals (spike):**
  - Standalone host CLI or Linux FUSE daemon (`pi-roam-workspace` + Gondolin is the sole target).
  - Hardcoded workflow roles (`Architect`, `Coder`, `Qa`, `Evaluator`) inside `elephants-rs`.
  - Pinned VCS tree base mode (`BaseMode::PinnedVcsTree`) — tracked as a post-spike TODO.
  - In-guest `view_diff` / `view_status` tools — tracked as a post-spike TODO.
  - AST/tree-sitter semantic transforms or `Cargo.toml`/`package.json` manifest rewriting — tracked as a post-spike TODO.
