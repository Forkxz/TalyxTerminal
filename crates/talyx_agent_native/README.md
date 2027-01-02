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
- The original Agent module remains the authority for execution, access
  permissions, tools, provider credentials, model selection validation,
  approval scope/version, bot jobs/routines, and persistence. A one-time
  allow requires the exact current waiting approval card and its version.
  The native pane does not expose broad standing permission or credential
  changes. The original workflow remains available for features not yet
  migrated; nothing silently impersonates the user.

## Inventory and status

| Existing Agent function | This native slice |
|---|---|
| Chats list/filter/archive, create, restore, selection, pin, rename | Functional through original authenticated routes; 26-row real pagination and selected state migration |
| Conversation snapshot, ordered cards, events, rewind, earlier history, activity | Native authoritative reducer; history and rewind tested in reducer; ordinary original event tested with real Host |
| Text composer, stop, one-time allow/deny, plan accept/skip | Native typed user intents to original routes; approval version/refusal tests; no-model refusal in real worker; successful live provider/tool execution not tested |
| Basic message/approval/tool/card rendering | Native egui view, explicit unsupported card fallback; not equivalent rich Markdown, citations/navigation, attachment previews, task/child detail rail |
| Bots and groups list/select/thread, create, rename, duty, pin/hide, group creation and deletion | Native original-route workflow; actual real worker create/patch/group/delete and bot thread tests |
| Bot message, stop, approval, scheduled routines | Native explicit text send with original partial delivery receipt; version-checked one-time approval; scheduled recurrence create/edit/enable/pause/delete via original worker; tested real schedule lifecycle, no-model refusal; live provider execution, event-trigger editing, attachment/group replies, experience and notifications remain original workflows |
| Settings and models | Original settings read for real model choices. Credential management, skills/search, provider setup, budgets and memories remain original |
| File attachments, knowledge, tool references, history editing/fork/revert, queue, plans details | Remaining original UI workflows; no fake native stubs |
| DeepAgents/LangGraph execution, MCP and provider, worker storage/migrations | Original implementation retained, no independent backend migration yet |
| Shell Dock/module mount, saved workspaces, real desktop app packaging | Integration not done in this branch; Shell owns this. No standalone production Electron replacement |

This is an initial functional library increment, not complete Agent parity.
Next cohesive migration: native workflows for message attachments/history,
advanced event routines and settings UI through existing authoritative routes; settings UI
and tool execution backend as separate compatible domain steps.

## Reproduce

Using Rust 1.101.0 (minimum 1.95) and the original Agent/Host dependencies:

```sh
cd crates/talyx_agent_native
cargo test --locked --all-targets
cargo build --locked --example fixture_driver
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
runs. A no-model send is an intentional original refusal. The expanded test also creates and edits/delete synthetic bots and group, creates an inactive annual scheduled routine, edits/enables/pauses/deletes it without a run, and verifies a no-model refusal for both chat and bot. The test proves
this slice; OS-visible GUI, production integration, and real provider success
remain unverified.
