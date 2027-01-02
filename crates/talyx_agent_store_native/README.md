# Agent native durable journal domain

This independent PyO3 extension implements the existing Agent conversation/turn/card
and approval journal read and mutation operations, including call receipts and
send-request idempotency, plus Bot/group durable directory, lines, messages, routines and queued-wake domain plus ChildRuns journal, settings/catalog/preferences/knowledge and usage
journal data. It is not a model, provider, policy engine, MCP
implementation or replacement Host.

## Ownership and compatibility

* `ConversationStore` retains its original single `sqlite3.Connection`, schema,
  WAL, outer nested transaction handling, rollback and post-commit event delivery.
  Rust owns the journal SQL and its selected domain transitions. It uses that same
  connection, not a second SQLite library/connection, no duplicated write, no
  dual-write migration, no extra event dispatcher and no schema changes.
* JSON is encoded/decoded with the existing Python semantics (ordered keys, Unicode,
  no NaN); timestamps and card order keys use the existing clock/formatter. Original
  material enrichment, runtime defaults/description, higher-level operation gates,
  original permission/ACL checks, ID construction, provider execution, scheduler,
  child-run/supplement/checkpoint logic and recovery orchestration remain Python.
* Rust implements workspace-checked conversation lookup, pinned/paginated lists,
  saved ancestor restore, unread/seen, active/business-running lookup, whole-turn card
  pagination, event cursors, durable conversation/turn/cards/events, terminal state
  transitions (including running process steps), approval lookups/request/decision/
  one-time consumption/invalidation, recorded calls, send-id conflicts/receipt reuse,
  and deletion after the original ownership/active checks.
* Native Bot operations retain exact original workspace/entry-kind lookups,
  row ordering, line mapping, message last/unread state, routine storage and
  list, recent-post filtering, due-plan coalescing, round-limit decisions,
  and queued-wake persistence/merge. The original Python calendar adapter
  still interprets IANA time zones and RRULEs; the original event input
  truncation/omitted-sequence summary remains the compatibility callback.
  Original worker open-workspace/paused state, admission, dispatch, event
  subscriptions, asynchronous model execution, notification and permission
  ownership are unchanged. Native code only computes/persists the selected
  record transitions. It never schedules a timer or starts a worker.
* Native ChildRuns operations use existing parent-conversation workspace/owner
  checks, exact sorted JSON store of child records and details, original stamp
  formatter, child detail event sequence, step/business-running accounting,
  pages of 50 and deletion through the original transaction. Original usage
  and parent runtime-card projection remain the authority; ChildDisplay's
  actual model execution, interrupt and task cancellation remain Python.
* Native settings data functions operate on the actual original
  `models.sqlite`, `usage.sqlite` and conversation/knowledge/reference store.
  Model/connection schema validation, profile resolution and actual provider
  credentials remain original; Rust handles scoped read/validated write and
  catalog dependency/test-record mutation. Usage keeps original RLock,
  transaction, Decimal pricing, rate conversion and admission policy; Rust
  handles request/context insertion, final/unknown/rejected records and
  versioned group budget storage. Knowledge paths and filesystem permission
  enforcement stay in original Files and SDK; only existing grant/list/
  revoke/access data is native. Defaults read/write preserves original
  validation/merging. Existing Shell bounded read-only list_metadata is
  identical and does not read other journal tables.
* The selected native execution coordinator actually owns the original
  service's in-memory runner/task registry and stopping ledger, per-turn pass
  admission and graph outcome/terminal receipt, callback retirement and next
  scheduling decision. It uses exact non-reused generation, current asyncio
  Task identity and original committed turn ID/workspace/conversation receipt.
  Original async graph/provider/execution/permissions and Host effects stay
  behind the original adapter. Original accepted-business completion inbox
  and continuation decisions migrate under the same transaction. See
  `EXECUTION_MIGRATION.md` for precise boundary and remaining layers.
  The within-graph native accumulator preserves original streamed values,
  todo equality, ordered interruption identities and the one graph receipt
  disposition. Native review mapping and receipt projection invoke original
  operation/schema and approval authority; model callback state and
  process/thinking card projection use original provider interpretation and
  store event delivery. Original prior-call identity lookup has a native
  equivalent; the original authorized tool dispatch and replay observation
  adapters remain unchanged.
* Rust neither issues a tool call nor replays/executes an approval. A returned
  decision is durable data interpreted only by the existing execution bridge;
  original service checks remain authoritative.
