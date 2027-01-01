# TALYX native workspace recovery protocol — Rust migration boundary

This crate provides the v1 strict durable participant marker codec and
recovery phase decision formerly selected by
`host/native_dirty_recovery.py:classify`. It does not import Chart, Market,
egui, SQLite or a Host runtime. No file paths, provider configuration,
workspace/snapshot contents, edited drawing, token or write action enters the
Rust program. It **cannot recover a profile or grant authorization by
itself**. Its sole result is a bounded recovery decision and SHA256 of the
exact canonical comparison request.

The original authorized **test-only** stopped-profile executor retains the
real HostInstance OS lock, historical PID/creation-time exclusion, one-time
authority, exact DirtyIntent, raw snapshot/row/edit equality, independent
worker receipt, fsync, SQLite BEGIN IMMEDIATE/CAS, durable marker and
journal, and all original recovery/release semantics. The explicit
Rust-enabled fixture now selects the actual executor action from this Rust
answer, not the parallel Python classifier. Original default Python
classifier, production admission, ordinary Electron behavior and Market
providers remain unchanged. A missing, changed or malformed Rust engine
refuses rather than silently falling back. Release classifies the complete
terminal state before archive creation; existing monotonic archive and
partial-release continuation stays in the original executor.

## Protocol

Canonical v1 UTF-8 marker bytes use the original sorted JSON object
`{"body": {...}, "checksum": "..."}`, SHA256 of canonical body, exact
version/transaction/snapshot/intentHash/owner/module/boot/PID/digest/phase.
The Rust codec rejects unknown/missing/duplicate fields, whitespace,
noncanonical representations, bad checksum, invalid lowercase fixed-length
identities, invalid unsigned PID, invalid phases, or size above 4096 bytes.
Only marker bodies consist of integer and string fields: this is not a
general Rust floating point snapshot canonicalizer. The existing Python
adapter validates the actual DirtyIntent with original orjson/opaque fields
and converts *exact* before/after raw comparisons into `old/new/conflict`,
then sends canonical expected/Host/ledger/receipt marker strings, journal
phase, edit equality and existing optional decision/plan. The CLI accepts
one canonical strict versioned request on stdin, at most 64 KiB, no path
arguments. It returns one response with `version`, `requestSha256` and
`decision`; a malformed request/marker exits 2, no action.

The Rust classifier matches the original conservative state machine:
abort-unapplied, compensate-old, finish-abort-old, finalize-commit,
retain-commit, retain-abort or conflict. Independent marker identity and
recorded phase are required; matching old/new bytes alone are not
authorship. In particular, snapshot replacement followed by an interrupted
predecision phase remains conflict/quarantine, not a generated rollback.
Changing engine cannot relax the OS lock or actual write CAS.

## Explicit disposable verification (Linux)

```sh
cargo test --locked --offline --manifest-path crates/talyx_workspace_recovery/Cargo.toml
cargo build --release --locked --offline --manifest-path crates/talyx_workspace_recovery/Cargo.toml
export TALYX_NATIVE_DISPOSABLE_EDITOR=yes
export TALYX_NATIVE_RECOVERY_ENGINE=rust
export TALYX_NATIVE_RECOVERY_BINARY="$PWD/crates/talyx_workspace_recovery/target/release/talyx-workspace-recovery"
export TALYX_NATIVE_RECOVERY_BINARY_SHA256="$(sha256sum "$TALYX_NATIVE_RECOVERY_BINARY" | cut -d' ' -f1)"
export PYTHONPATH="$PWD/sdk:$PWD"
python crates/talyx_native_shell/tests/live_native_recovery_protocol_equivalence.py
python crates/talyx_native_shell/tests/live_native_dirty_recovery_fixture.py
python crates/talyx_native_shell/tests/live_native_dirty_release_fixture.py
```

Existing fixture private-profile gate still applies, and ordinary/default
invocations never select Rust. The explicit adapter verifies the configured
executable SHA256, snapshots the exact bytes in a Linux sealed memfd and
executes it with bounded stdin/response and minimal environment; an absent
seal/procfs/executable or wrong digest is a refusal. This is a disposable
Linux entrypoint, not a signed code-distribution guarantee. The original
Python executor remains responsible for data parsing and transactions.
No new production writer, startup gate bypass, auto recovery, real profile,
macOS/Windows or hardware power-loss claim. Later migration can replace the
actual executor/OS lock and SQLite/file durability independently, only after
equivalent verified real boundary tests.

## Actual Stage 49 acceptance (exact implementation source)

- Locked optimized Rust 4/4 tests and Release passed using Rust 1.101.0.
  The binary SHA256 for this Linux run was
  `1736bb5283dd5b8cccffa1531eed14c3a150becb7c3b8fb4f17b9cf67bc3c429`.
- Original Python/Rust differential 4,802/4,802 exact decisions:
  12 abort-unapplied, 6 compensate-old, 16 finish-abort-old, 8 finalize-commit,
  8 retain-commit, 8 retain-abort and 4,744 conflict. This is a pure protocol
  oracle, separate from actual original Host/worker evidence. Original Unicode
  codec, malformed/noncanonical marker and request refusal, wrong executable
  digest and no fallback passed. On this CPython build, seal constants were
  absent; the Linux UAPI values from actual system headers and explicit
  kernel F_GET_SEALS readback verified the immutable executable.
- Seven actual Host process SIGKILL recovery cases used the Rust answer for
  the original locked executor (pre-DB no-effect abort, actual saved-only
  DB compensation retaining dirty current, after-replace and after-snapshot
  conflict quarantine, recorded commit finalization, terminal idempotent
  retention and controlled newer raw snapshot conflict). Original startup
  continued to refuse fenced profiles. Valid-token wrong-binary SHA during
  pending DB recovery made no durable change; new authorization was needed.
- Actual terminal release selected Rust retain-commit/retain-abort before
  archive, passed four genuine process SIGKILL boundaries (archive, same-DB
  receipt, independent ledger, Host marker), preserved exact original
  data, then reopened original Host and Chart twice/three times. A newer
  ordinary edit/save on the reopened workspace survived old release replay;
  abort retained dirty current; ambiguous post-replace remained unreleasable.
  Actual valid-token wrong-binary SHA refused terminal release, no archive
  or data/marker changes. Startup admission and executor remain Python.
- Original 168 Python safety/contract tests passed. No UI was changed.
  All tests used Linux disposable synthetic profiles; no Market source or
  provider changes, Chart implementation changes, actual account/user
  workspace, installed product, Mac/Windows or power-loss claim.
