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

## Stage 50 — actual Rust durable recovery-file executor

A second small binary, `talyx-workspace-persist`, replaces **actual**
recovery metadata-file writes in the explicit stopped-profile fixture:
DirtyJournal phase, Host fence, durable decision, no-effect abort plan
and terminal archive. Original Python still proves the full profile
authority and historical process exclusion, retains the profile OS lock,
validates DirtyIntent/canonical domain data, compares old/new snapshot
and SQLite rows/edit/receipt, and owns the actual SQLite transactions and
staged marker deletion. In particular it never rewrites the workspace
snapshot as part of recovery, and this binary cannot write a snapshot,
Chart DB or another file outside the five-name allowlist.

The Rust binary takes no path arguments. It receives one canonical
bounded header (version, inherited directory fd, inherited original lock
fd, single allowed
basename, expected old absent or exact length/SHA256, new length/SHA256,
and null hold in real execution), newline and exact validated new bytes.
The Python adapter independently checks the original private disposable
`/tmp/talyx-native-dirty-recovery-*/data/platform` scope, opens with
O_DIRECTORY|O_NOFOLLOW, passes that fd **and the existing held
HostInstance flock fd**, and executes the SHA-verified sealed binary.
The Rust side verifies owned directory identity and private parent, exact
original lock pathname/inode and contention on an independent descriptor,
then confirms exclusive flock on the inherited same open-file-description
without ever LOCK_UN. If the Python executor dies, that inherited
description retains exclusion until the Rust subprocess itself exits;
an independent or unlocked descriptor is refused. Only then do target
reads use openat O_NOFOLLOW|O_NONBLOCK, owned
single-link regular file, exact byte hash and stable metadata. It
creates an exclusive 0600 sibling, writes all bytes, fsyncs the file,
rechecks the exact old image plus inode metadata, atomically replaces
in the same directory (Linux renameat2 NOREPLACE for expected absence),
fsyncs the directory, verifies exact new bytes on readback, and returns
request SHA256/new-image acknowledgement. The Python adapter also
checks actual readback under the existing lock. Error/timeout/unknown
outcome is not success, retry or a Python fallback. Verification of
the exact persistence executable precedes recovery mutations.

The expected old bytes come from the original validated journal,
independent Host marker, canonical decision/plan, or expected archive
absence. Existing-file replacement is a CAS **under the original
cooperative HostInstance profile lock**, not a claim of atomic
content-CAS against arbitrary uncooperative same-UID writers;
absence uses actual NOREPLACE namespace CAS. No user-selected path,
general writer, real account/profile or production route. A process
kill before rename may leave an invocation-private temporary sibling
in the disposable directory; the destination stays old/absent and
the next attempt never deletes unrelated or earlier temporary files.
A kill after rename is a visible new image without acknowledgement;
before directory fsync it is not a power-loss durability guarantee.
Ambiguous state follows the existing recovery/quarantine protocol.

Default Python path remains original durable_bytes, with no Rust
selection unless explicitly opted in for a fresh disposable profile.
Linux sealed-fd test only; no Windows/Mac portability claim. In addition
to the Stage49 commands above:

```sh
export TALYX_NATIVE_RECOVERY_PERSISTENCE=rust
export TALYX_NATIVE_PERSIST_BINARY="$PWD/crates/talyx_workspace_recovery/target/release/talyx-workspace-persist"
export TALYX_NATIVE_PERSIST_BINARY_SHA256="$(sha256sum "$TALYX_NATIVE_PERSIST_BINARY" | cut -d' ' -f1)"
python crates/talyx_native_shell/tests/live_native_recovery_persist_protocol.py
python crates/talyx_native_shell/tests/live_native_dirty_recovery_fixture.py
python crates/talyx_native_shell/tests/live_native_dirty_release_fixture.py
```

The standalone writer protocol probe kills real Rust subprocesses at
file-fsync-before-rename, after-rename, and after-directory-fsync for both
present and absent destination. It separately kills the actual Python
HostInstance lock owner while the held Rust child remains alive, checks
real ordinary profile lock denial until exact child exit, then retries
with a newly held lock and exact old image. The separate actual original Host and
Chart worker fault tests execute the Rust writer in the original locked
recovery/release path. Those are different acceptance scopes, neither
claims machine power-loss verification.

### Actual Stage 50 acceptance

Exact locked optimized Rust 5/5 tests and both Release binaries passed,
Rust 1.101.0, Linux. Recovery decision binary SHA256
`8c39fe6a660d34a2ee46f71d500d8f312ee19de7f7dbdadd58b8d015e05deb0e`;
persistence binary SHA256
`b77fd015daf48e544321ece133d20c67193cbe0dbf3df2073fbf656bad43e8c5`.
Actual standalone writer protocol passed 1 MiB atomic replacement
(reader observed only old/new), stale old/absence replay, malformed
header/hash, foreign directory, traversal/nonallowlisted name, symlink,
hardlink, independent and unlocked original lock refusal. Six genuine
Rust-child SIGKILL boundaries across present/absent destinations
preserved old bytes before rename or visible exact new bytes after
rename, never acknowledged an interrupted write, and refused stale
replay. The actual original flock owner was separately SIGKILLed while
a Rust child held the temp-fsync boundary: ordinary HostInstance acquire
was denied until the exact child died; a fresh original lock then
allowed the exact old-to-new operation. These are actual process and
namespace tests, not hardware power-loss tests.

The existing 4,802-case original Python/Rust decision oracle and
canonical marker refusal still passed with the common sealed adapter.
Seven genuine original Host SIGKILL recovery cases ran with Rust
decision **and Rust writer** selected, preserving exact prior
dirty-current/old-saved or new-committed images, startup quarantine,
idempotence and controlled conflict. Actual valid-token wrong Rust
decision or persistence executable SHA refused with durable evidence
unchanged before any recovery mutation. Actual release used the Rust
terminal archive replacement; four genuine release-process SIGKILL
prefixes (archive, DB receipt, ledger, Host marker) passed. Original
Host and Chart reopened commit and abort profiles, a newer ordinary
edit/save survived replay of the old release, and ambiguous replacement
remained unreleasable. Valid-token wrong Rust persistence SHA refused
terminal release before archive or marker changes. The actual original
recovery and release logs recorded 21 independently acknowledged Rust
file writes across the five allowlisted file kinds (13 recovery, 8
release workflow). The original 168 Python safety/contract tests pass.
All actual cases are synthetic disposable Linux profiles only; existing
production Python, SQLite executor, ordinary authority, Market providers
and Chart implementation remain unchanged.