* Native opt-in is deliberately fixture-only
  (`TALYX_AGENT_NATIVE_STORE=1`, `TALYX_NATIVE_DISPOSABLE_AGENT=yes`). A flag outside
  the disposable fixture or a missing extension fails closed before opening DB,
  and errors never retry the mutation via Python. With flag unset/default off,
  original production path executes unchanged. Deploying the native extension
  into the regular Worker/installer and migrating its remaining domain/service
  logic are separate gates; this is not a release toggle.

## Build and qualify (Linux disposable fixture)

From repo root, with the original Host/Agent development Python environment
and a Rust toolchain capable of building the locked PyO3 dependency:

```sh
export CARGO_TARGET_DIR="$PWD/target-agent-store"
PYO3_PYTHON="$(command -v python)" cargo build --manifest-path crates/talyx_agent_store_native/Cargo.toml --locked
mkdir -p "$CARGO_TARGET_DIR/python"
cp "$CARGO_TARGET_DIR/debug/libtalyx_agent_store_native.so" "$CARGO_TARGET_DIR/python/talyx_agent_store_native.so"
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_store_native/tests/differential.py "$CARGO_TARGET_DIR/python"
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_store_native/tests/bot_differential.py "$CARGO_TARGET_DIR/python"
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_store_native/tests/child_differential.py "$CARGO_TARGET_DIR/python"
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_store_native/tests/settings_differential.py "$CARGO_TARGET_DIR/python"
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_store_native/tests/execution_differential.py "$CARGO_TARGET_DIR/python"
TALYX_NATIVE_DISPOSABLE_AGENT=yes PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_store_native/tests/graph_differential.py "$CARGO_TARGET_DIR/python"
```

The oracle drives isolated original and native databases with deterministic
clocks/IDs: exact returned values + refusal metadata, committed event order,
raw SQLite rows (including JSON ordering), cross-workspace refusal, stale/
consumed/expired approval, terminal-step handling, caller receipt/idempotency,
attachment material, whole-turn pagination, rollback and opposite-mode
restart recovery. No execution of any tool/provider in this fixture. The Bot oracle uses actual
original Bot methods + BotWorker.tick without ever starting/dispatching a
worker. It compares original/native explicit scoped records and exact SQLite
rows, calendar DST/pause/catch-up, round limits, group message unread, synthetic
bounded event coalescing and skipped wakes. No queued row is assigned a turn.
The ChildRuns oracle uses synthetic inactive records and actual original
ChildRuns methods, proving identical sorted SQLite journals, exact parent and
workspace refusal, detail cursor/step/business state, rollback and cleanup;
original stop state only, no child middleware or provider executes.
The settings oracle drives model and usage records, original scope/version/
site/identity refusals, Decimal pricing and budget admission, synthetic
knowledge grants, reference lookup, original metadata projection under
SQLite read-only authorizer, and exact raw DB rows; no real credentials,
provider requests, external rate fetch or user files. The execution oracle
drives the actual original AgentService async task loop and real original
durable records using only inert scripted graph receipts; checks exact
approval/queue/supplement/business/error/stop lifecycle and current-task,
generation, commit receipt identity. The official worker example
`../talyx_agent_native/tests/live_execution_coordinator.py` uses the actual
original DeepAgents graph with a local scripted model adapter in a temporary
copied Worker (never a real provider/key/tool/network). The graph oracle
exercises exact synthetic streamed values/todos/interruption IDs, original
Review and ReviewedCalls mappings with actual durable approvals, model
callback records and exact replay receipts; missing receipts hit a rejecting
stub rather than dispatch. The actual official-graph fixture additionally
interrupts an original read-only synthetic write proposal, refuses foreign
and stale approval decisions, denies the exact proposal, verifies the
original denial receipt returns to the model, and checks the proposed
fixture file is absent.

The existing native UI actual Host fixture can use the extension through the
official worker in its temporary module root; the exact extension import and
worker PID are checked by the fixture audit hook:

```sh
TALYX_NATIVE_DISPOSABLE_AGENT=yes TALYX_AGENT_NATIVE_STORE=1 \
TALYX_AGENT_NATIVE_STORE_EXTENSION="$CARGO_TARGET_DIR/python/talyx_agent_store_native.so" \
PYTHONPATH="$PWD:$PWD/sdk" \
python crates/talyx_agent_native/tests/live_original_agent.py /absolute/path/to/fixture_driver /tmp/agent-native-final-proof.json
```

Build `fixture_driver` and `settings_driver` in the native UI crate first.
The original authenticated Host, original SDK worker, native Rust chat/settings
state machines, and original private routes are exercised with all external
network denied by the worker fixture audit. No provider credentials, actual
tools or real user data are used.

