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

## Stage 51: explicit Rust same-database saved-only recovery

The existing stopped disposable recovery controller validates the complete
original DirtyIntent, one-time authority, exact historical stopped Host and
worker identities, current snapshot and receipts under HostInstance flock.
With the additional explicit option below, the Rust DB executable performs
the actual original saved-only recovery transaction, not a second decision
or a generic SQL bridge. The same exact inherited flock description and
private chart directory fd are held throughout. An independent lock probe
must show contention. The binary is SHA-verified and sealed before use.
No real profile, general DB filename, live worker mutation, Chart algorithm
or Market source/provider compatibility is changed.

Only the original chart.db in the bounded disposable profile may be opened,
with original WAL mode, synchronous FULL, BEGIN IMMEDIATE, no arbitrary SQL
or table arguments. The exact two-chart ordered raw current/saved inventory,
prior edit receipt text, and pending transaction marker must match.
The three fixed transitions are:

* no-effect abort: insert the exact aborted receipt only, no Chart row change;
* compensation: CAS only saved_revision and saved_document back to the exact
  dirty preimage and atomically transition the same-DB pending receipt;
* commit finalization: no Chart row mutation, exact same-DB pending to
  committed receipt CAS.

The opaque current documents/revisions are never written by this executor.
It checks the original schema and raw pre/post rows and receipts before and
after SQLite COMMIT. Python also performs independent original readback.
An interrupted invocation is not acknowledged, retried or silently switched
to Python. A new explicit authorized recovery uses the original evidence
classifier. Exact terminal rows can complete the existing release workflow;
ambiguous and foreign state stays fenced. The original ordinary admission,
production/default Python recovery and terminal release deletion logic remain
unchanged. The actual test exercises Linux process-kill recovery, not
hardware power-loss durability; macOS/Windows are not verified. The
schema, exact sealed executables, private profile and lock are an explicit
fixture-only contract, not a general production storage API.

In the Stage49/50 disposable environment, build the optional bundled SQLite
executor alongside the two existing tools:

```sh
cargo test --release --locked --features db-recovery --manifest-path crates/talyx_workspace_recovery/Cargo.toml
cargo build --release --locked --features db-recovery --manifest-path crates/talyx_workspace_recovery/Cargo.toml
export TALYX_NATIVE_RECOVERY_DB=rust
export TALYX_NATIVE_DB_BINARY="$PWD/crates/talyx_workspace_recovery/target/release/talyx-workspace-db-recover"
export TALYX_NATIVE_DB_BINARY_SHA256="$(sha256sum "$TALYX_NATIVE_DB_BINARY" | cut -d' ' -f1)"
python crates/talyx_native_shell/tests/live_native_recovery_db_faults.py
python crates/talyx_native_shell/tests/live_native_dirty_recovery_fixture.py
python crates/talyx_native_shell/tests/live_native_dirty_release_fixture.py
```

Rust uses pinned rusqlite 0.37.0 with bundled SQLite 3.50.2; the actual
original Python fixture uses SQLite 3.55.0. The original WAL database is
opened and read back across the two implementations, not a copied or
reconstructed test database.

### Actual Stage 51 isolated acceptance

The optimized locked crate tests (5/5) and three Release executables
passed on Rust 1.101.0 Linux. The exact DB binary SHA256 is
`1f562bad522efe18d7d736a934913a6b806d77d4e4e95e80748b07da382fe173`.
The actual original Host/Chart stopped-profile tests held and SIGKILLed
the Rust process before and after SQLite COMMIT for compensation and
commit finalization; concurrent original HostInstance acquisition was
refused. Fresh authorized recovery selected compensate-old / finish-abort-old
and finalize-commit / retain-commit respectively. Original pending or exact
terminal same-DB receipt and raw current/saved images were preserved at
each boundary; subsequent explicit release and original Host/Chart reopen
succeeded. The genuine pending recovery refused a valid-token wrong Rust
DB SHA before any durable mutation. Exact raw edit mismatch, changed
current/saved bytes, well-formed foreign transaction marker with regenerated
checksum, wrong directory, independent held-lock descriptor, and stale
transaction replay all refused with exact expected errors and unchanged
original evidence. Seven original Host process-kill cases still passed;
ambiguous/newer-conflict cases did not mutate rows/snapshot. The prior
4,802-case decision oracle, genuine file writer and parent lock process-kill
tests, and 168 original Python contract tests passed with the common
inherited-lock helper.

