# Developer document domain (Rust)

This is a pure native backend component of the Developer plugin, independent
of egui, Shell and the Host. It migrates actual document-domain operations
called by the original Developer worker:

- Python-compatible inclusive line replacement, including CR/LF and Unicode
  line separators.
- UTF-8 source decoding, one UTF-8 BOM removal, binary/NUL rejection.
- Original snapshot projection and dirty-state calculation.
- Reload transition: always update stat; clean buffer follows the source,
  dirty buffer marks conflict without losing input.
- Local edit and original save receipt state patches, including the original
  no-op version behavior and conflict/source disposition.
- Original file-history retention decisions with stable timestamp order,
  shared-blob accounting, and per-file revision cap, revision selection and
  keep-BOM decode.
- Canonical checkpoint source ordering / duplicate rejection and exact subset
  selection. Opaque snapshots and original canonical digest stay in Python.
- Project status projection and directory-first tree ordering from original
  filesystem/identity facts and original Python Unicode casefold keys.
- Developer portal registered/candidate/external classification, duplicate
  root/module handling and stable ordering of original discovered metadata.

The original Python `DocumentService` and `ProjectService` remain the only
authorities for project ACL, path identity, original lock lifetimes, public
contract validation, native-result application, filesystem writes, digest/CAS,
source encoding, SQLite, recovery, checkpoints, history and events. The Rust
crate has no filesystem, networking, subprocess, lock or database ownership.
Candidate native buffer patches and metadata position plans are applied by the
original worker through its existing commit/storage path. Rust returns only
positions of existing metadata, never paths to delete or content to write.
The original FileHistory owner validates the plan shape, commits its index
and owns blob garbage collection; the CheckpointStore still validates reference
identity and canonical digest before selection. No shared modules, contracts, data format, or primary
process/Host behavior changes.

## Opt-in and compatibility

The default remains the original Python implementation; no binary is
required. A trusted deployment can explicitly configure the original worker
with *both* variables:

```sh
TALYX_DEVELOPER_DOCUMENTS_NATIVE=/absolute/path/to/libtalyx_developer_documents.so
TALYX_DEVELOPER_DOCUMENTS_NATIVE_SHA256=<exact verified built artifact SHA256>
```

Build in this crate with `cargo build --locked`. The library path and digest
are process deployment settings, not user document data, not public actions
and not a per-call choice. ABI 3, an absolute artifact path and an exact
SHA-256 are checked before loading; an explicitly misconfigured opt-in fails
closed rather than silently switching during writes. The adapter does not
read any file selected by an editor. This isolated Linux build and worker-mode
test do not certify a shipped macOS/Windows library, or a packaging/installer
pipeline. Keep the default Python fallback until those gates are validated.

The C ABI receives bounded in-memory UTF-8 JSON or raw source bytes for
decode, returns a JSON envelope, and uses a paired allocation/free operation.
No arbitrary operations or file paths are accepted. Opaque source/context fields and wide integer source versions stay in the
original Python owner; Rust only compares their typed identity, retaining
exact representation and ordering. The current
native ABI supports requests up to 128 MiB, not an unbounded allocator;
large-document release qualification remains separate. Original source write
encoding and file digests are not moved by this slice.

## Verification (Linux)

```sh
cargo fmt --all --check
cargo test --locked
cargo build --locked
```

With the repository's original Host dependencies, from repo root:

```sh
PYTHONPATH=.:sdk python -B crates/talyx_developer_documents/tests/differential.py /absolute/path/to/libtalyx_developer_documents.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_documents/tests/real_worker.py /absolute/path/to/libtalyx_developer_documents.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_documents/tests/metadata.py /absolute/path/to/libtalyx_developer_documents.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_documents/tests/real_metadata_worker.py /absolute/path/to/libtalyx_developer_documents.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_documents/tests/project_portal.py /absolute/path/to/libtalyx_developer_documents.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_documents/tests/real_project_worker.py /absolute/path/to/libtalyx_developer_documents.so
```

The pure oracle tests compare against the existing Python implementation:
2,500 synthetic line-edit cases, 507 UTF-8/BOM/binary cases, 2,700 transition
cases (each covers reload, snapshot, edit and save patches), wrong pinned
artifact refused. Six Rust semantic tests also pass. The actual matched
worker fixture starts original default and native-enabled Host/Developer,
then separately restarts each, compares 16 actual receipts/bytes and verifies
the original native loader startup log, actual Unicode/CRLF line editing and
save, binary/stale/overlap refusal, clean external reload, dirty external
conflict, unsaved restoration and explicit resolution/save. All sources are
disposable fixtures, never real user projects. No performance claim or
production-default change.

The UI crate `talyx_developer_native` is separate; its authenticated fixture
workflows can be rerun with the same opt-in environment variables to exercise
the existing original worker with the native pure-domain implementation.

ABI 2 added the history/checkpoint metadata operations; ABI 3 adds project
and portal metadata. Obsolete ABI 1/2 artifacts are rejected during opt-in
initialization. The original/default
mode continues to use the Python retention oracle and original checkpoint
implementation.

Metadata verification compares 1,500 generated history plans (including
equal timestamps, shared versions and both limits), 500 checkpoint selection
and ordering cases plus duplicates/missing references, and 507 keep-BOM
raw decodes; exact results. The actual original stores are exercised in
both modes on a disposable directory with a reduced byte/count limit: eight
history captures and identical shared-blob eviction, exact checkpoint file
bytes and digest, source file untouched. Separately the real Host/Developer
worker accepts 115 calls in each mode through its existing public actions:
52 actual source saves, at the original 50 revision limit exactly the same
latest and oldest retained texts ("value-51" and "value-02"), initial
revision evicted; captures two actual documents and reads identical selected
texts via the original checkpoint authority. No synthetic lowered threshold
was used in that actual worker path.

Project/portal verification covers 16 availability/reference combinations,
500 directory-order cases (including Unicode casefold collisions), 1,800
registered/candidate/external classification cases including duplicates and
stable ties. The actual original and native-enabled Host/Developer workers
each accepted nine public calls and returned identical directory-first
Unicode tree order, actual available/unavailable/replaced project states,
reference read-only behavior, registered external module in local project
list, an unregistered developer folder in local list, and a catalogued
external module only in external list. The original Host supplies a fallback
local source for every catalogued module; the unregistered local fixture is
created after catalog discovery, not installed or launched. Only the
original Developer process runs in the fixture. Python still performs all
project ID/path/identity checks and authorized manifest reads, retrieves
original Host state and module sources, formats original opaque metadata,
and owns project registration/storage. Native catalog output is a checked
position plan, not paths, installation actions or runtime commands.
