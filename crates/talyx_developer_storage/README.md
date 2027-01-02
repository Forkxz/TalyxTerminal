# Developer source CAS, batch rollback, history restore and checkpoint native storage

Independent portable Developer storage orchestration crate. PyO3 on the
original Python platform/file primitives, no second file writer or locking
scheme. The original Python caller holds its same ProjectService or
CheckpointStore lock for the full native operation.

## Actual migrated storage flow

Source write:

- Rust repeats the original ProjectService get/read-only and authorized
  path checks before touching the source and after making a new parent
  directory.
- Rust drives the same original shared file read and SHA-256 calculations
  and exact expected-version checks, including an appearing file while
  creating parents.
- Original history owner captures Before save; original UTF-8 encoder
  produces bytes; original temporary name and context-managed file write
  primitive write the candidate, then Rust rechecks original path authority
  and current-file digest before calling original portable replace_atomic.
- Original-equivalent cleanup on every conflict/failure, no silent retry or
  switch to another writer; original Saved history capture and original
  history warnings returned after success. Native return status and exact
  source digest have original semantics.

Immutable checkpoint write:

- Original CheckpointStore still validates document snapshot/source identity,
  builds canonical record/digest and byte-limit checks, and validates its
  checkpoint path/reference. Native transaction under its original lock
  checks the original submission receipt and returns it on an idempotent
  retry, otherwise calls the original portable atomic_json writer and
  original summary.
- Original exception translation, read/release, digest verification and
  original history/recovery policy remain unchanged.

Multi-file replacement and history restore (ABI 2):

- Original Developer validates every selected document/version, clean buffer,
  source version, path/identity permission and UTF-8 size, and prepares the
  exact ordered map under its original document lock plus project lock.
- Rust executes those admitted operations through the same original single
  file writer or the original selected-file unlink, captures the original
  Before save history, and records each actually written digest. On failure
  it restores only a path whose digest still matches this batch, continues
  restoring the other files after any external mismatch or OSError and
  reports the exact original list of failed rollback paths.
- Original Python publishes updated source snapshots/events only after the
  entire batch succeeded; the native code creates no second lock or writer.
- History restore drives the original history path authorization and verified
  read (retains BOM), then invokes the same original source CAS writer with
  the original expected digest. Python retains the async post-write refresh.

The native component accepts only the existing original storage object and
original callbacks/authorized target selected by its caller. It has no
standalone filesystem API, background worker, direct OS replacement
implementation, network, arbitrary path lookup or process launch. Python
original default remains intact when no explicit native artifact is
configured. No schema, manifest, public contract, or other plugin changes.

## Project registration and index lifecycle (ABI3)

Original ProjectService resolves/expands the selected directory, creates it when
explicitly requested, validates its directory status, and holds its existing
RLock. Native code selects an exact already registered root for explicit
name/identity rebind, otherwise the original deepest enclosing project, or
registers a new project with original ID/name/identity values. Explicit open
restores removed-list metadata and original project ID, removes only removal
markers and refreshes original root identity. New/restored registration
uses the same original atomic index writer and rolls back original dictionary
membership on an I/O failure, as original semantics require. Existing rebind
keeps original error policy. Original name lookup/manifest read unchanged.

Original removal authorization checks the selected project, expected root and
captured identity, async unsaved-document guard, and original protected-root /
linked/replaced-folder checks. Rust moves only the admitted listing to the
original removed index under the same lock, commits through original atomic
writer, restores original index state on write failure. Actual recycler
operation, second root identity check and original exception translation
remain original Python; no new source-side delete or recycle API. On recycler
failure the native restore-index helper restores the original listing before
original persistence. The native part never moves/removes a source file/folder.
Wrong pinned artifact now also rejects before creation of any directory.

Original/native disposable registration/remove targeted suite 18 each passed
(8 expected Windows/protected skips, 4 real home/drive/repository/data root
tests intentionally excluded for synthetic-only runs). Actual original/native
Host Worker each 15 public calls: manifest name, nested reuse, explicit rename,
dirty buffer and stale root identity refused, saved CRLF source preserved,
list-only forget and complete Host restart, same original project ID/name
restored. Source directory never removed. The unit fixtures also check
deepest nested project, actual replaced synthetic root explicit rebind,
new/restored index persist failure rollback, no notification on failed commit,
removed metadata restored across restart, source preservation. Original
synthetic recycler callback tests cover failure/original root guard, no real
Windows trash call or real user roots. Prior source CAS, multi-file rollback,
history and checkpoint direct and real worker tests passed under ABI3.

