# Developer language session state (Rust, fixture-only)

This extension migrates the existing Developer LanguageServer's admitted synchronous
state transitions to Rust / PyO3. It uses the original object identities and original
dict/set storage on the existing asyncio owner. No new session registry, writer,
process launcher, socket, credential, document authorization or command API.

- Exact support-selected root lookup (longest original URI, original normalization),
  original Python language settings, changed/added workspace root decisions, and
  announcement state before original async notification.
- Existing document holders and owners through admitted didOpen/didClose and
  connection release. The original replacement-close and last-holder-close
  notifications still occur at their original async boundaries.
- Existing request sequence and pending future/(connection, original opaque ID)
  mapping. Cancellation resolves only an original matching connection's ID.
  Release drops only that connection's pending requests after original close
  notifications. Original response relay and futures remain under Python owner.
- Exact diagnostic target set from original URI normalization / holder set, with
  original fallback to currently attached connections.

IDE hand-off launch metadata (ABI2): original selected project and current
Host PID, native JSONC comment scan, exact name merge and attach configuration
data construction. Python retains original JSON decoder/trailing-comma
normalization, validation and translated errors, authorized path and atomic
writer, repeated-save no-op, CLI discovery and optional external IDE launch.
The native code neither discovers nor attaches to any process; it only receives
the original owner-selected metadata. Original test fixtures use disposable
launch files and mock the external launcher; no actual debugging session.

Original websocket routes/authentication, method allowlist/refusal, server requests,
subprocess launch, job lifetime, asyncio transport, environment selection and
package stamps remain original Python. The extension does not run commands,
act on edits, read projects or spawn anything. Environment not configured by
default; existing original implementations remain intact.

Fixture-only:
```sh
TALYX_DEVELOPER_LANGUAGE_NATIVE=/absolute/path/to/libtalyx_developer_language.so
TALYX_DEVELOPER_LANGUAGE_NATIVE_SHA256=<exact verified artifact SHA256>
TALYX_DEVELOPER_LANGUAGE_DISPOSABLE=yes
```

Loader requires exact attribute-checked pinned file and compatible ABI2 (ABI1 obsolete), rejects
wrong digest or missing fixture gate. No per-document or provider override.
Locked Rust1.101 / PyO3 0.24.2, Linux CPython3.12 fixture library SHA256:
`1014f9a3c061602a335e7eb965366fc7e17343c5ba9e01ca125192fe4fa1675e`.

```sh
PYO3_PYTHON=/path/to/original/python cargo build --locked
# from repo root
PYTHONPATH=.:sdk python -B crates/talyx_developer_language/tests/state.py /absolute/path/to/libtalyx_developer_language.so
PYTHONPATH=.:sdk python -B -m pytest -q tests/unit/test_developer_language.py -k 'not test_the_launcher_names_the_installed_server_and_keeps_inherited_python_settings_out and not test_the_real_server_marks_a_wrong_name_and_completes_a_module_from_the_declared_folder'
```

Direct original LanguageServer fixture: 70 exact original/native settings cases
including nested roots, case/percent normalization, Unicode and lone surrogates,
unknown and malformed sections, opaque request IDs and original Python unbounded
sequence. Wrong fixture gate and wrong digest refuse before native selection.

Actual existing deterministic original language subprocess and private-route fixtures:
16 passed original, 16 passed native; 2 actual basedpyright tests unavailable.
New three-window fixture verified distinct and shared document ownership, exact original
close/open sequence, diagnostic targeting, independent opaque IDs, unrelated
window cancellation refusal, correct owning-window translation, release of only
the departing window's pending requests, no late reply to detached window,
owner promotion, last-holder close, original idle process cleanup. Existing tests
also exercise initialization, original commands refused, server config/folders,
package-induced restart, two windows sharing a process, malformed JSON, and
unknown/private route session refusal. No real user project files or programs.
Actual basedpyright unavailable, IDE/debug integration and shipped CPython3.13,
macOS/Windows remain unverified. No performance or product package claim.

IDE actual original vs native fixture: 10 tests passed per mode. Original
JSONC parser behavior for comments, escaped quote, Unicode, literal comment
markers and trailing commas, original malformed errors; exact-name duplicate
replacement while unrelated author's configuration/top-level opaque metadata
retained, no-op mtime+bytes preserved; original atomic replacement failure
translated and left no partially-written launch file. Original debug route
reads the current selected module's PID on each call and refuses stopped or
absent module without overwriting prior config; external opener mocked.
All actual writes are temporary fixtures. Rebuilt ABI2 still passes the
16 language tests and direct 70 root/settings/opaque ID/gate checks.
