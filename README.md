# `elephants-rs`

Role-agnostic repository view and projection kernel for AI agent sandboxes: pure Rust path/attenuation algebra (`elephants-core`), `alchemy-domain-test` reference domain model (`elephants-model`), and canonical JSON-IR WebAssembly boundary (`elephants-wasm`).

Consuming workspaces (such as [`pi-roam-workspace`](https://github.com/igouss/pi-roam-workspace)) define concrete roles (`architect`, `coder`, `qa-breaker`, `evaluator`, etc.) purely as data; `elephants-rs` compiles any profile into a plain, role-agnostic `MountPlan` for generic sandbox/VFS engines (`pi-roam-gondolin`).

## Workspace Crates

- [`crates/elephants-core`](crates/elephants-core) — `#![forbid(unsafe_code)]` path canonicalization, most-restrictive-wins capability lattice (`Hidden < ReadOnly < ReadWrite`, `ReadOnly` default, `.git`/`.jj` auto-sealing), sound-and-complete finite-witness fork attenuation (`is_attenuation`), CoW delta validation, deterministic SHA-256 delta digests, and canonical JSON-IR dispatcher.
- [`crates/elephants-model`](crates/elephants-model) — `alchemy-domain-test` event-sourced reference model (`ViewProfile`, `ViewSession`, `VerificationRun`, four atomic `Decision`s, three guarded security-boundary `View`s, `InvalidateStaleVerification` policy), executable `Story` suite, and fault-injected `Verify` suite locked by `verify.lock`.
- [`crates/elephants-wasm`](crates/elephants-wasm) — `cdylib` exporting a zero-bundler linear-memory JSON-IR ABI (`elephants_alloc`, `elephants_dealloc`, `elephants_dispatch`, `elephants_last_len`) with a Node WebAssembly parity test.

## Verification

```sh
cargo test --workspace
cargo build -p elephants-wasm --target wasm32-unknown-unknown --release
node crates/elephants-wasm/tests/wasm_parity.mjs
```

See [`spec/README.md`](spec/README.md) for the complete specification, invariants (`inv:*`), properties (`prop:*`), and vertical slices (`slice:*`).