## Authorized project path, stat, scan and physical read (ABI4)

The original selected ProjectService owns the registered root and identity.
The Rust extension executes the same exact path validation under that owner:
existing selected project summary, portable Path.resolve/is_dir, original
root identity, original relative normalization and PurePosixPath restrictions,
read-only selected-reference exact normcase, resolved containment. No new
arbitrary path API, credentials, alternate root, filesystem authority or
platform-specific bypass. Original uri parsing/locate/reference enrollment
and original portable Python Path and identity helpers remain unchanged.

Native stat constructs original missing/file/directory rows, canonical URI,
actual original mtime/size/inode version and original identity. Native scan
enumerates exactly the original authorized directory through Path.iterdir,
checks every entry through original stat/path, preserves exact unavailable
lexical link URI row on original OSError/ContractError, then original
casefold/directory-first sort owner and existing cursor pagination. No
filesystem traversal beyond original behavior. Native read uses original
RLock, original path + stat, exact 16MiB size and file-kind gate before raw
read, original portable shared-read callback (Windows share semantics
unchanged), original UTF-8 BOM decoder/native document decoder selection,
NUL/binary error translation, original history callback only if not read-only,
original content digest. No new OS I/O handle or write authority.

Actual direct fixture on one disposable root compared 29 exact old/new
outcomes: canonical URI, physical stat identity/version, exact case ordering,
in-root alias and missing link, unavailable external link lexical rows,
failed traversal/backslash/colon/NUL/outside link/missing/directory/oversize
before raw read, binary/NUL refusal, UTF-8 BOM/CRLF history bytes, literal
percent path, selected reference read without history and refusal of sibling,
real replaced synthetic root refused. Outside fixture content preserved.
Actual genuine public original/native Host Developer Worker each 16 calls:
same seven paginated tree rows, exact six original denial codes/messages,
valid BOM content and source digest, literal percent source, selected project
only; actual root replacement denied, outside sentinel intact. Only genuine
Developer Worker started; no real user project or protected roots touched.
Prior original/native storage CAS/immutable checkpoint, batch rollback/history,
and actual source/project Worker comparisons re-passed on ABI4.

## Project location/reference and original buffer admission (ABI5)

Original portable file URI parse/normalization remains original Python
file_path/url2pathname/canonical_uri adapter (one decode, original local
scheme/localhost policy and platform drive behavior). Rust executes original
registered project/reference choice, explicit and deepest stable selection,
previousRoot mapping only for explicit selected project, original exact
read-only reference match, subsequent original project.path authorization,
the same explicit register-versus-read-only/no-register rules. The original
selected reference identity is computed from original normalized file and
parent identity, original file availability, same original hash. Enrollment
and restore use the original ephemeral reference map under original RLock,
never add a writable project or grant sibling access. Explicit stale reference
identity fails as before. Original portable filesystem/URI helpers and index
writer remain the same owner.

Actual DocumentService under original asyncio lock uses Rust for source
identity lookup over original records, original enabled contributed-provider
descriptor selection, file source/context metadata, and post-await admission.
Rust preserves original source identity hash callback, original deepcopy,
selected current provider read-only descriptor and reply rules, new-source
unregistered/missing refusal, existing-buffer reload (original reloaded
callback), exact original candidate record including language/URI/source/
last external state. Python still owns original async source_read/extension
dispatch, original Host authorization and provider payload, sole recovery-file
commit and event publishing. No second buffer registry/authority, provider
invocation, external program or direct OS handles. Recovery/async coordination
remains original Python. Source/target opaque metadata not reinterpreted.

Actual direct same synthetic root original/native 12 locate outcomes exact:
deepest versus explicit selection, prior root explicit remap, localhost and
literal percent one-decode URI, nonlocal invalid URI refusal, unregistered
refusal, selected reference enrollment and same ID after reopen of service,
adjacent file refusal and actual replaced reference parent stale identity.
Original/native targeted document/foundation 33 tests each: existing real
document service synthetic provider fixture exact opaque target identities,
dirty draft/reload conflict and original read-only/disabled-provider behavior,
no event or new record on unregistered missing or rejected provider.
Actual genuine original/native public Host Developer Worker each 16 actions:
clean shared file reread, dirty deleted buffer and same document ID preserved
through real Host restart, missing/unregistered refusal, original ephemeral
reference ID restored after restart, read-only edit and sibling refusal,
source/reference sentinels preserved. Only original Developer process.
Prior ABI5 direct storage/batch/path and genuine original Workers also
requalified, no real user/protected files or external provider process.

