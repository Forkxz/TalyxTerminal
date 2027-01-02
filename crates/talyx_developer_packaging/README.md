# Developer module packaging native execution

Independent Developer backend component; no egui, Shell, Chart, Market or
shared Host changes. The native PyO3 extension owns three actual execution
loops on existing original Python file objects:

- Consume the original lazy archive-member iterator and write to its
  already-open `zipfile.ZipFile` (actual archive data/compression remains the
  original portable zip implementation). Count the actual written members.
- Stream and hash the actual resulting archive via the original opened
  file handle and hashlib in the exact original 65,536-byte chunks.
- Write validated template targets in the original staging folder via the
  original Python Path mkdir/write_text semantics (UTF-8, newline setting),
  preserving original order and exceptions.

The original Python Developer remains sole authority for module ID and
template path validation, filesystem/manifest discovery, protected output
choice, symlink and build artifact exclusions/warnings, resolved path
policy, ZIP context/temporary cleanup and atomic replace, staging folder
rename and failed contract cleanup, Host contract generation and project
registration. The Rust extension receives only the original approved
member/target iterator and already-open file objects. It opens no archive
path or process on its own, introduces no second writer and does not
execute any generated module.

## Development support declaration metadata (ABI2)

The original SDK/Host selects enabled provider implementation records and the
original DocumentService/ProjectService resolves the document/project. Rust
now filters that exact snapshot by the original source kind, case-insensitive
fnmatchcase file pattern, provider ID and project-kind rules. Rust builds
the built-in then enabled-provider template catalog and creation-entry
catalog in original order (including default category and icon behavior),
and decides only whether the selected provider identity, capability and
requested declaration are admitted. No alternate provider lookup or dispatch.
Original Python retains error codes/text, exact payload, async extension
authority, validation of returned file paths/content/manifest, and open-target
validation. Disabled, missing, wrong-capability or undeclared requests never
call the extension. An unknown native decision refuses rather than dispatching.

Matched actual original Developer Context fixture exercises source/provider/
project/fnmatch Unicode and negation rules, no-project rule, original catalog
metadata/defaults and six declined requests with zero dispatch; exactly two
intended calls (render and open) with original payload, disabled provider
refused on refresh. Existing original portal test verifies built-in and
third-party metadata and removal of disabled records. Tests run original
and native; fixture callbacks deterministic and no real provider launched.

## Fixture-only explicit opt-in

Original Python remains the default; no native extension required. For a
disposable fixture only, the original worker can be configured with:

```sh
TALYX_DEVELOPER_PACKAGING_NATIVE=/absolute/path/to/libtalyx_developer_packaging.so
TALYX_DEVELOPER_PACKAGING_NATIVE_SHA256=<exact verified built artifact SHA256>
TALYX_DEVELOPER_PACKAGING_DISPOSABLE=yes
```

The explicit artifact and exact SHA, absolute path, fixture gate and ABI 2 (obsolete ABI1 rejected)
are checked before native support selection or the original project/contract/staging or archive writer starts. No provider or document selects an extension. The original caller
does not silently switch after a native failure. Default release behavior,
original schema and public contracts remain unchanged. Actual shipped
Python 3.13 extension packaging and Mac/Windows acceptance are separate.

Linux verification used locked offline Rust 1.101 / PyO3 0.24.2 on the
original fixture CPython 3.12, compiled artifact SHA-256:
`a01a8757e57ff6e02c917b62f8e0bf23950c6d4b2f4401ebe488a7c4628f152c`.

```sh
PYO3_PYTHON=/path/to/original/python cargo build --locked
```

From repository root with original Host dependencies:

```sh
PYTHONPATH=.:sdk python -B crates/talyx_developer_packaging/tests/packaging_store.py /absolute/path/to/libtalyx_developer_packaging.so
PYTHONPATH=.:sdk python -B crates/talyx_developer_packaging/tests/real_worker.py /absolute/path/to/libtalyx_developer_packaging.so
```

Direct original/native same-source ZIP: bytes, digest, member order, and
symlink warnings were exactly identical (five members, archive >65,536
bytes verified across multiple chunks). Injected third-member write failure
preserved the existing archive exactly and removed its temporary file.
Template stage: seven exact matching file bytes, invalid relative path
refused, staging write failure and Host contract failure both leave no
partially installed folder. Invalid artifact/missing fixture gate refused
before writes. Outside symlink target remained untouched.

Actual original Host + Developer worker (only Developer allowed to run):
both original and native modes accepted the same five public actions,
created the original built-in backend template, generated the original
V5 contract via the authorized Host, edited and saved its disposable
source, exported a real ZIP with seven identical member SHA-256 hashes
and exact warnings; actual archive SHA/size/count independently checked.
Generated fixture module never installed/launched. No external network,
debug commands or real user project files. No performance claim.