Actual migration status includes the conversation execution coordinator and
original accepted-business continuation boundary, plus conversation, Bot
durable-record/scheduling, child journal, and settings/catalog/accounting/
knowledge data domains. Remaining Python
execution, provider engines and original Host/SDK are intentionally retained and
no performance improvement or whole Agent rewrite is claimed. macOS and
Windows packaging/runtime qualification remains to be done.

Child execution ownership: selected native ChildExecution replaces only the original
ChildDisplay/ChildRuns active-task and stop membership ledgers with exact scoped
parent and task generation/terminal receipt checks. Original asyncio cancellation,
DeepAgents handler, CHILD context, provider lease and approval remain original.
Run `tests/child_execution_differential.py <extension-directory>` with the same
disposable guard: original/native middleware completion, Command, interrupt/resume,
error, explicit scoped stop, parent cancellation and raw SQLite/event equivalence
using inert local handlers. This is not live child/provider/tool qualification.

Bot wake receipt ownership: native scoped pending/busy reads and exact
transaction-bound admitted turn link, skipped/failed/terminal receipt and
terminal answer projection. Original BotWorker authorization, budgets, pause,
async dispatch, approval notice and group decisions stay authoritative.
`tests/bot_receipts_differential.py <extension-directory>` uses inert turn/notice
adapters, checks all original terminal outcomes, NO_REPLY, stale/foreign scope,
rollback, and no write outside the original transaction. No actual Bot
scheduler, model, tool, provider or notification starts.

History native boundary: original permission-checked message boundary and
ordered card snapshot, dirty checkpoint/interrupt/unanswered-call check,
surviving trim-index clamp, graph branch record and fork answer/reference/child
data copy. The actual original LangGraph AsyncSqliteSaver remains the sole
checkpoint serializer/copy transport. Original file/undo/schedule authority
unchanged. `tests/history_differential.py <extension-directory>` uses real
disposable AsyncSqliteSaver, inert messages, scoped dirty rewind/fork/rewrite
without undo, no model/provider/tools/real data.

Bot runtime native ownership: selected BotRuntime owns the original exact
workspace runner/signal pair, subscription/signature, consolidator, backoff,
coalesce timers and listener handles. Original asyncio/Host owns creation and
cancellation, workspace authorization, event stream and schedule/approval/
provider/notification effects. No extra timer/dispatch or second runtime.
Run `tests/bot_runtime_differential.py <extension-directory>` with the original
disposable guard to exercise actual BotWorker start/run/listener reconnect,
workspace close/reopen and exact old task/subscription/timer retirement using
inert local streams and refusing turn/notice fixtures. No provider, tool or
network action runs.

Original provider runtime native boundary: selected native model admission
checks original tool test/configured support and provider search mode, clamps
the original thinking budget, and owns model/connection-bound non-reused
lease/guard-pass receipts. Original Python configured binding, credential
lookup, network-route guard, actual SDK transport, usage callbacks and
AsyncExitStack remain authority, with no key bytes passed native, no new tool
capability/retry. `tests/provider_runtime_differential.py <extension-directory>`
exercises actual original ProviderRuntime and original usage callback/ledger
using only an inert local SDK adapter; original refusal, unknown transport
error, cancellation, concurrent local guards, close and exact usage rows.
No real provider/network/credential/tool is used.

Checkpoint copy native boundary: selected native copy plan owns original
source/destination namespace, ordered ancestry, child namespace discovery,
ordered checkpoint and grouped pending-write receipt transitions. Original
History/Workspace permission and LangGraph AsyncSqliteSaver remain the sole
authorization, codec, async read/write and rollback authorities; no second
saver or fallback writer. Run tests/checkpoint_copy_differential.py with a
disposable extension directory and real temporary AsyncSqliteSaver. It
checks source/destination raw rows, child ancestry, exact original pending
writes, foreign receipts and failure/cancellation cleanup using only inert
synthetic checkpoint contents.

## Module-specific build and original Worker integration

Use the same CPython executable as the original Host Worker and pre-cached
Cargo dependencies. Build into an otherwise new staging directory; never
build in a running Worker or user data directory.

```sh
python crates/talyx_agent_store_native/build_bundle.py \
  --target-dir /path/to/isolated-agent-target \
  --output /path/to/staged-agent-store
```

