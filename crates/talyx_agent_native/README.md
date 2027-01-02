# Native Agent plugin — functional compatibility slice

Baseline: `4f0ef745dbf40682c6007dbd9a4f99c35f49404f`
(TALYX 0.4.11, Agent 2.0.0, manifest v5). This crate is a transport-free
egui module, not an alternative Host, not a replacement for the original
Python executor, and not enabled by any production entry point yet.

## Integration interface

- `AgentController::new(Scope, PanelState)` binds one real workspace,
  panel identity and monotonically non-reused mount/module generation supplied
  by Shell. Read saved v6 Agent panel state using serde. `capture_state()`
  round-trips unknown opaque JSON keys, canonicalizes old `objectId` only
  after original `restore_selection` returns, and uses the original
  `mode`, `conversationId`, `botLineId` keys.
- `AgentPane::show(&mut egui::Ui, &mut AgentController)` renders only the
  mounted panel interior. Shell supplies window style, host authentication,
  Dock, module generation, and workspace lifecycle.
- `take_requests()`: `Request { id, scope, route, operation, value }`.
  Dispatch each through the **existing authorized private route**,
  POST `/m/agent/{conversation|settings|bots}` via the Host's actual window
  session. The JSON body is `{"operation": operation, "value": value}`;
  the workspace is bound by the embedding Host, never by arbitrary payload.
  Before dispatch, verify the exact current scope and authorization. Responses
  use `Response { id, scope, result: Result<Value, Value> }`; never replay
  effectful commands on transport failure. Return the original contract error.
  Request IDs are unique within a mount, and a replacement mount must receive
  a different generation. No credential, filesystem, networking or IPC code
  is present in this crate.
- Subscribe through the existing Host to `agent.conversation_changed`,
  `agent.bots_changed`, `agent.settings_changed`; translate the authentic
  event into `Event` with exact scope. Events are notices, not actual message
  data. The reducer reads the original cursor-based event pages and handles
  rewind by re-reading the authoritative snapshot. On transport reopen call
  `notify(scope, Event::Reopen)` to catch missed events. One outstanding
  snapshot/event cursor per conversation; late foreign/replaced responses
  cannot update another conversation. No success is represented by a
  fabricated message, tool effect, approval or turn.
- `presence(active, visible)` and `leave()` use original scoped presence
  semantics. Drain old-scope leave requests before replacing/dropping
  the actual authorized participant. Do not route them under a new panel.
- Rich chat Markdown renders original text-only blocks (headings, inline
  code, emphasis, lists, quotes, tables, fenced code and source/reference
  labels). HTML stays literal text. Only a source explicitly bound by the
  authoritative current card may become a source intent. A reference marker
  resolves through the original `reference` private route and exact
  snapshot-bound kind/target/workspace/selection epoch, not through guessed
  URLs. `take_navigation()` drains typed `NavigationIntent` (scope, current
  conversation, Panel/Object/Source target). Shell must validate current
  original owner and conversation again before routing it through the
  existing authorized panel/open-source UI. No native URL/file/panel effect.
  Original authorized file attachment opening and history rewrite intents
  are explicit user actions; neither is executed in the synthetic live gate.
- Native child threads retain their own non-reused selection epoch, exact
  parent workspace/conversation/child identity, strictly increasing original
  detail cursors and authoritative card projection. Closing, rewinding,
  replacing or leaving a parent chat retires its child state. Child-stop is
  an explicit confirmed action on the current running child only; no native
  cancellation or optimistic state transition. The original worker decides
  stop legality and execution.
- The original Agent module remains the authority for execution, access
  permissions, tools, provider credentials, model selection validation,
  approval scope/version, bot jobs/routines, and persistence. A one-time
  allow requires the exact current waiting approval card and its version.
  The native pane does not expose broad standing permission or credential
  changes. The original workflow remains available for features not yet
  migrated; nothing silently impersonates the user.

## Native settings view integration

`SettingsController::new(SettingsScope)` and `AgentSettingsPane::show(ui, controller)`
are an independent participant for the ten original manifest settings views.
`SettingsScope` names the exact view type, actual view instance ID, non-reused
generation, `Level::Global|Workspace`, and optional actual workspace ID. A
global view may have no workspace; a workspace-level view must have the actual
workspace. Only General/Chats/Bots/Personalization declare workspace-level
defaults. Do not substitute a fake workspace. A `SettingsRequest` uses the
original **settings** private route with `{operation,value}` and the original
authorized window/view scope. Preserve the original permissions and forward
the exact matching `SettingsResponse`. Never log a request body containing
`credential`; the value is a one-shot user-entered credential for the original
secret authority, not native persistence. The test-only `settings_driver`
explicitly refuses all credential requests. Settings views use authoritative
reads and refresh after each explicit mutation, no automatic mutation retry.