## Stage 52: terminal same-database receipt retirement

The explicit stopped-profile original release controller, under its
separate one-time release authority and exact historical HostInstance
flock, persists the exact terminal archive first. With the same explicit
Rust DB opt-in as Stage51, it then delegates only the original fixed
`DROP TABLE native_save_transaction_receipt` transaction. The Rust
executable accepts only a commit or abort terminal retirement request with
an exact archive SHA256. It independently reads the actual owned archive,
verifies canonical checksum, terminal identity and exact terminal receipt,
raw row and edit hashes, full archived journal bytes and canonical intent
hash, exact actual snapshot bytes and hash, terminal decision and Host
marker under the inherited original lock. No generic path/SQL, no
current or saved Chart row write, no provider access. The actual database
receipt and the complete raw current/saved/edit rows must match inside
BEGIN IMMEDIATE, in original WAL and synchronous FULL mode. It refuses
unexpected incoming foreign-key references before DROP to prevent
implicit cascades. Before COMMIT and after COMMIT it verifies exact
receipt absence and unchanged rows/edit, and verifies the same archive
and original fence evidence. Python also checks exact acknowledgement and
independent original readback.

Only the original release controller may delete the independent Chart
ledger and final Host marker, in their original order after the archive
is durable and actual receipt is absent. No blind retry or fallback on
a failed or killed Rust child. A fresh explicit release recognizes only
the original monotonic prefix; after a committed-but-unacknowledged DROP,
it skips the already absent receipt, then clears the other fences. Old
all-clear release replay remains a read-only acknowledgement and cannot
rewrite newer ordinary data. Default/production Python release remains
unchanged unless the same explicit disposable Rust DB option is selected.

The new original Host fixture exercises actual Rust process SIGKILL just
before and after SQLite COMMIT for both committed and aborted terminal
profiles. Ordinary live startup stays fenced until the existing release
sequence finishes. The isolated negative probe challenges wrong executable
and archive SHA, a canonical but foreign archived row hash, exact raw
edit mismatch, a controlled incoming receipt FK, and a controlled newer
current row. It never admits a real user workspace or live provider.
Linux process-kill durability only, not machine power-loss, Mac or
Windows verification.

Use the Stage51 commands plus:
```sh
python crates/talyx_native_shell/tests/live_native_release_db_faults.py
```

### Actual Stage 52 acceptance

The new exact optimized executable SHA256 is
`b19f1c5cc5afd12e88582c2401f1be236aec4a59b3f54a7ca5c505d818219727`.
The actual original Host/Chart terminal fixture passed all four
commit/abort × before/after COMMIT Rust DROP process kills. At each hold
the original OS profile lock denied concurrent HostInstance acquisition;
after the kill original CLI remained terminal/fenced, exact archive,
snapshot, current/saved rows, prior edit and remaining two guard markers
were unchanged. Before-COMMIT termination retained the receipt; after-COMMIT
termination left exact absent receipt with no acknowledgement. Fresh
release skipped that committed removal, completed the original ordered
ledger/Host cleanup, and original Host/Chart reopened. Both committed
cases admitted a genuinely newer ordinary edit/save, and old release
replay did not overwrite it. Both aborted cases preserved dirty current.

Actual wrong binary digest (valid separate one-time release token) was
refused before archive replacement or DB retirement. Wrong archive SHA,
a recomputed valid-checksum archive with foreign row hash, changed raw
edit, controlled incoming foreign key, and controlled newer current row
all refused with exact expected reasons and unchanged evidence; the
original actual release and startup refused the newer conflict. The
controlled incoming FK's own row remained intact. The existing 168 Python
contracts, 4,802 decision cases, prior file persistence/lock process kills,
and locked default/optional Rust tests (5/5 each) passed.