Build is locked/offline, single-lane, remaps local build paths, checks the
ordered Rust source digest and verifies the CPython ABI and every native
domain export by isolated import. The output is a platform/CPython-specific
extension and manifest, not a universal binary, full installer or signature.
A trusted packaging step can stage this artifact at the original module's
relative path `modules/agent/native/store`; it must never replace user
storage. Do not redistribute unverified third-party binaries.

The original Agent Worker owns one selected module object shared by
ConversationStore, ProviderCatalog, UsageLedger, BotRuntime, execution and
other migrated domains. Default remains original Python even if the bundle
is staged. Disposable native qualification requires all three explicit
flags: `TALYX_AGENT_NATIVE_STORE=1`, `TALYX_AGENT_NATIVE_BUNDLE=1`,
`TALYX_NATIVE_DISPOSABLE_AGENT=yes`. Selected bundle verification failure
refuses before opening local native stores; no partial activation, arbitrary
extension path or silent fallback. Existing direct extension fixtures use
the original isolated guard, not the bundle path.

Actual original Host/Worker qualification stages the artifact only inside
a temporary copied official module. With the original flags as above plus
`TALYX_AGENT_NATIVE_BUNDLE_FIXTURE=/path/to/staged-agent-store` in the test
launcher, run `crates/talyx_agent_native/tests/live_original_agent.py` and
`crates/talyx_agent_native/tests/live_execution_coordinator.py` (see each
fixture arguments). Run the same tests with `TALYX_AGENT_NATIVE_STORE=0`
and staged artifact still present for a default comparison.
`tests/bundle_loader.py /path/to/staged-agent-store` checks actual module-
local same-owner selection and invalid bundle/guard refusals in temp roots.
No external provider, key, tool action or network access is part of these tests.

The independent native egui UI remains the existing pinned shared crate
(`talyx-agent-native` at 029d00df); Shell owns actual window/picker/transport
and product installer. No duplicate runtime installer or Host bridge here.

ABI 2 adds local memory journal/search and Bot experience persistence codecs.
The original MemoryService owns caller scope, memory-enabled and input guards,
original UUID/time and sole SQLite transaction. Selected Rust owns the
original memory row and FTS5 updates/quoted lookup, paged listing, edit
revision, undo/redo images, frequent-memory selection using the original
token estimator, and bot-local deletion. No memory text can modify permission
or budgets. Original Bot ExperienceStore owns writable-folder checks in its
caller, actual files, original locks and atomic writes. Selected Rust owns
Markdown table/bullet/legacy metadata parsing, rendering and authoritative
metadata merge, cache validation/counters and rolling backup ordering.
Promotion/consolidation, original model/approval/dispatch and filesystem
authority are unchanged. No model/tool invocation in the local data tests.
Run tests/memory_experience_differential.py with the ABI 2 extension directory
for original/native SQLite+FTS rows and actual temporary Markdown/metadata
bytes, invalid scope and stale revision, cache/manual-edit and backup
retention. Artifact ABI 1 cannot satisfy ABI 2; build a new verified bundle.

ABI 3 adds local attachment upload/immutable journal state, content-addressed
file/change records and the Agent-specific archive data projections. The
original authenticated conversation, file-name/MIME/UTF-8/base64 bounds,
physical upload/scan/replay/delete and Developer history path remain
authoritative. Selected Rust owns attachment scope/offset/receipt rows,
existing immutable sent-card refusal, content dedup/index, changed-path
diff, card coalescing and existing replay-row selection/committed marks.
The permission-sensitive `Changes.created` query remains original.
Config archive SDK still owns safe backup/copy/path validation, transaction
and original secret/budget/remap/cleanup mechanisms. Native data receives
only the original already-open archive DB and fixed metadata operations:
count/split estimate, pruned skeleton/transient metadata, stale local model
test IDs and import pause/cursor/wake reset. Original recurrence callback
and knowledge-folder grant/remap remain. No native filesystem resolver,
actual tool/provider/action, or external execution is added.

ABI 4 moves deterministic Bot local lesson upsert/eligibility, standing record
updates and snapshot-guarded consolidation application into the same selected
native module. Original mode and user approval decide any promotion, the
original scope/lock/atomic file writer and original model response/SDK remain
authoritative. Native never creates a model request or initiates a promotion.
Validated event routine metadata/version and resume reset use native data
receipts after original source/schema/permission checks; the original
scheduler/Host subscription/dispatch still owns effects. Observed reference
candidate projection, original safe-source binding and reference rows,
compaction queue/consume and memory-card receipts are native local data.
No network fetch, tool/model action, approval bypass, new scheduling
capability or generic capability dispatch is added.
