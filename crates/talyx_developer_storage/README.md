# Developer source CAS and immutable checkpoint native storage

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

The native component accepts only the existing original storage object and
original callbacks/authorized target selected by its caller. It has no
standalone filesystem API, background worker, direct OS replacement
implementation, network, arbitrary path lookup or process launch. Python
original default remains intact when no explicit native artifact is
configured. No schema, manifest, public contract, or other plugin changes.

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
native extension. Native ABI 1 specified, wrong hash or missing disposable
gate fails closed. The expected current CPython extension ABI must match
the original worker; this Linux CPython3.12 verification is not shipped
Python3.13, macOS or Windows packaging qualification.

Built with locked offline Rust1.101 / PyO3 0.24.2, actual fixture library
SHA-256 `3f0efc26e11cfc9340f4d5572be6e25498a7c0ba42727f606086bd3f26387e9e`.

```sh
PYO3_PYTHON=/path/to/original/python cargo build --locked
```

From repository root with original Host dependencies:

```sh
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/storage_store.py /absolute/path/to/libtalyx_developer_storage.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_storage/tests/real_worker.py /absolute/path/to/libtalyx_developer_storage.so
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
