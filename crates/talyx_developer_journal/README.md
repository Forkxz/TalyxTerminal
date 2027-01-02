# Developer document-change journal native core

The original Developer worker still owns checkpoint material, workspace/call
authorization, the DocumentService lock, the SQLite connection, database
path, PRAGMA options and transaction context, all commits/rollbacks and
checkpoint release. The native PyO3 module owns the fixed SQL and native
row projection for the existing `changes` table, without opening a second
SQLite connection or choosing a path:

- initialize the exact existing table schema;
- insert one recorded change with original authorized checkpoint references;
- query original call/run filters and project the same public metadata;
- read original/changed references and select/update redo target;
- return the same original workspace-reference cursor for the Python owner
  to release checkpoints, then delete only matching journal rows.

There is no new database, migration, row/schema revision, credential access,
filesystem writer or alternative SQLite implementation. The extension calls
the exact original Python `sqlite3.Connection` from Rust. It does not commit,
roll back or create connections. Re-opening the same database in another
selected worker mode is supported, but a worker fixes its selected journal
mode at initialization.

## Fixture-only opt-in

The default uses the original Python journal; no native extension required.
The original authorized worker in a disposable test can explicitly select
an exact extension artifact:

```sh
TALYX_DEVELOPER_JOURNAL_NATIVE=/absolute/path/to/libtalyx_developer_journal.so
TALYX_DEVELOPER_JOURNAL_NATIVE_SHA256=<verified built SHA256>
TALYX_DEVELOPER_JOURNAL_DISPOSABLE=yes
```

The original Python loader requires a pinned absolute artifact, hash,
compatible Python ABI/native ABI and explicit disposable gate before opening
the database. It never imports a module selected by a document, request,
provider, or a generic search path. There is no optimistic fallback after
a native operation. Platform packaging and default enablement are separate
release gates.

Build using the repository's Python runtime; an extension build for Python 3.12
is not a Python 3.13/Windows/macOS release qualification:

```sh
PYO3_PYTHON=/path/to/original/python cargo build --locked
```

From repository root with the original Host dependencies:

```sh
PYTHONPATH=.:sdk python -B crates/talyx_developer_journal/tests/journal_store.py /absolute/path/to/libtalyx_developer_journal.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_journal/tests/real_worker.py /absolute/path/to/libtalyx_developer_journal.so
```

Verified Linux build with locked offline Rust 1.101/PyO3 0.24.2 and original fixture
CPython 3.12; library SHA-256
`ae3a57e695e5f39b894a72cc68c8f8e3e032a099b962c11133e439c65f62a53e`.

These fixtures use only disposable source and journal data; the original
recorded-call authorization and restore flow remains in the original Host.
The storage test passed exact original/native rows/schema/projection (including
non-file contribution metadata),
duplicate/error rollback, explicit transaction rollback, durable cross-mode
reopen, redo checkpoint preservation and workspace cleanup. The actual worker test passed in both
original and native modes: original AI-call interface records two edits/saves,
restarts the genuine Developer worker, Undo restores original BOM/CRLF, Redo
preserves a later disk edit, redo reference is replaced, and original
workspace-close callback releases only its journal/checkpoint references
while preserving sibling journal and source. Exact native loader observed
before and after restart. Both direct storage and actual worker tests also
passed with the existing opt-in native document domain ABI 3. No external
launcher or real user project is involved. This does not certify a production
package or actual end-user IDE/desktop acceptance.