## Inventory and status

| Existing Agent function | This native slice |
|---|---|
| Chats list/filter/archive, create, restore, selection, pin, rename | Functional through original authenticated routes; 26-row real pagination and selected state migration |
| Conversation snapshot, ordered cards, events, rewind, earlier history, activity | Native authoritative reducer; history and rewind tested in reducer; ordinary original event tested with real Host |
| Text composer, stop, one-time allow/deny, plan accept/skip | Native typed user intents to original routes; approval version/refusal tests; no-model refusal in real worker; successful live provider/tool execution not tested |
| Basic message/approval/tool/card rendering | Native egui view, explicit unsupported card fallback; Rich original-dialect Markdown and scoped reference/source/target navigation intents; actual original authenticated reference-read and native rendering with no external open; original Tasks/Changes/Attached summary rail now native, with exact current-card module/file/child navigation; inline binary previews remain partial |
| Bots and groups list/select/thread, create, rename, duty, pin/hide, group creation and deletion | Native original-route workflow; actual real worker create/patch/group/delete and bot thread tests |
| Bot message, stop, approval, scheduled routines | Native explicit text send with original partial delivery receipt; version-checked one-time approval; scheduled recurrence create/edit/enable/pause/delete via original worker; tested real schedule lifecycle, no-model refusal; live provider execution, event-trigger editing, attachment/group replies, experience and notifications remain original workflows |
| Settings and models | Separate native settings controller/view interiors for all ten declared views. Original real global/workspace defaults and reset, instructions, revision-bound memory editing, search settings, skills list, knowledge bind/access/unbind, usage and spending limit, model list/local setup and model config, existing connection credential replacement (untested with actual key). Official/relay metadata setup, explicit original profile/discovery/test requests, advanced model price/cache/ability/context override editor, and scoped test cancellation intent now native. Original credential authority unchanged; no actual provider/key used in fixtures. Initial Tavily setup and advanced provider transport acceptance remain original. |
| Chat files, history and rules | Actual original workspace/knowledge virtual file lookup, add/remove attachment, search, Markdown export, chat deletion with pre-delete focus release, rule read/revoke, exact card fork/retry and turn revert/queue intents. Attachment-only compose and refusal preserve draft. History edit/rewrite and attachment open explicit original-route intents now implemented, actual destructive rewrite/resend and OS opening not qualified. Transport-free Shell picker selection and original chunked raw upload now native; test-only synthetic picker verifies actual original upload routes. Shell OS picker and inline binary previews remain integration gates; no real user file is accessed in fixtures. |
| Child-run details | Native original child-read pages with exact owner/cursor and replacement epoch; read-only detail view and explicit stop intent. Actual original worker completed-child fixture validates two pages, 52 deduplicated details, exact foreign workspace/parent refusal and native egui frame. Running child stop route/engine remains original and no live child execution is tested. |
| DeepAgents/LangGraph execution, MCP and provider, worker storage/migrations | Original graph execution/middleware and complete native installer migration remain; selected native runner/pass coordinator, graph stream/review/model callback projection, exact prior-call receipt lookup and business continuation now own the corresponding original execution domains. Independent `talyx_agent_store_native` crate now migrates durable conversation/turn/cards/events, approval/call/idempotency, Bot records/routine/wake, child journal, model catalog/preferences, knowledge grants/reference lookup and usage-request/group-budget data domains under its fixture-only opt-in and the original relevant sole SQLite connection/transaction lock. |
| Shell Dock/module mount, saved workspaces, real desktop app packaging | Integration not done in this branch; Shell owns this. No standalone production Electron replacement |

This remains a functional native Agent library, not complete Agent parity.
The original store compatible native domain migration is documented in
`../talyx_agent_store_native/README.md`. Remaining original provider/engine,
original provider transport/credential acceptance, Shell OS picker/test cancellation integration, inline binary previews, remaining Bot event/experience UI and Shell/OS-visible acceptance remain separate migration gates.
The existing original Shell bounded `agent.chat/list_metadata` contract is
carried byte-for-byte: read-only inline workspace chat metadata, no active
turn/card/context projection or result-file publishing. This is separate
from the full authenticated native Agent private route.

## Reproduce

Using Rust 1.101.0 (minimum 1.95) and the original Agent/Host dependencies:

