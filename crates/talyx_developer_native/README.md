# Developer native module

Independent Rust/egui migration of the Developer plugin, based on
`4f0ef745dbf40682c6007dbd9a4f99c35f49404f` (TALYX 0.4.11).
This is a **functional native primary panel and embedded-editor migration**, not a full product replacement. The manifest and original React/Monaco entry are unchanged. The sole original
backend extension is an optional version guard on the existing private discard route. The original backend still owns project registration,
permissions, document source canonicalization, versioning, save and recovery.
The Shell owns its authenticated transport and workspace transaction.

## Module boundaries

- `Workbench::new(Scope, saved_json)`, `start_restore()`, `ui(&mut egui::Ui)`.
  Scope contains the owning workspace, panel, mount, module generation and epoch.
  The Shell must validate the same scope at dispatch and delivery; it must not
  relabel a reply from another generation or reuse a model across generations.
- `take_request()` emits an exact ID and a typed action/private-route request
  targeting the **existing** Developer API. `complete(Reply)` accepts only the
  matching scope and in-flight ID. The controller never holds credentials,
  opens a filesystem path, constructs a Host URL, or launches a process.
- `document_changed(scope, event)` and `projects_changed(scope)` consume
  scoped authoritative event notifications; no optimistic external data.
- `capture_state()` preserves unknown original v6 state fields, and captures
  the original `view`, `activeProjectId`, `sources`, `activeSource`, and
  `treeWidth`. Incomplete restore retains the old saved state and refuses
  workspace preparation. `begin_prepare_save(unique_submission_id)` waits for
  actual document edit/save/read-back receipts followed by the original
  checkpoint request. Then `state().prepared` contains the exact candidate
  state, with the original checkpoint reference. Only
  `finish_workspace_save(scope, submission_id, accepted)` promotes it.
  A failed outer layout write **does not roll back source files already saved**
  under the original prepareSave authority; this matches original Developer's
  separation of source save and workspace persistence. The old workspace state
  remains unmodified. The current integration does not claim that the Shell
  has wired the original coordinated workspace writer or `onSaved` hooks.
- `prepare_leave()` conservatively vetoes dirty, unresolved, unknown,
  preparation or restore state until resolved; the Shell owns panel-close
  coordination. The workbench has one buffer per authoritative document ID.
  Native embedded-view participants share the original mount-group dirty guard;
  actual cross-window arbitration and Shell connection remain subsequent work.

## Feature inventory / migration status

| Original Developer function | Native status at this slice |
|---|---|
| Home/open existing source project; project navigation and lazy file tree | Real original project routes with native egui workbench; no arbitrary direct file access |
| Primary editor/tab/shared document buffer and original open target | Native multiline text editor, one buffer per authoritative document ID, deduplicated tabs; current text editing, source reference read-only, Ctrl/Cmd-S |
| Shared-document editing, conflict and save | Real `documents.edit` using expected version, exact receipt, no auto replay of ambiguous writes, disk and concurrent buffer comparison using original APIs; real file save/read-back; fail-closed dirty guard |
| Workspace restore, checkpoint, prepare/leave | Original saved JSON preserved and actual checkpoint/restore actions, exact coordinator completion acknowledgment; local participant model only |
| Original embedded `editor`, `project_editor` | Native shared authoritative buffer, original mount-group dirty guard, original selection and changed/opened events, read-only overlay, genuine tree navigation; exact turn rejection, position in UTF-16, marker details. Scope provided by integration; cross-window/Dock participant acceptance pending. |
| Original embedded `text_editor` | Native controlled editor with delayed-owner-echo protection, LF normalization, keys/focus, assist request/answer and UTF-16 insertion offsets. Explicit native completion/inspect controls replace Monaco provider UI; Monaco-equivalent semantic highlighting/hover/autocomplete and native OS-window acceptance remain. |
| Recovery listing / compare/checkpoint resolution and file history UI | Native list, compare and explicit history restore against original saved digest, reopen recovery, exact-version orphan discard, checkpoint conflict compare/keep-current/use-saved preserving the prior current input. |
| New module templates, module packaging/reload, portal and SDK reference UI | Native SDK/help browser, original built-in template project generation, original real ZIP export, module status, UI handoff to original platform for install/reload/external editor; original backend remains authoritative. |
| Actual language-service session, external editor, debug operations, task/agent development support | Native opt-in Python language session: real original resolution, typed socket lifecycle, current-version diagnostics, completion/hover/signature/definition/references review and explicit same-buffer completion insert/save. Multi-document sessions, automatic refresh, completion with additional edits, semantic syntax/inline Monaco UI, navigation and rename remain. External editor/module runtime use reviewed platform handoffs only; debug/task execution remains original. |
| Actual integrated Dock, authenticated Host routing, cross-participant commit, Electron reopen on original workspace and macOS/Windows | Shell integration and release acceptance remain unverified |

