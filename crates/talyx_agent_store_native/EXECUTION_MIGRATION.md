# Remaining native Agent execution boundary

This is the remaining execution migration design and the first implemented
coordinator boundary, not a performance claim or a complete replacement of
the Python engine. The native durable records retain original identity,
approval state, queued-wake, request usage, child record and event semantics
under the original transaction owner.

## Implemented coordinator boundary

With the explicit disposable native flag, the original `AgentService` uses
`ExecutionCoordinator` as its sole runner registry (no parallel Python runner
map or stopping set). The original asyncio activity creates the actual task;
Rust reserves the non-reused conversation generation, adopts the exact task,
validates current-task/turn/workspace owner and gives the graph pass its own
receipt token. An original Reviews result remains the authority for a
waiting-approval resume. The native coordinator accepts one graph result,
prepares an exact pause/terminal/error/cancel disposition and acknowledges
the original store's committed turn receipt (same owner, ID and state).
A stale, foreign, duplicate or premature task/receipt cannot retire another
runner. Cancellation versus interruption follows the selected original stop
ledger, and original post-completion observation failures do not replace a
committed terminal state. Ambiguous unacknowledged durable outcomes are not
retried via Python. Original done-callback failure classification remains
visible as unknown execution/effects.

Native `GraphAttempt` owns the original engine's resume/continuation rebuild
state, with rebuild permitted only on the original ModelSelectionChanged
exception. Native `GraphStream` now consumes original values chunks,
deduplicates the original interrupt IDs in insertion order, selects original
todo updates and final result, and validates the single stop/interrupt/drain/
business branch. The original stream, graph checkpoint and snapshot remain
the authority; callbacks execute only in the original adapter. Native
`review_sync`, `review_decisions` and `reviewed_receipt` preserve exact
original durable approval IDs, consumed/denied/expired/interrupted message
projection and workspace checks, invoking the original operation/schema and
proposal/approval authority. They do not decide which actions require
approval or grant a permission. Native `ModelProjection` owns model callback
run records, text/reasoning accumulation, original emission timestamps and
process/thinking/complete payload construction; original provider message
interpretation and authenticated runtime-card/usage attribution remain the
adapter. Native prior-call selection only finds the exact original durable
receipt; the original ToolExecutor decides replay/unknown/error or its
unchanged authorized dispatch fallback. Original accepted-business completion pending, idempotent terminal receipt
insert, waiting->queued continuation, scoped interrupted/child inbox query
and stable consumed IDs are native data operations under the original store
transaction; Python still observes/polls/cancels original tasks and constructs
the original HumanMessage frames. No native capability dispatch.

The selected original Python default path is preserved. The native worker
path uses the original SDK/asyncio task owner; the official worker fixture
injects only an entirely local scripted model *in a temporary copied module*
with no provider transport/credentials. Its real original read_only graph
interrupt is exercised with a synthetic write proposal explicitly denied
through original authority after foreign/stale decisions are refused;
the proposed file remains absent and no tool dispatch occurs. The separate scheduler oracle uses
an inert synthetic graph receipt adapter, not fabricated production results.


## Native coordinator, original capability authority

Continue by moving the still-Python graph stage coordination state and
checkpoint/interrupt adapter, not provider SDK transport or the Host security
boundary. Represent a session as explicit
conversation, workspace, turn and graph generation with one outstanding
logical model request, checkpoint, tool proposal, usage receipt, or interrupt
identified by exact original durable IDs. Keep the original Host and Agent
authorization/approval logic authoritative. Native state cannot manufacture a
tool authorization, grant new permissions, choose an arbitrary credential or
dispatch a capability. Provider SDK/DeepAgents/LangGraph are the initial
compatibility adapters. They must receive only the same original inputs and
return structured outcome receipts under their original scope. No second
checkpoint or event writer, no speculative success, no automatic retry when a
transport result is ambiguous.

The ordinary chat runner/pass lifecycle and accepted-business completion
domain now have a genuine selected native coordinator. The within-graph streamed values/todo/result/interrupt control, original review
mapping/receipt projection, model callback projection and known prior receipt
selection are now selected native domains too. ChildExecution now owns the
original ChildDisplay active asyncio task identity and generation, scoped stop
membership and complete/interrupted/cancelled receipts. The original handler,
CHILD context, provider lease, parent graph/approval authority, and single
transactional ChildRuns.save remain unchanged. Original errors propagate, no
ambiguous receipt is replayed and an old task cannot retire a newer generation.
The direct oracle exercises the original middleware with inert local handlers;
the actual original Host/SDK graph fixture is a separate regression, not a live
child/provider qualification. Native Bot wake receipt bookkeeping now owns the
original scoped pending/busy reads, admitted durable turn link, terminal result
projection and exact transaction-bound wake receipt; the original async worker
loops, admission/budget/pause/approval, events, notifications and group authority
remain Python. Native BotRuntime now also owns the original workspace task and
signal pair, scoped subscription/signature, consolidator, retry/coalesce
resources and three original listener handles. Exact current-task/timer identity
prevents a stale resource from retiring a replacement. Python still creates,
cancels and awaits original asyncio tasks, Host subscriptions and timers;
original workspace authorization and event/approval/dispatch semantics are
unchanged. The actual original start/run/reconnect/close/reopen differential
uses inert local streams and a refusing turn/notice adapter only.
History now selects the original scoped boundary, ordered card snapshots,
dirty checkpoint/interrupt refusal, trim clamp, branch insert and fork
reference/child-detail copies in native data code. The actual original
LangGraph AsyncSqliteSaver remains the sole graph/checkpoint serialization
and async ancestry authority; file and undo operations, original user and
scheduler authority are unchanged. Provider model admission, original read-test/tool/native-search checks and
reasoning budget clamp now use native data decisions. ProviderLeases owns each
original configured per-use lease and exact guard pass receipt, same model and
connection, non-reused lease/pass IDs, cancellation/unknown/failure/completion
and retired lease refusal. The original credential lookup never passes key
material to native. Original RouteCallback, network-route guard, official
SDK clients, usage callbacks and AsyncExitStack remain the sole live
transport/authorization/cleanup authority; no new capability or retry.
Actual original ProviderRuntime uses an inert local SDK adapter and genuine
catalog/usage ledger for qualification, no provider/network/credential.
Continue the checkpoint/graph serializer and provider SDK transport boundary with the same
durable/Host lifecycle. For every domain boundary, preserve cancellation,
current generation, original usage attribution, original authorization
scope, one-time consumptions, pause/expiry/restart and explicit failure
receipts. Keep both native and original paths available in disposable
qualification, one selected owner per run, no dual execution/writes or
silent fallback. Original provider compatibility remains until separately
migrated and verified per provider; do not change transport credentials,
provider endpoints or defaults merely to lower the line count.