## Stage 53: original independent Chart ledger unlink

The original separate terminal release authority and inherited
HostInstance lock remain responsible for admission. After the exact
terminal archive exists and same-Chart-DB receipt has been retired, the
same explicitly opted-in Rust database executor may perform one fixed
unlink of `modules/chart/native-save-fence.sqlite3` in the inherited
private Chart directory. It verifies the exact owned single-linked inode,
device, length and SHA256, retains the actual open ledger fd, checks the
original one-table/one-row SQLite ledger in DELETE journal mode with the
exact terminal marker, and refuses any WAL/SHM/journal sidecar. The actual
original Chart DB is opened read-only with the exact ordered current/saved
rows, edit receipt and absent same-DB receipt. It also independently
verifies the full actual durable archive, journal intent, snapshot,
decision and retained final Host marker as Stage52. No generic delete,
caller-selected path, live worker, Chart business mutation, or Market
provider change exists. The fixed `unlinkat` is followed by actual fsync
on the inherited Chart directory and exact absence/raw/Host/archive
verification. The namespace comparison is under the original cooperative
profile lock, not arbitrary hostile same-UID file replacement protection.

If a process dies after unlink but before directory fsync, the original
controller can observe the absent ledger while the final Host marker
remains. A fresh separately authorized release explicitly invokes a
Rust absence-only verification and directory fsync, under the same
archive/raw state and original lock. It never retries unlink, creates a
ledger, or removes the Host marker. This ensures the different Host
directory is not cleared ahead of chart-directory durability. The
original Python final Host marker removal remains unchanged, as do
all-clear replay acknowledgement and production/default Python behavior.

The actual original terminal fixture exercises commit/abort disposition
at each before-unlink, after-unlink and after-directory-fsync process kill
boundary. The absent-prefix resumption itself is killed at fsync before
another authorized release. It also verifies strict refusal of an
existing same-DB receipt, foreign archive/marker, same-byte stale ledger
inode, sidecars, premature absence-sync and stale old unlink. Tests use
only disposable Linux profiles; process-kill durability and actual
directory fsync are not hardware power-loss guarantees or Mac/Windows
verification.

Use Stage51/52 environment and:
```sh
python crates/talyx_native_shell/tests/live_native_release_ledger_faults.py
```

### Actual Stage 53 acceptance

The new exact optimized DB binary SHA256 is
`c2103f114434390f5fec426636fe9911c2a28a986aaec9e0bfc71c4c373fddc2`.
All six actual original Host/Chart committed and aborted terminal cases
passed process SIGKILL before unlink, after unlink, and after actual
directory fsync. The original OS lock denied concurrent acquisition
during each Rust hold; original CLI refused startup while the archive,
raw current/saved rows, edit receipt, snapshot and Host guard stayed
exact. Before-unlink kills retained the exact ledger; after-unlink and
after-fsync kills left receipt/ledger absent and Host marker present.
All four latter cases additionally killed a fresh Rust absence-only
resume at directory fsync, preserving Host-only quarantine. A later
explicit release completed the exact original ordered final Host removal.
Original Host/Chart reopened all six cases; committed cases admitted
a genuinely newer ordinary edit/save and previous release replay
preserved it. Aborted cases retained dirty current and old saved state.

The actual controlled negatives refused a still-present same-DB receipt,
wrong archive SHA, canonical foreign ledger marker, same-byte different
inode, original sidecar, premature absence-sync and stale old unlink
with exact expected errors; original evidence and file contents were
unchanged by refused Rust operations. The legitimate exact release then
reopened the original Host and preserved a newer ordinary save. This is
a scoped cooperative-lock and process-kill test; no real profile or
production release was activated. The Stage52 four actual receipt DROP
kill cases and exact negative regressions, 168 original Python contracts,
4,802 recovery decision oracle, prior file/parent-lock process kills,
and 5/5 default and 5/5 optional optimized Rust tests and Release passed.