The `developer_fixture` binary is a disposable JSON-line test harness, NOT a
production transport. It emits the same model requests as the native panel;
its Python drivers forward them to a real original Host and original Developer
worker under the repository's established test harness. The driver creates
only temporary synthetic projects and never executes IDE/debug/task/network
actions. Typed handoffs are inspected and cancelled in tests. No Market, Chart, Shell or cross-plugin code changes here.

## Reproduce

From this crate:

```sh
cargo test --locked
cargo build --locked
```

From the repository root with normal original Host dependencies (Python 3.12
was used for this Linux fixture; the release target remains unchanged):

```sh
PYTHONPATH=.:sdk python -B crates/talyx_developer_native/tests/real_host.py \
  /path/to/target/debug/developer_fixture
PYTHONPATH=.:sdk python -B crates/talyx_developer_native/tests/real_utilities.py \
  /path/to/target/debug/developer_fixture
PYTHONPATH=.:sdk python -B crates/talyx_developer_native/tests/real_portal.py \
  /path/to/target/debug/developer_fixture
PYTHONPATH=.:sdk python -B crates/talyx_developer_native/tests/real_language.py \
  /path/to/target/debug/developer_fixture
PYTHONPATH=.:sdk python -B -m pytest -q tests/unit/test_developer_documents.py \
  tests/unit/test_developer_checkpoints.py tests/unit/test_developer_recovery.py \
  tests/unit/test_developer_project_view.py
```

Verified in the isolated Linux environment: Rust 1.101.0, egui 0.37.0 locked;
22 reducer/render tests, 38 original document/checkpoint/recovery/project-view Python tests; real Host + original Developer worker (50 actual requests), then distinct restarted Host/worker (11 actual requests) restoring 3 tabs and exact contents. The actual native embedded editor/proj view shares the authoritative buffer with the workbench: edits visible across both, read-only overlay refusal, last-group protection, exact superseded source receipt rejected, initial project root and outside path rejected. The controlled text editor tests UTF-16 offsets and late/stale/surrogate-split assist results independent of providers. Tested UTF-8 and CRLF
load, actual edits and source saves, read-only references, shared ID, wrong
scope/reply ID, a true competing writer, disk changed after comparison, a real
successful edit with deliberately lost acknowledgment (no automatic retry),
original checkpoint and failed outer state acknowledgment. Actual egui shapes
and tessellation were exercised headless in the primary and embedded views;
no claim of interactive desktop or complete feature parity.

## Native embedded view mounting

For views authorized within the same Developer owner scope, the Shell calls
`mount_document_view(view_id, mount_group, DocumentViewProps)` or
`mount_project_view(view_id, mount_group, ProjectViewProps)`, draws
`paint_view(view_id, ui)` and drains `take_view_events(view_id)`. Property
updates use `update_document_view` / `update_project_view`; a late previous
open/read receipt cannot substitute another view's source. `prepare_view_leave`
and `unmount_view` keep last-owner dirty documents, and `prepare_group_leave`
checks the original shared mount group. `begin_prepare_save` flushes documents
shown by the primary and embedded views, but captures only the primary
workbench's original checkpoint/tab refs as before. In production the Shell
must maintain the exact mount scope and handle failed close/prepare outcomes.

For an owner-controlled string (no Developer document/Host state), construct
`TextEditor` from the original `TextEditorProps`, call `ui`, update
controlled props, and drain `TextEditorEvent`. The owner's original assist
provider answers exact request IDs; the editor does not evaluate responses,
run code, or fetch any language service. Invalid/stale/expired UTF-16 completion
ranges are ignored, no old owner echo overwrites newer edits. The current
renderer is egui's code editor, not a complete Monaco/Python LSP replacement.