## FileHistory physical index, content-addressed blobs and retention (ABI6)

Original FileHistory sole owner, original project-key _directory validation
and same original RLock. Rust executes physical index load, original source
key/setdefault, duplicate revision suppression, content digest and blob
insertion with exact original file cap/UUID/timestamp/stable ordering.
Original shared-read and atomic bytes writer callbacks and original portable
Path remain the only physical I/O. Rust runs original selected retention-plan
owner (native document-domain or original Python fallback), exact JSON index
serialization and original atomic commit, then removes only original
unreferenced history blobs under selected history directory, never source
files. Original commit-before-cleanup and write-error/orphan semantics remain
unchanged. Actual capture, newest-first list and verified revision read with
original digest, UTF-8/BOM/binary refusal and original error policy. No
separate writer/database, direct filesystem API or path authority. Original
ProjectService still captures history/warnings under existing permission
and source workflows.

Actual same synthetic root-content original/native direct physical fixture
27 outcomes byte-exact index and blobs with deterministic UUID/time,
shared content dedup and per-file/total retention, prior index preserved
on blob/index injected failure, original orphan semantics and commit-before-
cleanup failure, next original capture cleanup, oversize/no-revision rule,
binary and corruption refusal, invalid project-key refusal, source sentinel
untouched. Prior direct storage/CAS/checkpoint/batch/path/reference fixtures
re-passed with ABI6. Genuine original/native Host Developer Worker each118
actions: 52 actual source saves -> exactly 50 retained revisions, newest
value-51 / oldest value-02 and seed evicted. Actual history-index referenced
blob digest set matched old/new, all physical bytes verified against digest;
two checkpoint selections exact. Actual complete Host restart preserved
revision identity and exact index bytes, same selected versions, 50 cap,
sibling source unchanged. Original native loader verified in both worker
generations. No real project paths or actual external programs.

## Document recovery/save/resolve/revert orchestration (ABI7)

Rust loads original recovery record JSON from the original recovery directory,
using existing path and decoder; actual recovery commit writes (or removes
clean recovery file) through original atomic writer/missing-ok portable unlink
before replacing original live buffer and original event/snapshot callback.
Failed recovery commit does not replace live buffer or publish a new event.
Explicit purge preserves original pop-before-unlink behavior and original
effect/error semantics. No new recovery directory, ID format, second writer,
database, independent registry, or Host/SDK transport.

Under original asyncio lock, Rust prepares original captured save request,
version/readonly, conflict/clean refusal/receipt, completes original async
save via original saved/journal callbacks and exact captured reply while
newer concurrent provider edits are retained. Original file read/write/CAS and
provider extension await/lock-release points remain Python. Native final
discard/resolve candidate after original asynchronous source read maintains
original sourceVersion checks, dirty/content/version/external-state rules
and original recovery/event commit. Native undo/redo computes original
disk vs buffer modification flags, exact redo snapshot, BOM choice and final
buffer state; original async history preservation, physical CAS/recycler and
provider writes and checkpoint journal authority unchanged. Native watcher
candidates exclude removed project IDs and final success/error handling
preserves original asynchronous stat/source reads, error dedup,
reloaded version semantics and live-only unchanged-stat update. Original
workspace cleanup/provider authorization/actual process remains original.

Original/native targeted document/recovery 34 tests each passed; new actual
synthetic recovery unlink failure after physical source commit preserves
previous live dirty generation and prior recovery bytes/no new event,
physical source effect remains truthful, explicit re-read/resolve works.
Actual watcher repeated same source error commits once, successful authorized
reread clears and publishes original disk event once. Existing tests cover
concurrent provider save while edits continue, dirty/restart, stale source
and version, guarded discard, checkpoint and resolve. Previous direct
source/batch/path/location/history physical fixtures all pass on ABI7.
Actual genuine original/native Host Developer Worker each16 actions passed:
clean save, stale buffer version and stale external resolve exact conflict
errors, physical CAS conflict followed by explicit mine resolve and CRLF
save; actual unsaved recovery file was retained byte-for-byte across
complete original Host restart, same document/version recovered. Subsequent
external conflict and explicit external resolve cleared dirty/conflict and
removed the original recovery file while source and sibling sentinels
remained intended. Original native loader verified both Worker generations,
no external provider or debug process.