```sh
cd crates/talyx_agent_native
cargo test --locked --all-targets
cargo build --locked --examples
cd ../..
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
  python crates/talyx_agent_native/tests/live_original_agent.py \
  crates/talyx_agent_native/target/debug/examples/fixture_driver /tmp/agent-proof.json
```

If a custom `CARGO_TARGET_DIR` is in use, supply the corresponding driver
path. The driver is a JSON-lines **test** entry point, not a network server or
GUI executable. The live test creates private temporary storage, starts
the original Host and official worker, establishes an authentic window
WebSocket, uses original authorized private HTTP forwarding, subscribes to
original conversation events, and renders actual native egui frames headlessly.
The worker audit denies non-loopback network; no external provider or tool
runs. A no-model send is an intentional original refusal. The combined test also creates and edits/deletes synthetic bots and groups, creates an inactive annual routine, edits/enables/pauses/deletes it without a run, verifies no-model refusal, selects/attaches/removes an original workspace file, exports a real Markdown file, deletes a disposable chat after original focus release, and exercises the ten native settings views with actual global and workspace scope, instructions, original search setting mutation, knowledge bind/read-write/read-only/unbind, usage and spending limit. No real credentials or provider actions. The test proves
this slice; OS-visible GUI, production integration, and real provider success
remain unverified.

The actual original child-thread test independently opens two original Host lifetimes,
seeds completed synthetic child detail records only while the first worker is stopped,
then opens the exact authorized original child-read pages and renders the native child
view. It does not run a model or child task. See `tests/live_child_thread.py`.

## Additive summary, attachment and provider participant contracts

- `summary::project` derives exactly the original three sections from current
  authoritative cards (running-first work, newest non-undone change set, user
  attachments). The egui rail can open beside a wide chat or collapse in a
  narrow view. Every row revalidates the exact current card/target binding;
  file and attachment navigation use only the existing original private route.
- `take_attachment_picker()` returns a one-shot scope/conversation/selection
  epoch/token intent. Shell owns the OS picker and must revalidate current
  scope. `accept_attachment_picker(&intent,name,bytes)` accepts only the
  caller's explicit selected file bytes, never any path or directory access;
  dismissal/cancellation retires the token. Native stages one selection at a
  time, supports repeated selections as distinct attachments, and only an
  explicit Attach action starts the original `upload_start` → 128 KiB
  `upload_chunk` → `upload_finish` flow (10 MiB per original file limit).
  Validate exact original ID/name/MIME/size/offset/finish receipt before
  exposing an attachment, no retry or guessed cleanup ID. An abandoned
  in-flight upload may only clean its known old-conversation ID via the
  original remove route if its response is delivered under the old scope.
  Native Request debug redacts chunk bytes; Shell/Host must avoid payload logs.
  Actual OS picker integration is NOT provided by this crate; the fixture
  supplies fixed synthetic bytes and verifies original Worker storage.
- ModelsSettings supports original official/site and relay metadata setup
  (credential entry remains a separate explicit existing original action),
  selected model/profile binding, pricing/cache/ability/context overrides,
  known local-connection discovery and explicitly confirmed original model
  tests. Only original backend grants credentials and executes provider
  transport; the real metadata fixture runs ProviderCatalog without
  ProviderService. Discovery/test responses in Rust tests are inert synthetic
  receipts. `take_cancellations()` exposes exact SettingsScope/request ID
  for Shell to stop waiting with original transport; no guarantee that a
  dispatched provider request stopped. Shell actual cancellation integration
  remains separate.

Bot configuration and local experience editor now use the original private
module routes. A selected Bot can choose an existing tool-capable configured
model, explicit Off/Ask first/Auto mode (Auto confirms), and only the
original library's writable virtual folder choices. No external provider
invoke or arbitrary physical path is possible from this controller. The
lessons/ledger editor has scoped read, Markdown preview with noninteractive
links, draft/cancel/save and confirmed exact known backup rollback. Receipts
must match selected bot, request, epoch, virtual folder and mode; stale
responses are inert, failed save preserves the local draft, original file
content remains authoritative and rollback rereads. No guessed backup or
native filesystem access. Dirty local draft blocks panel-internal mode/bot
switch, and new `unsaved_experience()` is an additive Shell pre-leave check
for its actual workspace retirement/unsaved confirmation. Saved PanelState
remains unchanged; drafts are not persisted. Actual OS Show-in-folder and
OS picker/authorization remain Shell/original platform-owned; the module
does not choose a physical path or invoke provider consolidation.