## Qualification
Use scripted synthetic provider messages, synthetic checkpoint/interrupt
receipts and a mock capability authority which records accepted/refused
sentinels but performs no external action. Verify exact original output
cards, event order, terminal records, usage IDs, approval scope/version,
state recovery, checkpoint ownership, cancellation and ambiguous receipts.
Start no actual provider, tools, external service, live market action or
user-owned data in migration tests. Any future real provider qualification
requires separate explicit scope and credentials through the original
authority; do not put secret bytes in native requests/logs/save artifacts.
Actual Shell mounting and original worker process integration follows the
module's existing independent public protocol. Market remains untouched.
No performance microbenchmarks are a gate for these functional slices.

Checkpoint copy traversal now has one selected Rust owner for source/destination
identity, ancestry ordering, nested child discovery and exact sequential
checkpoint/write receipts. Original authorized History/Workspace callers keep
head/conflict checks and rollback. Original LangGraph saver still serializes
and stores all data with the original async transport and transactions.
Remaining original dependencies include the actual LangGraph saver codec and
database transport, graph engine/middleware, official provider SDK clients,
and original ToolExecutor/Host capability authority. This is not an all-Rust
execution engine or a replacement for the provider SDKs.

## Product boundary and remaining work
The explicit module-local artifact path is a single CPython extension,
verified source and binary digest plus complete native export manifest. All
local selected native domains share the same original Worker-loaded module;
the original Python default and disposable guard remain. This is a
reproducible module build/staging and a verified original Worker integration,
not a production installer or a universally enabled Rust backend.
Remaining internal work: finish Shell-owned real OS picker/presentation
integration, original module/Host start/stop and packaging across supported
desktop OSes, and qualify native selection for non-disposable usage only with
full product acceptance. Remaining external/interop authority: the actual
DeepAgents/LangGraph graph engine, checkpoint codec/async SQLite saver,
provider SDK/network callbacks, asyncio dispatch and original
ToolExecutor/Host authorization/capability interfaces. Their replacement
requires a deliberate compatibility migration, not a speculative second
executor or a removal of original approval checks. UI/native local domain
migration and integration qualification precede any unified optimization.

Local memory and experience persistence are now part of the same selected
ABI 2 native domain. Original MemoryService checks owner and memory enable
before native data operations and retains transaction; original FTS5 index
and exact sorted JSON/history changes remain, including revision and undo/
redo conflict. Original Bot experience permission, locks, atomic writes,
provider/promotion/consolidation/approval remain authority. Native local
parser/render/metadata merge and summary/cache/backup ordering do not initiate
a model, tool, promotion or an external action. No expansion of capabilities.
Remaining separate substantive internal domains: attachment/file/change
journal and configuration import/export under original common SDK migration
contracts, then external graph/runtime/SDK/Host adapters and cross-platform
production acceptance.

ABI 3 adds local attachment rows/offset/provisional and immutable receipts,
content-addressed change journal, scan metadata/diff/card aggregation and
original effect receipt rows. All actual filesystem access, original
workspace/path/approval policy, Developer history and restore execution
remain original. Agent-owned archive metadata, prune/skeleton and imported
routine pause/receipt data use the same selected native core, with original
SDK safe path/SQLite copy/transaction, secret/budget, schedule and knowledge
remap authority unchanged. No new capability, autostart, external action,
parallel directory scan or performance optimization.

ABI 4 local workflow data: deterministic Bot lesson mutation/eligibility,
standing state and snapshot consolidation application; original mode,
permission, explicit approval and rollback, provider call, scheduler and
folder/lock/atomic write remain authority. Native event routine fields and
resume receipt retain original validated source schema and subscription
version, no autonomous dispatch. Scoped observed panel/source references
use original safe-source gate and URL quoting; native compaction and memory
card journal retain original conversation scope and actual model compaction.
Config budget/secret/path cleanup remains original SDK/host authority, as
do external graph/provider/search/checkpoint codecs and actual filesystem/
tool effects. No duplicate generalized executor or unsupported provider claim.