## Recovery and portal integration

History and recovery are part of the same workbench, not another document
store. Each request and response is scoped to the owner. A history restore
requires the exact previewed revision, buffer version and saved-file digest;
a failed or lost mutation receipt cannot be silently retried. The orphan
discard flow also checks the reviewed version atomically within the original
Developer service lock through an optional private route body. The original
React no-body invocation remains compatible. Existing checkpoint conflict
resolution preserves the prior input through the original checkpoint store
before selecting the saved version, and does not overwrite sibling input.

The portal uses the original contribution registry, documentation and module
template/packaging entry points. The native panel cannot invent an extension
entry, workspace identity, or filesystem path from untrusted responses. A
typed platform handoff is reviewed and drained once using `take_handoff()`;
the integration must bind the original platform action and return the exact
scope and receipt to `complete_handoff()`. Cancellation or ambiguous outcomes
never trigger an automatic retry. No native process launch, installation,
external editor, debugger or network activity is claimed by these tests.

## Language session boundary

The editor offers an explicit language-session control for a displayed Python
file. `enable_language(document_id)` submits the original private
`POST /language/resolve` via the ordinary Workbench queue. A null reply shows
unavailable without opening a socket. On a matching original non-null reply,
`take_language_command()` yields a `Connect` with a `LanguageTicket` and the
encoded original private path, followed by exact-ticket `Send` and `Close`
commands. The Shell must bind those to the authorized original module socket;
never relabel or replay commands across generations. It supplies
`language_connected`, `language_message`, and `language_disconnected` only for
that actual ticket. There is no network or process implementation in this
crate. The socket owner is responsible for its own resource limits and timeout.
One explicitly selected Python document per workbench can be analyzed in this
slice. Closing the view retires its session, newer input cancels outstanding
feature requests, and exact UTF-16 completion selection applies a local edit
through the existing versioned document path. Versionless diagnostics are
not treated as exact current markers; server notification/command execution,
snippet expansion and implicit edits to other files are not performed.

The original no-language-support response was verified with a real Host
and Developer worker (six actual requests, no socket). The existing repository
deterministic Python language-server fixture was tested through the original
LanguageService/LanguageServer relay, with the native controller receiving a
completion, explicitly inserting it and the original Host committing the
actual disposable file. The fixture process cleaned up. This is not the real
basedpyright engine or production WebSocket acceptance: two original tests
requiring the installed basedpyright package failed due its absence in this
Linux environment. The original Monaco/frontend language path is retained
for unmigrated behavior; Shell must not expose an unconnected session as ready.

## Native reference reader and logs

The module owns an inert Markdown reference reader: original Developer
`help` source items use `documents.read_source {source, full:true}` without
implicitly mounting a tab. Explicit **Open in editor** admits the original
source through the existing reference-open path. Grouped supports use the
original GET `/help`; the rich catalog/guide requests are typed read-only
`HandoffKind::ReferenceDefinitions`, `ReferenceCatalog {cursor}`,
`ReferenceGuide {module, topic, cursor}`. The Shell may call
`HandoffKind::read_action()` to obtain the exact original authorized platform
action and must pass the actual outcome back to `complete_handoff` with the
same scope and id. Handoff IDs are separate from ordinary developer requests;
reject foreign/stale/replayed results. Catalog revision/paging is validated,
guides are bounded (16 pages, 16 MiB). No active external URLs, HTML execution,
network requests, or image downloads; link labels are inert. Body styles
and Markdown code/tables/headings/list/quotes are native; translations remain
the original catalog strings.

`HandoffKind::Logs {module_id}` now renders the original secret-redacted
`platform.modules.logs {id, tail:300, maxChars:12000}` receipt with module
identity, state, shown/total lines, truncation marker and bounded ordered
lines. Refresh reuses the original selected project; **Copy** is only an
explicit local egui clipboard action. No unredacted log reading or alternate
log source, no module process code, no IDE/debug/external execution.

The module-owned controller can be tested with `tests/real_reference.py`
using the actual authorized original Worker/Host and disposable fixtures.
The Shell owns the real platform dispatch: this crate exposes typed
operations and validates receipts, not a second Host transport. The Shell's
product integration must independently accept these read-only handoffs and
use the pinned UI crate before claiming end-to-end GUI catalog/log parity.
