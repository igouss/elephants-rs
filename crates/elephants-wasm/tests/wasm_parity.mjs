import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const wasmPath = resolve(here, "../../../target/wasm32-unknown-unknown/release/elephants_wasm.wasm");
const wasmBytes = readFileSync(wasmPath);
const { instance } = await WebAssembly.instantiate(wasmBytes, {});
const { memory, elephants_alloc, elephants_dealloc, elephants_dispatch, elephants_last_len } =
  instance.exports;

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function callWasm(requestObj) {
  const input = encoder.encode(JSON.stringify(requestObj));
  const inPtr = elephants_alloc(input.length);
  new Uint8Array(memory.buffer, inPtr, input.length).set(input);
  const outPtr = elephants_dispatch(inPtr, input.length);
  const outLen = elephants_last_len();
  elephants_dealloc(inPtr, input.length);
  const outText = decoder.decode(new Uint8Array(memory.buffer, outPtr, outLen));
  elephants_dealloc(outPtr, outLen);
  return JSON.parse(outText);
}

const coderProfile = {
  repo_id: "repo-a",
  label: "coder",
  base_mode: "LiveWorkingTree",
  rules: [
    { pattern: "src/**", access: "ReadWrite" },
    { pattern: "spec/**", access: "ReadOnly" },
    { pattern: "tests/holdout/**", access: "Hidden" },
  ],
  overlays: [],
  seal_vcs: true,
  can_verify: false,
  promotion_gate: { RequiresVerification: { verifier_profile_id: "repo-a/evaluator" } },
};

const evaluatorProfile = {
  repo_id: "repo-a",
  label: "evaluator",
  base_mode: "LiveWorkingTree",
  rules: [],
  overlays: [
    {
      mount_point: "tests/holdout",
      source_ref: "/private/holdout-repo-a",
      access: "ReadOnly",
    },
  ],
  seal_vcs: false,
  can_verify: true,
  promotion_gate: "None",
};

// Compile mount plan & verify VCS sealing
const compiled = callWasm({
  op: "compile_mount_plan",
  profile: coderProfile,
  host_repo_path: "/host/repo-a",
  upperdir: "/cow/s-1",
  scratch_dir: "/scratch/s-1",
});
assert.equal(compiled.status, "mount_plan");
const plan = compiled.plan;
assert.equal(plan.seal_vcs, true);

// Resolve path access (most-restrictive-wins + RO default + sealed VCS + traversal rejection)
assert.deepEqual(callWasm({ op: "resolve_path_access", plan, rel_path: "src/lib.rs" }), {
  status: "path_access",
  access: "ReadWrite",
});
assert.deepEqual(callWasm({ op: "resolve_path_access", plan, rel_path: "Cargo.toml" }), {
  status: "path_access",
  access: "ReadOnly",
});
assert.deepEqual(callWasm({ op: "resolve_path_access", plan, rel_path: "tests/holdout/secret.rs" }), {
  status: "path_access",
  access: "Hidden",
});
assert.deepEqual(callWasm({ op: "resolve_path_access", plan, rel_path: ".git/HEAD" }), {
  status: "path_access",
  access: "Hidden",
});
assert.deepEqual(callWasm({ op: "resolve_path_access", plan, rel_path: ".jj/repo/store" }), {
  status: "path_access",
  access: "Hidden",
});
assert.equal(
  callWasm({ op: "resolve_path_access", plan, rel_path: "src/../tests/holdout/secret.rs" }).status,
  "refused",
);

// Fork validation (narrowing allowed, widening refused, gate weakening refused)
const narrowedPlan = {
  ...plan,
  upperdir: "/cow/s-sub",
  rules: [
    { pattern: "src/parser/**", access: "ReadWrite" },
    { pattern: "tests/holdout/**", access: "Hidden" },
    { pattern: ".git/**", access: "Hidden" },
    { pattern: ".jj/**", access: "Hidden" },
  ],
};
assert.deepEqual(
  callWasm({
    op: "validate_fork",
    parent_plan: plan,
    parent_gate: coderProfile.promotion_gate,
    child_plan: narrowedPlan,
    child_gate: coderProfile.promotion_gate,
  }),
  { status: "fork_allowed" },
);

const widenedPlan = { ...plan, rules: plan.rules.filter((r) => r.pattern !== "tests/holdout/**") };
assert.deepEqual(
  callWasm({
    op: "validate_fork",
    parent_plan: plan,
    parent_gate: coderProfile.promotion_gate,
    child_plan: widenedPlan,
    child_gate: coderProfile.promotion_gate,
  }),
  { status: "refused", error: "VisibilityWidening" },
);

assert.deepEqual(
  callWasm({
    op: "validate_fork",
    parent_plan: plan,
    parent_gate: coderProfile.promotion_gate,
    child_plan: narrowedPlan,
    child_gate: "None",
  }),
  { status: "refused", error: "PromotionGateWeakening" },
);

// Delta validation & deterministic digest
const deltaRes = callWasm({
  op: "validate_delta",
  plan,
  entries: [{ path: "src/lib.rs", kind: "Modified" }],
});
assert.equal(deltaRes.status, "delta_valid");
assert.equal(deltaRes.digest.length, 64);

const badDelta = callWasm({
  op: "validate_delta",
  plan,
  entries: [{ path: "tests/holdout/secret.rs", kind: "Modified" }],
});
assert.equal(badDelta.status, "refused");

// Zero-copy verification plan compilation
const evalPlanRes = callWasm({
  op: "compile_verification_plan",
  verifier_profile: evaluatorProfile,
  host_repo_path: "/host/repo-a",
  candidate_upperdir: "/cow/s-1",
  scratch_dir: "/scratch/eval-1",
});
assert.equal(evalPlanRes.status, "mount_plan");
assert.equal(evalPlanRes.plan.upperdir, null);
assert.deepEqual(evalPlanRes.plan.lower_layers, ["/host/repo-a", "/cow/s-1"]);

// Foldback validation (missing/stale refused, fresh passing allowed)
const sessionSummary = {
  session_id: "s-1",
  mount_plan: plan,
  promotion_gate: coderProfile.promotion_gate,
  delta_entries: [{ path: "src/lib.rs", kind: "Modified" }],
  delta_digest: deltaRes.digest,
};

assert.deepEqual(
  callWasm({ op: "validate_foldback", session: sessionSummary, verification: null }),
  { status: "refused", error: "VerificationRequired" },
);

assert.deepEqual(
  callWasm({
    op: "validate_foldback",
    session: sessionSummary,
    verification: {
      verification_id: "eval-1",
      target_session_id: "s-1",
      verifier_profile_id: "repo-a/evaluator",
      delta_digest: deltaRes.digest,
      completed: true,
      passed: true,
    },
  }),
  { status: "foldback_allowed" },
);

console.log(`WASM parity suite passed (${wasmBytes.length} bytes: ${wasmPath})`);