## Fixture-only explicit opt-in

A trusted deployment test on a disposable source can select:

```sh
TALYX_DEVELOPER_STORAGE_NATIVE=/absolute/path/to/libtalyx_developer_storage.so
TALYX_DEVELOPER_STORAGE_NATIVE_SHA256=<exact verified built artifact SHA256>
TALYX_DEVELOPER_STORAGE_DISPOSABLE=yes
```

The exact absolute artifact SHA and fixture gate are checked before a source
or checkpoint write transaction. The original project registration metadata
path is independent. No provider, document or public input can select a
native extension. Native ABI 7 specified (obsolete ABI 1/2/3/4/5/6 rejected), wrong hash or missing disposable
gate fails closed. The expected current CPython extension ABI must match
the original worker; this Linux CPython3.12 verification is not shipped
Python3.13, macOS or Windows packaging qualification.

Built with locked offline Rust1.101 / PyO3 0.24.2, actual fixture library
SHA-256 `1319fc22e14f5ecade607004656d85cf3cf913c432bbe04d75e3c7245f3d9c3d`.

```sh
PYO3_PYTHON=/path/to/original/python cargo build --locked
```

From repository root with original Host dependencies:

```sh
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/storage_store.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_worker.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/batch_store.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_batch_worker.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_project_worker.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/path_read_store.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_path_worker.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/locate_store.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_admission_worker.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/history_store.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_history_worker.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_recovery_worker.py /absolute/path/to/libtalyx_developer_storage.so
```

Actual original/native ProjectService results and source bytes matched
exactly: UTF-8/CRLF and source SHA, stale digest, appearing file while making
parent directory, real outside edit after the temporary write before CAS,
injected atomic replace and partial temporary write failures preserving external
bytes and removing temp,
original path/root identity/read-only checks, and exact history warning.
Immutable checkpoint record bytes and canonical digest identical, idempotent
submission and conflict, injected atomic failure original checkpoint intact,
wrong reference refused. Wrong artifact and missing fixture gate refused
before affected write.

Actual genuine original Host/Developer worker both modes: compared five
original state/source byte outcomes, source edit/save digest, immutable
checkpoint exact read and retry, explicit restore preserving previous
draft, actual dirty external edit conflict, full original Host restart and
read, original explicit conflict resolution, save and new checkpoint.
Native loader verified in both original worker generations when enabled.
All source paths are disposable synthetic fixtures; no real user project
files, extra process launch or arbitrary command. No performance claim.

Actual original/native dual-lock batch fixture acceptance: edit, delete and
create exact source bytes and document states; stale admission prevents all
writes, final failure restores prior replacement/deletion/new file, actual
external rollback digest mismatch preserves changed file and still restores
other files, injected rollback I/O failure still restores other files, real
changed deletion target remains untouched, and no partial buffer/event is
published. History restore verifies original BOM/CRLF bytes and stale CAS,
with original async post-write callback only on successful commit.

Actual original/native public Developer workers each accepted 16 calls and
returned identical clean snapshots, versions, saved SHA-256 values, and
actual file bytes for edit/delete/create. Stale admission wrote nothing.
The native history restore rejected a stale digest and then restored exact
original BOM/CRLF from the original verified history, refreshed original
document contents, and retained the original writer/authorization boundary.

### ABI 8 — immutable Developer document checkpoints

Original CheckpointStore RLock, Python JSON/digest/platform atomic writer remain authoritative. Native storage owns actual physical load and integrity/selection/submission/release, and original DocumentService locked capture and restore application; the awaited open/provider, exact authorization, original set_content, journal and recovery remain unchanged. Explicit resolution preserves the newer local buffer in a fixed checkpoint before replacing only the editor buffer, not the source file. Default off and fixture-only.

Unit parity: tests/unit/test_developer_checkpoints.py and tests/unit/test_developer_documents.py -k checkpoint. Actual original Worker parity: crates/talyx_developer_storage/tests/real_checkpoint_worker.py. No real user project or external language process.
