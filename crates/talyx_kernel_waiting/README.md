# Native Kernel waiting-provider ledger (Stage 67)

Explicit existing disposable Linux fixture only. Exact hash, sealed memfd
and loaded ABI symbol inode verification; distinct native ledger per
original Host Router. One exact library image per process, synchronous owner-thread/GIL retained ABI, no remote
listener or per-call subprocess. Trusted in-process native code, **not
process isolation**, not a portable distribution or full Kernel replacement.

Rust owns ordered active ticket membership, global 1,000 admission,
provider/origin/request-kind cancellation selection and exact monotonic
deadline eligibility. Only opaque ephemeral numeric facts cross the fixed
synchronous ABI. Python retains real endpoints, caller stamping, auth,
resolve, body/callbacks, provider/current generation and delivery.
Original event-loop timer schedules expiry; Rust checks exact still-live
ticket and due time. No background timer actor.

Retained callback inventory independently validates exact returned
membership/order/completeness and post-operation snapshot. Mismatch or
unavailability poisons queue, unsent callbacks failed once where delivery
is possible; no fallback, stale dispatch or replay. Reentrant queue change
during a callback fails closed instead of reproducing original list's
unsafe detached/reentrant behavior. Normal nonreentrant order, original
30s timeout/errors and default remain untouched. No Market/Chart/provider
or real profile changes. Tests: cargo test/build --locked --release;
tests/live_waiting.py covers actual original Host/window/SDK acceptance.

## Stage 68: native in-flight call ledger

Separately opt in with `NativeWorkerFixture(..., inflight=True)` and the
same exact sealed queue library. Waiting-only opt-in is unchanged.
Rust owns ordered active admission (4,096 selected cap), reply removal
on the exact provider ticket, cancel selection without removal, and
endpoint retirement with provider-before-origin role. Original Python
Host retains exact call objects and CallLog callbacks, validates the
native ordered results and post-state, and owns original auth/stamping,
body, provider/endpoint, record, dispatch and terminal delivery.
The private Python origin/provider/correlation mapping retains at most
65,536 distinct admitted Host correlation IDs for this disposable
lifetime; none are reused or evicted. Exhaustion or attempted reuse
rejects before dispatch. This is intentionally stricter than the old
unbounded original in-flight map.

Already admitted calls drained on native failure are **unknown /
may_have_occurred**, never retried or asserted unstarted. The current
failed admission, before any send, is **not_started / none**.
No additional cancel is emitted on corruption; actual running SDK
operations may finish, and late replies are not reassigned. Explicit
original cancel keeps the call until the provider answers. Original
endpoint disconnection semantics and one terminal on_end are retained
with selected once-only guard and no late duplicate response. On terminal
delivery/callback exception do not retry an ambiguous delivery, still
settle the original callback once when possible. No changes to
subscriptions, production default, Market/providers or Chart. No
process-isolation or cross-platform claim.

Run tests/live_calls.py with TALYX_KERNEL_WAITING_LIBRARY and the existing
original isolated worker/Host test environment. Actual authenticated
window scopes, real SDK deferred and ordinary cancellation, duplicate
SDK wire result, foreign/stale reply, actual worker SIGKILL/restart,
origin disconnect, and malformed native result after real synthetic
effect are exercised without real profiles or providers.

## Stage 69: active native stream subscriptions

Separate explicit `NativeWorkerFixture(..., streams=True)` with the same
sealed library; prior waiting-only/in-flight options remain independent.
Only active streams, not event publication/subscriptions, move to native
ownership. Fixed owner-thread opaque ticket/provider/origin/sub-ID ABI,
4,096 active stream cap and 65,536 non-evicting admitted host correlation
IDs per disposable lifetime. Simultaneous duplicate stream origin+sub
is refused before dispatch; distinct authenticated origins with the same
client sub-ID are independent. A retired host correlation ID cannot
be reused. These are intentionally stricter selected bounds than the
original unbounded map.

Rust admits before original SDK subscribe, selects exact current provider
for item/end, retains on item, retires on end, selects origin unsubscribe
and endpoint closure (provider first), and removes exact authorized
internal shutdown entry. Original Python retains actual endpoint, auth,
body/cursor, original callback, error and delivery. Repeated valid
items/cursors are forwarded untouched; only stale/foreign identities and
duplicate terminals are refused, no content-based dedup. Original Python
event set and publication remain untouched.

Native response/order/post-state mismatch poisons only active stream
ledger, ends admitted sent streams with unavailable/unknown and
may_have_occurred, refuses fresh pre-send stream as not_started/none.
Failure before the origin's acknowledgement returns one error, not a
fake successful subscription; after acknowledgement one terminal end.
Exact original owned provider unsubscribe is sent once on explicit
unsubscribe/origin disconnect or failure cleanup only after verifying
the original live current endpoint; no stale provider, re-subscribe,
retry, or generalized cancellation. Provider closure terminal remains
original error. No process isolation or platform qualification. Tests
use only original disposable Host/SDK and two authenticated windows,
synthetic cursors and effects, real task cancel markers and SDK duplicate
terminal stdout, true restart and unchanged event path.

## Stage 70: native passive event registry

Separate explicit `NativeWorkerFixture(..., events=True)`, same verified
sealed owner-thread library. Rust owns passive event admission, exact
opaque origin/subscription/capability membership, publication selection,
unsubscribe/disconnect and exact internal prefix-selected retirement.
Bounded 4,096 active events and 65,536 non-evicting admitted Host IDs,
duplicate active event origin+sub refused before dispatch. Independent
from waiting/call/active stream handles. Original Python caller owner
check and authorization **precede** native selection; no body, names,
tokens, caller payload or actual endpoint pointers cross native ABI.
Publication never retained, replayed or deduplicated. Original Python
event-set mirror is independently checked for complete exact membership
and original snapshot iteration order remains delivery policy, never a
membership fallback. Per-subscriber repeated valid publications remain
untouched. Reentrant retirement skips an already retired subscriber;
source provider restart preserves passive subscriber memberships as before.

Exact native removal updates both original subscription mirror and event
set; selected internal prefix retirement removes stale index entries and
empty groups rather than leaving dangling IDs. Original default event
behavior unchanged. Failure poisons only the admitted passive event
ledger with one unavailable terminal, fresh failed admission is
not_started/none; no payload delivery on malformed selection, no provider
sub/unsub/replay/retry. Calls and active streams remain independent.
In-process executable code, not process isolation or portable production
qualification. Real original Host/SDK/window tests prove original owner
publication, foreign module and window spoof rejection, exact set order,
separate capabilities, unsub/disconnect/restart persistence, internal
prefix retirement, native publication corruption event-only and actual
other stream/two-hop call continue. No actual user profiles, Market,
provider/Chart or platform changes.

## Stage 71: authenticated module IPC framing

Separate explicit `NativeWorkerFixture(..., framing=True)` with the same
verified sealed owner-thread library. Original Supervisor reads the
one-time hello using its original Python path, consumes token, checks
original native launch receipt/actual PID/current generation, then creates
one private native decoder for that exact existing asyncio reader/writer.
Never duplicates a file descriptor or opens a second reader/writer.
Post-hello StreamReader buffered bytes and later chunks use the same
original socket; no token/hello passed to native. No SDK source, default,
real profile, Market/provider or Chart change.

Rust owns incremental little-endian two-u32 framing, partial/coalesced
frame buffer, exact consume and encode. Original body cap 16 MiB and
original sender too_large error, selected 1 MiB envelope cap, 64 KiB
read chunks and bounded native logical pending (header + maxima + one
chunk) with bounded allocation requests. Existing asyncio StreamReader
socket buffering is unchanged; not a claim of total connection memory
bound. Original Python parses JSON envelope and owns auth/current endpoint,
body bytes stay opaque, native encoded header/head/body independently
checked before original writer.write. Original writer and flush/drain,
SDK read/write and backpressure scheduling retained; no new queue.
No payload, credential or body logs, only framing counts/lengths/reason.
Malformed envelope, native failure, oversize or truncated EOF closes
exact original connection and frees its decoder; original lifecycle
determines fresh authenticated worker, no replay/fallback. Clean EOF
uses original disconnect behavior. Finite fixture lifetime generation
guard, Linux in-process native library, no process isolation or portable
production transport claim.

Run tests/live_framing.py with the existing isolated Host/worker and
TALYX_KERNEL_WAITING_LIBRARY environment. Actual SDK coalesced hello +
post-hello valid frame, fragmented/coalesced writes, calls/events/cursors,
real slow SDK read pause and original writer drain, genuine invalid/oversize/
truncated/clean EOF and original fresh worker. Matched two-hop 10,000-row
synthetic page workload holds all four earlier native ledgers constant;
only framing selection changes. Performance measurements are descriptive,
not SLA or speedup claims. Full Rust socket ownership must later prove
exclusive I/O and buffered-byte handoff; never duplicate a live Python
socket blindly. Original Host authority remains until separately verified.

Observed matched Linux fixture runs (A/B/B/A, 300 pages each, 10,000 rows
per page, same earlier four native ledgers):
- Original framing: 203.69 / 214.55 pages/s, page p50 4.705 / 4.594 ms,
  p99 8.923 / 6.000 ms, 70 / 67 ticks, lag p99 1.113 / 1.128 ms.
- Native framing: 151.78 / 147.40 pages/s, page p50 6.455 / 6.440 ms,
  p99 8.419 / 11.517 ms, 95 / 96 ticks, lag p99 2.548 / 2.590 ms.
The current correctness-first selected copy/check path is slower; no
native socket ownership, zero-copy or performance improvement claim.
The actual original slow-reader test observed 14,296,567 writer-buffered
bytes in both modes and all 24 * 1 MiB responses exact after original
drain. Actual injected corrupted native encoder output is rejected before
original write; admitted call outcome is unknown, marker absent, exact
old codec closed and fresh original authenticated generation admitted.
If the independently selected in-flight ledger has been poisoned by
that failure, its original fail-closed rule persists for this Host
lifetime (fresh connection is not a claim of restored call-ledger
availability). No implicit retry/fallback.

### Stage 72: selected exclusive native module socket ownership

Only the in-process disposable Linux fixture constructor can opt into
`native_socket=True` (mutually exclusive with Stage 71 framing). This
uses a separate raw IPv4 loopback listener within the same original Host.
Original one-time hello/token/module/PID/receipt checks now share one
authorization routine. Before admission Python alone performs the
original frame parser with exact socket reads, no read-ahead: a bounded
1 MiB envelope/16 MiB body, original hello timeout, and at most 128
accepted handlers. No post-hello bytes are read until admission.
Once admitted, a single Python socket detach transfers its existing fd
to an owning Rust TcpStream, including failure ownership. No dup,
`StreamReader`, Python recv/send or additional socket transport exists
for this selected connection after transfer. Actual socket read/write,
Stage 71 incremental frame boundaries, outbound encoding, and pending
FIFO now run in Rust; Python selector callbacks observe readiness only.
Original JSON envelope parsing, authorization, endpoint identity, caller,
payload meaning, callbacks and delivery remain Python. Bytes are opaque
to native. This is not a new public socket API or a production switch.

Native logical inbound pending is bounded as in Stage 71. Outbound
full retained frame bytes are bounded to 32 MiB and 4096 frames, including
a partially-sent front until freed. These are logical bounds (not exact
allocator RSS/kernel buffers or global Host memory). Transmit pump
allows at most 256 KiB per turn, original FIFO order preserved; selected
drain waits until queue empty (stricter than asyncio low watermark);
endpoint's original timeout and flush lock remain. No replay or fallback,
including overflow which closes the exact socket, removes original
endpoint and leaves already-admitted calls unknown. Normal lifecycle and
original authorization determine fresh generation; separate poisoned
native call ledger remains fail-closed for Host lifetime. On EOF, stop,
close, or fault native fd drops only after selector read/write registrations
are removed; waiter wakes to closed handle. Raw accept cancellation
and handler cleanup precede listener drop; selected stop_all uses the existing
finish-before-cancel ownership guard. No claim of in-process memory
isolation, non-Linux behavior, detached worker cleanup, or production
transport compatibility.

Run `tests/live_socket.py` and `tests/live_socket_receipt.py` with existing
verified isolated worker, sealed native library and catalog test binary.
Real original SDK sends hello + first event in one write; inspect kernel
pending bytes via FIONREAD, exact same socket inode and current child
receipt after detach. Exercise no-adoption wrong token/oversize/short
hello/actual wrong child PID/stale/malformed receipt/early cancellation,
real bidirectional calls/stream/event, fragments, invalid/oversize/truncated/
EOF with fresh SDK identity, exact slow reader and queue overflow,
original Host.close. Compare matched actual synthetic original 10,000-row
pages in A/B/C/C/B/A (Python framing, Stage 71, Stage 72, all four native
ledgers held constant). Measurements are fixture-local and descriptive;
no speed guarantee. Original SDK, Market/providers, Chart, main and
normal Host startup unchanged. No production qualification.

### Stage 73: shared authenticated endpoint generation registry

Explicit fixture-only `registry=True` requires the four native ledgers
and Stage72 raw native socket. It is off by default, with no user/CLI path.
One sealed Host-lifetime Rust Registry allocates bounded non-reused opaque
keys (1024 logical module slots, 4096 live endpoints, 65536 lifetime
allocations). Stable module slots represent the waiting provider across
restart; current actual authenticated module endpoints have independent
monotonic keys. Module endpoints register after original hello/receipt and
socket adoption, before exposing the original endpoint. The exact key is
bound once to the native socket and checked at the original frame boundary.
Original authenticated window bridge registers after original Origin/token
check; Host internal/platform objects are explicitly registered. Pending
module origin can call original allowed capabilities while starting; only
exact current ready module may be a provider. No module name, capability,
credential, PID, route or payload enters registry ABI.

The original Python object/slot mirror independently checks exact native
allocation, phase/ready owner and retirement. All four ledgers share the
same endpoint key instead of their prior independent per-ledger scans;
waiting also shares stable logical module slot. Exact known retired keys
remain usable for original terminal cleanup, never for new admissions.
Unknown/stale keys do not allocate a new endpoint. On close original
admission closes before the original terminal callback sequence; window
retirement occurs before original desktop/workspace close callbacks.
Old scope cannot become new provider, even on socket/fd reuse.
A malformed shared registry operation fails closed for new admissions;
previously admitted exact operations may complete or retire through their
existing validated ledger (no reassign/retry). Registry failure is shared,
but corruption in one independent ledger still does not poison others.
Original waiting/call/stream/event ordering and per-domain cleanup remain.
This is not atomic four-ledger retirement; individual domain transitions
and callbacks are still in original order, so next phase must prove
cross-domain callback reentrancy before combining. Python still owns
authenticated endpoint objects, permissions, body/callback dispatch,
routing resolution and original process policy. Linux in-process fixture
only, no production or platform portability claim.

`tests/live_registry.py` exercises actual original SDK and raw socket,
authenticated multiple windows, pending→ready exact slot/current key,
all four shared identities, true SDK kill/restart and stale frames,
wrong shared status/ready responses (new admission rejected, previous
admitted call completes once or queued call refused before dispatch),
and reuses existing call/stream/event fixtures in the shared mode with
their independent native ledger corruption tests.

### Stage 74: selected coordinated retirement across four native ledgers

Explicit fixture-only `coordinated=True` requires Stage73 shared registry,
all four native ledgers and Stage72 native socket. Original default and
all previous selected modes remain separate. The existing exact retired
generation (and optional stopped logical module slot) authorizes a
bounded native retirement plan over healthy domain handles. Native
prepare clones the bounded opaque ledger states and uses the existing
waiting/call/stream/event retire operations, without mutating originals.
Independent Python object/ticket/order/role snapshots verify the native
plan, including provider-before-origin precedence and stopped provider
waiting exclusions. A single native commit checks exact full original
states including monotonic high water, not just counts or visible tickets,
then moves precomputed states into the selected healthy handles; no
callbacks, await, or fallible allocation between checks and commit.
One-shot plan consumes at most one commit attempt and is freed.
Before any original external callback, all committed native post-state
and original Python object/role mirrors are verified and removed.
Existing original terminal callback helpers remain, delivery order is
waiting-origin removal, calls, passive-event retirement / streams in
original order, then stopped-module waiting callbacks. A temporary
exact stopped-slot admission fence closes reentrant same-slot queue
admission through that last callback.

Malformed per-domain preflight output excludes and quarantines only
that domain, healthy subset commits once; wrong/ambiguous commit ACK
quarantines all participating domains, already-sent outcomes unknown,
queued unsent not_started. Poison mirrors detach before any terminal
callback, no fallback or retry of an attempted native transaction.
A registry already poisoned (or failing its retirement) cannot establish
a native retired generation, so no transaction is attempted and the
previous explicit Stage73 *native* exact cleanup runs (counted as
uncoordinated, never a Python ledger fallback). Prior already-poisoned
domains are absent from healthy mask. Scope in-process owner thread;
not an interprocess database transaction or production guarantee.
Native retired generation membership is retained within the existing
65,536 lifetime allocation bound (slots and endpoint/window generations
share it; retire removes live capacity, not lifetime accounting).
Realistic churn and exact Host restart after bound exhaustion require
separate qualification before production; cap and nonreuse unchanged.

`tests/live_retirement.py` runs original authenticated SDK/windows/real
native sockets: true SDK SIGKILL with active calls/streams, actual
synchronous terminal callback reentrancy (stale send/reply/unsub/event,
peer endpoint close followed by actual socket close), stopped provider
queued call and same-slot reentrant refusal, corrupt preflight subset and
ambiguous after actual commit ACK, genuine selected registry and previous
call/stream/event tests including independent domain fault isolation.
Native tests include preflight nonmutation, exact provider role, subset
commit, one-shot refusal and full-state ABA-style high-water change
refusing without partial swap.

### Stage 75: one owning native Kernel runtime and genuine lifetime pressure

Explicit fixture-only `unified=True` requires Stage74 coordinated mode,
shared registry and all four selected ledgers with native socket.
One Rust KernelRuntime owns the five existing state values and at most
one prepared retirement plan. Original distinct selectors and earlier
independent modes remain. On this selected path there are no independent
native ledger allocations or arbitrary cross-handle combinations passed
from Python: five typed APIs use the same owning runtime handle. Native
prepare derives its own exact field addresses, retains the plan internally
and returns a process-monotonic non-reused plan number, not a plan pointer.
Commit/free require the same owner and outstanding exact number; cross
runtime plan number rejected even when local generation numbers coincide.
Original pre-state equality, per-domain poison, exact callback mirrors
and no-replay rules remain. Runtime drop frees an outstanding plan before
its owned states; borrowed Python adapters must all release before owner
free. Actual original Host socket lifecycle remains separate and is
closed before the sole runtime. A failed plan release quarantines the
affected participating state without retry; final owner still owns the
outstanding plan. Original auth, caller/permission and payload/dispatch
authority remain Python, Linux in-process fixture only.

Native inventory returns only (lifetime high water, logical slot count,
live endpoint count, retired count), independently checked against
original Python identity inventory. Actual `tests/live_runtime.py
--pressure` opens/closes genuine authenticated original local bridge
WebSockets in bounded 64 concurrent batches, no synthetic seed or cap
change. 65,528 genuine churned connections plus retained original
allocations reach exactly 65,536 last successful key; next normal
authorized bridge is closed 1013, prior admitted real SDK call still
settles once. Native/Python counts matched each batch. Original Host
teardown retires sockets/adapters, frees native owner; fresh independent
Host restores its own capacity and real SDK call. Observed fixture
168.48s, not a production throughput/latency or max-concurrency claim.
At one new connection/minute lifetime is about 45.5 days; 10/minute about
4.55 days; stable slots and module restarts also consume the bound.
No production qualification or automatic restart policy. No Market,
providers, Chart, user profile or non-Linux changes.

### Stage 76: selected atomic native waiting-to-active promotion

Explicit fixture-only `promotion=True` requires Stage75 unified runtime,
Stage74 coordinated retirement, shared registry and native socket. On
actual original provider-ready barrier, read-only native FIFO preview
uses the existing waiting provider selector on a clone. Unlike the
previous selected path, pending rows stay native-owned until their
individual original authorized action closure is promoted; reentrant
cancel/unsubscribe/endpoint close can retire a later exact row before its
turn. A per-slot ready-batch fence refuses unexpected reentrant pending
admission; direct authorized calls still use original current route.
Original permission, caller and route resolution, body/cursor, callback
and actual delivery stay Python.

Native one-owner promotion prepare checks first exact pending ticket in
logical provider slot, full opaque waiting record (kind/origin/request/
deadline), original current authenticated ready generation and active
origin. Existing native target call/stream add selector runs on a clone
and exact waiting removal on a clone. Admission commits both states;
FULL/DUPLICATE/EXPIRED commits waiting only and produces a not_started
terminal, never target delivery. One-shot full pre-state compare and
fresh registry/monotonic deadline check before any swap (including
target ticket high-water ABA). No fallible allocation or callback between
native state swaps. Independent Python exact tickets/status, object
mirrors and post snapshots verified, internally owned plan freed, both
mirrors installed/removed before any original body dispatch. If expiry
crosses after nonmutating prepare but before commit, release exact unused
plan then use original native expiry selector. Wrong/hidden preflight
plan number allows only exact unused owner-plan abandonment, not replay.
Malformed or ambiguous actual commit/release quarantines waiting and
implicated target ledger together before callbacks, unsent queued
not_started and prior admitted operations unknown; unrelated domains
remain independent. No automatic retry, fallback or optimistic dispatch.
No unbounded native admission or new permission checks. Existing 65,536
registry lifetime cap/nonreuse and Stage75 genuine pressure qualification
unchanged. Selected in-process Linux fixture; no production/Mac claim.

`tests/live_promotion.py`: genuine original mixed FIFO call/stream with
synchronous original delivery hook reentrant authenticated cancel/unsub,
duplicate sub refusal, true original stop/reload before ready and only
fresh SDK receives fresh request, real original 30-second monotonic
deadline crossing between prepare/commit, actual foreign generation
preflight, hidden plan ID and true commit with lost ACK, independently
healthy SDK stream after quarantined call domain. Actual full call
capacity (4,096 authorized parked original SDK calls) and full stream
capacity (4,092 authorized parked SDK streams plus 4 existing=4,096)
both refusals remove only exact queued ticket and never dispatch target;
ordinary unsubscribe/disconnect clears source and fresh real call/stream
works. Reuse prior actual original registry/call/stream/event fixtures
under promotion mode. Locked native tests prove FIFO, exact
generation/cancel/expiry, capacity/duplicate, full active version
comparison and one-shot/unused plan semantics.

### Stage 77: selected runtime-owned module sockets

Explicit disposable Linux fixture `owned_sockets=True` requires the existing
unified runtime and `promotion=True`. Default asyncio/SDK protocol and all
older explicit selections retain their existing paths. The exact raw loopback
hello reader and original one-time receipt, token and SDK PID authorization are
unchanged. In the new mode the accepted socket stays with the raw Python
holder until the original authenticated pending ModuleEndpoint is registered.
Only then does the owned fd detach once into the Rust runtime; no duplicate fd,
second reader, post-hello Python socket IO or exposed per-socket pointer.
The original pre-auth reader does not prefetch the next bytes.

The same existing Rust TcpStream/framing/FIFO object is now contained in the
runtime's map under that exact monotonic registered module key; the registry
allows a pending non-window, current logical-slot generation one adoption only,
even after its socket is removed. This adds one flag to the *live* registry row,
not another retired-generation table or wider identity ceiling. Send, receive,
peek, take, enqueue, pump and counts are typed owner+generation methods with
active registry membership; retired generations can only free their own object,
never mutate a replacement. The Python adapter independently matches the exact
object/key and original owner thread. Original selector readers/writers are
unregistered before removal/drop and callbacks wake only the old holder; the
Python owner refuses destruction while socket or ledger claims remain. The same
32 MiB/4,096-frame FIFO, 256 KiB pump limit, decoder bounds, opaque bytes,
original callback/authorization/dispatch logic, drain/error behavior and
no replay remain. This is not a native permission engine, transport encryption,
cross-process isolation, generic TCP API, or new production activation.

Actual `tests/live_socket.py --owned` exercises original authenticated workers,
same accepted socket inode, coalesced early bytes still in kernel, fragmented
opaque frames, exact request/cursor/result, slow-reads and bounded overflow,
each of five EOF/invalid/oversize conditions and fresh generation, normal and
cancelled original shutdown. `tests/live_socket_receipt.py --owned` measures
actual post-registration adoption, rather than raw holder creation, in the
original receipt, PID, stale/reload and cancellation gate suite.
`tests/live_promotion.py --owned` reuses the existing genuine promotion oracle
with the new socket owner. Rust direct tests cover foreign owner/key, one-shot
adopt, fd consumption on rejection, retirement preventing former I/O and exact
retired free. Matched benchmark is a synthetic original SDK two-hop workload,
not a production speed or latency claim.

Registry lifetime cap 65,536, existing bounded metadata retention and ABA
semantics remain unchanged. Long-running retired-metadata/RSS qualification
and potential fenced reclaim are distinct future work. Native atomic active
send/queue admission (distinguishing unsent admission from uncertain partial
delivery) is not yet included; actual socket enqueue remains original dispatch
after active ledger admission. Market/providers and Chart are unchanged.

### Stage 78: selected direct original window-to-module send barrier

Explicit fixture-only `direct_send=True` requires all earlier unified/promotion/
owned-socket gates. Only an original authenticated `WindowEndpoint` with the
original caller origin=user and a directly resolved current `ModuleEndpoint`
is selected. Original authorization and resolved exact module/endpoint must
agree; current session, process endpoint, registry and runtime socket ownership
are independently checked. There is no generic native route or alternative
authorization, no use for explicit Host-to-window calls, internal/platform,
AI/code/module CallLog origins, events, or waiting-to-active promotion. All
those and default/unselected behavior retain original paths.

The existing opaque call/stream ledger selector runs on a private candidate
and the same bounded Socket encoder prepares/reserves an actual FIFO frame.
One owner-thread Rust invocation publishes **both** the exact active ticket and
the already encoded frame tagged with kind/ticket/origin/provider/request.
Boxed ledger addresses stay stable for existing prior CAS plans. The runtime
does not pump or invoke callbacks. The tag lives only with actual queued bytes
and is retired when the complete frame leaves the FIFO. No new retained-key
table, capacity or lifetime increase. Socket preflight is logically unchanged
on refusal (allocation reservation may change capacity, not queue contents).
The old enqueue still poisons on overflow as before; this newly selected
atomic direct path refuses a full FIFO before admission and retains earlier
accepted bytes. A full ledger, duplicate stream and verified native prequeue
refusal similarly leave both states unchanged and fail only the new request
as not_started/none. The queue retains the same 32 MiB logical encoded bytes,
4,096 frames and 256 KiB per-pump budget.

Python builds exact original opaque envelope/body, verifies ordered native
ledger against independent original objects and the exact FIFO counters/tail
tag before/after, and checks exact ACK before installing the original mirror.
Only after this verification does the existing socket pump run, **not** a
second original deliver/enqueue. No await or user callback exists between
native commit and mirror verification. Actual cancellation, authoritative
reply/item/end and original lifecycle still own their prior terminal semantics.
A malformed, absent or contradictory acknowledgement after attempted native
commit is classified unknown conservatively, even if no marker occurred:
close that exact old socket/remove readiness before callbacks, retire the
implicated ledger once, no replay; already accepted/partially pumped work
is unknown on actual loss. The other domain on other/current sockets is not
silently poisoned, but real provider disconnect naturally ends its old scope.
No native change to original credentials, contracts, business bodies, dispatch
authority, broader CallLog paths or production activation.

`tests/live_send.py` exercises real original authenticated user windows and SDK
marker actions/streams, exact tags and active mirror before pump, duplicate,
wrong generation and unauthorized original caller rejection, original
cancellation/foreign response and explicit reload, actual retained original
module write CallLog and pending-provider promotion in the same selected Host,
actual queue/ledger commit
with forged before/after ACK, synthetic 56×1 MiB genuine paused SDK reader
and exact accepted FIFO/refused markers, actual SIGKILL with partially accepted
outbound prefix. Rust unit test uses genuine loopback socket and checks no
pre-pump bytes, exact FIFO content, pending provider, stale/replay/duplicate
and full queue with earlier bytes/active state retained. All fixture actions
are synthetic, isolated, not user data or market data. No claim full native
router, production performance, or platform qualification.

Next integration: waiting promotion still commits existing waiting+active
states before separate original delivery; safely combining all three states
requires exact waiting deadline, original pending FIFO, target generation and
actual queue reservation in one native owner transaction, independently
verified before pump. Do not enable that by routing existing promotion through
this direct-user branch or replaying an unknown accepted frame. Retired
metadata/RSS resource-lifetime qualification remains separate.

### Stage 79: selected waiting→active→actual FIFO promotion

Explicit disposable Linux `promotion_send=True` additionally requires Stage78
direct-send and the earlier unified/owned-socket fixture. Only a previously
originally authorized, pending user-window invocation with exact original
logical module, currently registered ready actual SDK endpoint, live original
window and same owned runtime socket is selected. Original module/AI/code
CallLog paths, explicit Host routing, events, platform and nonselected/default
behavior retain earlier pair promotion or original paths. Existing waiting FIFO
preview and selectors, target admission selector and deadline are reused.
No second active add, original deliver, or replay occurs for selected triple.

The optional plan holds one bounded actual encoded frame (not yet in the
socket queue) using Stage78 encoder and original opaque tag. It separately
captures exact outbound FIFO state and monotonic **generation-local mutation
version**: enqueue, each successful partial/complete pump write, poison
advance it; an old socket drop removes the generation itself, never reuses
the version on another generation. Version overflow refuses, never wraps.
This catches even enqueue+complete pump returning to byte/count/tail equality.
The existing waiting/target full-state CAS and fresh original deadline apply
to all three: exact still-current module/origin, exact waiting row, complete
old active ledger and exact FIFO version/snapshot are verified before the
one reserved, synchronous triple swap. The old pair ABI cannot consume a
triple plan. Active capacity/duplicate/expired statuses unchanged; selected
FIFO-full status removes waiting only and leaves prior accepted queue and
active ledger unchanged. Same logical FIFO limit 32 MiB and 4,096 frames;
one additional temporary prepared frame is bounded by the existing per-frame
head/body maximum and is freed on release/abort. No lifetime ID/cap increase
or new retained historical key table.

Python verifies exact independent original mirrors, queue tag/counters/version
and native result both before and after plan release, then installs original
mirror before the only pump. A genuine cancellation/reentry before commit
abandons exact unused plan, validates live mirrors and refuses only a still
pending stale candidate; actual deadline crossing uses original exact expiry.
Wrong/hidden prepare is known unsent, exact unused plan is aborted. If an
attempted commit, plan release or original mirror install is ambiguous, close
that exact old socket/readiness before any further pump; the affected current
caller is **unknown** even if its Python waiting row remains. The remaining
waiting rows are still unsent/not_started, prior admitted target rows unknown.
No current double terminal or replay. Original permitted cancel/reply/end,
worker retirement and actual callbacks retain ownership, and unrelated domains
remain usable except naturally retired old provider scopes.

`tests/live_promotion_send.py` uses original actual SDK/window and synthetic
isolated fixture only. Genuine mixed FIFO + reentrant exact later cancel/unsub,
current cancellation during real prepare, 30-second deadline, actual
reentrant direct stream ABA with identical FIFO count/tail and unchanged
waiting/active-call inventories, exact stop/restart, actual original nonwindow
module pending write/CallLog, wrong/hidden prepare, forged or true commit ACK,
release and original mirror-install refusal, actual paused starting reader
56×1 MiB waiting entries with actual waiting-only queue-full rejection and
successful prior FIFO markers/fresh stream. Optional targeted `--partial`
proves actual SDK SIGKILL after real partial pump of triple-promoted frames.
Rust unit tests use real loopback
socket to prove exact queue-version ABA and no pre-commit pumping, deadline
and actual full FIFO waiting-only refusal. Prior direct-send and all other
existing selected/default gates remain regression. No production enable, speed
claim, Market/provider or Chart implementation change, or Mac/Windows
qualification.

### Stage 80: selected recorded original module write, provisional unsent phase

Explicit disposable Linux `recorded_send=True` requires previous unified/
owned-socket, direct and waiting triple fixture. Only direct original resolved
**distinct, authenticated ready module→module write (not delete)** using the
original module caller and exact current original endpoints is selected.
Original AI/code/delete, unready/pending, platform and other routes, user
direct and waiting triple, and production/default behavior remain unchanged.

Reuse existing Calls selector with a provisional phase bit, not a separate
call ledger or duplicate admission. The existing verified ordered ticket
snapshot includes an additional exact phase snapshot in this selected mode.
One bounded private prepared frame and full active-state/version snapshot
belong to the same Runtime. The actual FIFO is untouched while the
provisional row exists. Native premature provider reply cannot remove it;
original cancel selection of an unqueued row instead aborts exact native row/
plan and ends not_started/none without any provider cancel frame. Exact
origin/provider retirement uses the earlier retirement selectors and original
callback flow, with unsent terminal classification and no fabricated cancel.
One synchronous recorded callback at a time (nested selected recorded
admission refuses before record). Existing logical capacity, generation and
correlation ceilings unchanged; a prepared frame bounded by existing head/body
limit is separate temporary allocation. Wrong generation, active or FIFO
capacity refuses before original record/queue. Unused exact plan aborts even
if original retirement removed active row first.

A provisional original active mirror allows unchanged original Host.record
to do actual CallLog.begin and attach the original on_end closure (selected
guard/receipt only for exact scoped call). The actual open record identity,
caller object and original scalar caller snapshot, capability, request identity,
route effects, summary and original callback attachment are
verified before selecting actual FIFO commit. Original CallLog begins in
memory; its original SQLite append remains **after terminal**, not a durable
before-send log. After original record returns, exact current authenticated
origin/target generations, active inventory/phase, original callback and
actual FIFO version/snapshot are checked. Native full active-state and FIFO
version CAS then atomically marks existing provisional row sent and appends
exact tagged bytes. ACK, exact plan release and independent mirrors/log are
verified before original socket pump; no second original deliver or replay.
Actual reentrant record cancel/retire or callback/association failure before
queue commit settles not_started with original log terminal once if genuinely
begun. The selected reconciliation only ends the actual matching original
open record if original callback was never attached or failed; never
creates a record or completes another caller. If already ended, no duplicate
terminal. A real accepted/partial or ambiguous attempted commit/ACK/release
closes exact old provider socket before callbacks and classifies unknown,
with original log terminal once and no retry. A poisoned/ambiguous private
plan may remain bounded until owner teardown; no later replay. Earlier
accepted operations fail per original native ledger policy. This is not a
new generic recorded bridge, network or module authorization, or complete
production-native CallLog storage.

`tests/live_recorded_send.py` exercises genuine original consumer SDK calling
echo write, provisional actual empty FIFO and forged premature result
rejection, exact original log callback before pump, original terminal SQLite
lookup once, original user direct and waiting triple unchanged in the same
selected Host. Actual callback failure/reentrant cancellation before/after
original begin and attach, real original origin/provider connection retirement,
wrong generation and missing/wrong callback association, actual version ABA
via independent original direct stream, malformed pre/post commit/release
acknowledgements, actual paused SDK fanout of 56 synthetic 1 MiB module writes
and known prequeue refusals with no log/marker, actual worker SIGKILL after
partially pumped accepted recorded writes with original unknown terminal
records once. Rust unit native real loopback phase/abort/reply/capacity/
version/retire evidence, prior original/selected and default gated tests.
No live user profile, Market/provider or Chart code, production activation,
Mac/Windows or performance claim.

### Selected waiting recorded write (Stage81)

A separate explicit fixture-only `recorded_waiting=True` requires the existing
recorded/direct/promotion/unified owned-socket stack. It selects a genuine
original authenticated ready distinct module-origin write originally resolved
to a not-yet-ready module. Delete, platform, AI/code, user, nonselected and
original production paths are unchanged. The original authorized scalar caller,
logical module and effects are captured on admission, bound to the exact
waiting ticket, original origin/request and current exact provider generation
at readiness. A stale selected request cannot fall back to the old pair path.

The existing promotion selector prepares exact FIFO head, fresh monotonic
waiting deadline, original active admission and actual outbound version/frame.
The recorded variant atomically removes the waiting row, installs only a
provisional active row and transfers the bounded private frame into the existing
Stage80 RecordedPlan (same exact plan ID). It never enqueues or pumps. Old
pair or triple commit cannot consume this recorded plan. Capacity or expiry
removes only the waiting row. Independent mirror/phase/FIFO acknowledgement
checks precede the original active mirror installation. An initial malformed
acknowledgement cannot imply a sent frame: exact unused plan/provisional abort
and authoritative ordered waiting inventory reconciliation settle the original
pending request once, or quarantine implicated ledgers if verification fails.

Only the shared existing Stage80 original Host.record callback and exact
CallLog attachment may then commit actual FIFO bytes. Reentry/cancel/failure
before FIFO commit is not_started, with original terminal-only SQLite log once
if begun and no cancel frame to unqueued work. A malformed actual FIFO commit
or accepted partial delivery is unknown; old socket closes and work never
replays. Waiting deadline applies at original ready barrier, not an invented
later execution deadline. No generic SQL, auth, routing, or record executor.
Per-socket limits are unchanged; this does not establish Runtime-wide queued
and staged memory limits. Lifetime retired metadata/RSS and fixed-live
multi-SDK slow-drain aggregate budget remain separate qualifications.

Linux disposable original Host/SDK fixture only; no production activation,
real account/profile, Market/source/provider, Chart, Mac or Windows change.

`tests/live_recorded_waiting.py` verifies the actual late original SDK and
module-origin call, exact waiting removal/empty provisional FIFO, original
durable terminal log and no duplicate delivery; pre/after-record exceptions
and cancellations, actual provider closure, wrong generation, hidden plan,
cancel during prepare, both forged-before and lost-after initial transfer ACK,
and forged-before/lost-after actual FIFO ACK. Additional actual authorized
route mutation, FIFO ABA from independent genuine stream, original stop/restart,
unmodified 30-second waiting expiry, paused late SDK 56×1MiB admission/refusal
and actual SDK SIGKILL after accepted partial FIFO transfer verify exact once
terminal and no replay. Unit real loopback verifies old triple ABI refuses
recorded plan and only existing recorded commit may enqueue.

### Selected module-origin READ and ordinary stream (Stage82)

Separate explicit disposable `module_read_send=True` requires existing
promotion/direct/unified owned-socket transport. Original Host.authorize
and Host.resolve remain authoritative, including original requires,
action callers, event/extension resolution and original caller stamping.
Select only distinct ready ModuleEndpoint origins, ordinary namespace
target module, exact action effects ('read',), or original non-event ordinary
stream (empty route.effects). Original extension implementation routes,
platform/self, AI/code, write/delete and original not-ready origins are
untouched. Original module CallLog records write/delete only; ordinary
subscriptions have no CallLog. No new read semantics inferred from body,
no mutation bypass: original effect/permission declarations select the
scope. Synthetic test markers merely observe whether SDK handlers ran.

Python captures exact originally authorized scalar caller, original route
object/owner/effects, capability, request/subscription and original opaque
cursor. Pending scope is captured before asynchronous wait. Current exact
origin and provider generation, original process/endpoint and actual
both owned socket identities are checked before and after native mutation;
stale selected route/caller refuses rather than falling back to legacy send.
The native read ABI adds only ready-distinct-module owned origin guard
to the same existing direct admission/encoder/FIFO transaction; direct
selected read independently verifies actual versioned FIFO state. Pending
read uses the same existing three-state waiting/active/FIFO selector and
prepared versioned plan with exact new mode; legacy pair/window/recorded
commit cannot consume it. No new ledger, business parser, duplicate
callback, or record executor. Original authority, bodies, SDK routes,
callbacks/cursor delivery and actual dispatch semantics remain Python.

Exact capacity/expiry/cancel before actual queue is not_started, no
fallback; attempted ambiguous or accepted partial FIFO is unknown and
exact old socket is closed before any further pump. Original SDK itself
may issue a **new** subscription after provider_restarted using its last
received cursor (new original ID/generation); this is distinct from native
retry/replay and is exercised against the real original worker. Native
avoids replaying any old accepted or refused send.

`tests/live_module_read.py` covers original actual consumer SDK calls and
subscriptions direct/pending, actual caller/cursor/repeated items and
unsubscribe, original denied caller before or after readiness, original
SDK cancel propagation call+stream before/after readiness, true provider
SIGKILL and original SDK cursor reopening, original stale authorization
scope, forged-before/lost-after native FIFO ACK for both kinds/modes,
foreign origin and reentrant cancellation of exact unused pending plan,
56×1MiB actual paused direct/late SDK queue admission/refusals, actual
accepted partial SIGKILL and actual original 30-second pending expiry.
Native unit loopback verifies pending/nonmodule/stale/self origin rejection,
actual owned ready module direct, and old mode refusal on read plan.
Linux disposable selected tests only, per-socket and lifetime caps
unchanged; aggregate queue/RSS and retained resource-lifetime qualification
remain separate before any production adoption. No Market/source/provider,
Chart, user data, Mac/Windows, production activation or performance claim.

### Passive resource qualification (Stage83; no admission policy changes)

The private fixture C ABI `talyx_runtime_resources_abi=1`,
`talyx_runtime_resources(..., len=44)` and per-exact-owner
`talyx_runtime_resource_socket(..., len=9)` is read-only. No Host HTTP/WS
route, caller access, credentials, payload, file or production activation.
It exposes opaque native registry high/live/slots/retired counts, exact
live rows/monotonic high and Vec element capacity bytes for each of the
four ledgers, per-owner and aggregate pending/allocated wire bytes/frame
count/raw Vec capacity/queue descriptor capacity, decoder unread/storage
length and capacity, poison count, maximum owner and pending/frame counts,
private Promotion/RecordedPlan frame length and capacity and actual cloned
rows/capacity, and held retirement-plan flag/clones. A frame in transit
between promotion and recorded plan is counted once, not duplicated. Vec
element capacity is not total allocator bytes, BTreeMap node bytes, TCP
kernel buffers, Python envelope copies or RSS. No live owner selection,
cleanup, cap modification, or recovery operation is performed by this ABI.

`tests/live_resources.py` independently sums actual native per-owner counts
and checks existing Python socket count/ordered ledger selectors and exact
registry inventory at original callback barriers. Fixture only reads
Python mirrors and closure lengths, never logs message contents; original
pending body wire bytes, encoded retained stream envelope (logical wire
length, not object size), cursor subset and selected immutable cursor
snapshot copy are reported separately. Python used-ID and completed set
counts/shallow sizes are not equivalent to native queue storage or RSS.
Host-only Linux VmRSS/PSS/Private_Dirty from /proc are snapshots, not
allocator accounting, full-process-tree memory, physical device memory or
production SLA. No synthetic registration or cap seeding.

Measured single disposable Linux run (all actual original SDK/Host;
not a production performance claim):

* At 17 fixed-live intervals, genuine authorized loopback churn of
  65,528 windows from high 7 to high 65,535 (five live endpoints, two
  current native sockets, one held admitted SDK call and three streams,
  zero waiting/events/pending queue/staged frames at checkpoints). Native
  retired entries and Python completed both 0 → 65,528; weak entries
  stayed 5. Original 2,176 completed calls and 1,088 finite SDK stream +
  1,088 original event subscribe/publish/unsubscribe cycles. Used call IDs
  131 → 2,179, stream 67 → 1,091, event 64 → 1,088 (first sample already
  includes 64 iterations). Completed set shallow bytes 216 → 2,097,368;
  actual ledger row counts stable; native retired map allocator not
  measured. VmRSS 93,328 → 109,244 KiB (+15,916), PSS 85,645 → 101,060
  KiB (+15,415). This includes ordinary allocator effects: not a precise
  attribution of growth to one structure. Final authorized key 65,536;
  next actual bridge connection clean close 1013, held SDK call completes
  once, exact original shutdown and fresh Host restore independent
  capacity; 159.68 s including fixture completed operations.
* Two pending actual requests: Python retained body wire bytes 1,048,616,
  encoded captured stream envelope 65,640 (cursor subset 65,548), selected
  cursor-copy bytes 65,548. First promotion private frame 1,048,780 and
  empty FIFO, then exact transfer to real queue. Second private frame
  65,747 while first still has allocated 1,048,780, then combined FIFO
  1,114,527; pending and staged zero after drain. Recorded waiting actual
  frame 161 bytes measured in promotion, staged recorded plan, and real
  FIFO at distinct phases; original terminal CallLog once.
* Genuine SDK SIGKILL and actual old retirement plan (8 cloned rows,
  336 capacity bytes). Explicit fault-injected delay of exact used plan
  free across fresh verified owner; old reply/commit/repeated free cannot
  consume fresh held work. An additional test-only unused plan prepared
  against the actual retained old key after exact delayed free sees
  current live rows, fails its full-state CAS after fresh admission,
  frees exactly; both fresh held calls settle once. This proves a
  retained-old-key dependency and the existing ABA protection, not a
  safe general tombstone-reclaim algorithm.
* Three actual allowed disposable original SDK slow readers (echo,
  late, sample_ext) and independent healthy consumer: native aggregate
  allocated 97,537,062 bytes (93 frames), pending 94,821,218, each owner
  within existing 32MiB/4096. The real recorded callback had staged
  1,048,760 bytes while two queues held 65,024,758 (combined
  66,073,518), decoder capacity separately 2,293,760. Exact sample_ext
  SDK SIGKILL after 905,309-byte partial transfer and 31,607,163 pending;
  removed its 32,512,472 allocated bytes, other two queues retained
  65,024,590 then drained. Echo 45 results/11 not_started, late 46/10,
  sample_ext 46 unknown/10 not_started and no marker/replay. Healthy
  independent actual SDK 20 calls each phase all delivered; observed
  p50 baseline 1.72 ms, three slow peers 1.97 ms, after one retirement
  0.94 ms, drained 0.67 ms (single small synthetic sample, no SLA).
  Host RSS baseline 96,672 KiB, max observed sample 212,140 KiB, drained
  179,648 KiB; PSS 87,745 / 203,597 / 170,586 KiB. Native queued/staged
  zero after drain, decoder capacity persists. RSS still elevated does
  not by itself prove leaked live ownership.

**Next resource gate, not implemented:** existing lifetime 65,536 key
ceiling and per-domain used-ID ceilings are still real uptime limits
(about 45.5 days at one endpoint/minute, 4.55 days at ten; other
allocation types also consume keys). No automatic restart or widening.
At current 1,024 logical module-slot ceiling alone, per-socket 32MiB
limits would nominally permit 32GiB across simultaneously current
modules; not an actual Runtime-wide budget and not inclusive of
retired/partial plans, decoder, Python pending bodies, kernel buffers
or allocator RSS. The actual three-peer test exceeds one-socket cap
without violating any individual cap. Prioritize **explicit aggregate
outbound reservation accounting** for actual allocated wire/capacity and
private staged frames, with atomic pre-admission/rollback/release and
tested healthy peer headroom; qualify candidate limits and refusal
classification rather than infer a production limit from this one run.
Separately bound/qualify decoder and Python waiting storage. Design
retirement metadata retention/reclaim only with exact generation,
outstanding plans, all ledger/socket references and late original
callbacks accounted for; monotonic IDs never reused and no blanket
eviction. Keep fixture caps unchanged until separately proven. No
Market/providers/Chart, real user profile, Mac/Windows or production
behavior changes.

### Aggregate outbound budget (Stage84; explicit Linux fixture only)

`NativeWorkerFixture(outbound_budget=(limit, headroom))` is available only
with the selected unified owned-socket Runtime. Configuration is one-time
on an empty Runtime. The original no-budget modes and production default
are unchanged. The original per-socket 32 MiB/4,096-frame and registry
65,536 cumulative allocation ceilings remain independently enforced.

For each exact live owned socket generation, charge the greater of its
allocated **wire frame lengths plus exact private staged frame length**
and the configured headroom. An orphan private staged frame remains
charged in full until its exact plan retires/aborts. Sum those charges
and refuse a new allocation/reservation/adoption if the prospective
charge exceeds the configured limit; frame capacity/allocator overhead,
decoder and Python waiting bodies/cursors are not part of this charge.
There is no shadow mutable byte counter: runtime-owned queues and
existing promotion/recorded plans are the source of truth. The Python
bridge independently recomputes each generation's charge against the
fixed native scalar snapshot and verifies mutation-specific before/after
receipts. One private staged frame transferred from promotion to recorded
plan and then FIFO retains one charge, not two. Pumping a partial frame
does not refund its allocated length; complete drain, exact abort, or
retirement refunds only actual released allocation. New owner headroom
is reserved before adoption; no previous owner is evicted. Idle/low
usage headroom is not a guarantee for a saturated owner or arbitrary
control/terminal message size.

The selected direct, queued and recorded barriers distinguish aggregate
refusal before actual queue admission (known not_started) from existing
attempted/ambiguous FIFO commit (unknown); existing original authorization,
callback/CallLog terminal behavior and no-replay policy remain. Raw frame
aggregate refusal is nonmutating, with original local FIFO overflow
policy retained. A raw refused request that was never queued is known
not_started; a refused delivery of an already executed reply/item/event
is not a claim the underlying work never executed. Original terminal
error is attempted to that exact endpoint and the matching subscription
retired where appropriate. If even terminal delivery cannot fit, the
exact owner closes; no other generation is selected or evicted. Control
cancellation/unsubscription is best effort under these experimental
limits; no replay. No production limit or admission-policy recommendation
taken from one synthetic sweep.

Actual original Host/SDK fixture (`tests/live_budget.py 48 64 96`)
on Linux with 1 MiB headroom per owner and three deliberately paused
SDK peers, fourth independent healthy consumer:

| Limit MiB | Peak allocated wire bytes | Peak charge bytes | Aggregate refusals | Healthy pressure tail p50/p95 ms |
|---:|---:|---:|---:|---:|
|48|48,244,133|49,292,709|77|0.864/1.667|
|64|65,024,707|66,073,283|61|1.155/1.903|
|96|97,537,077|98,585,653|0|1.049/1.383|

Each slow peer received 56 actual synthetic 1 MiB requests. At 48 MiB,
31/30/30 completed and 25/26/26 were known not_started. At 64 MiB,
36/36 completed and 35 accepted by the killed third generation became
unknown exactly once (partial head 906,157 bytes, pending 20,069,636);
20/20/21 refused known unsent; other peers remained exact, no replay.
Third retirement dropped charge to 45,097,490 bytes. At 96 MiB, 46
completed and 10 refused per peer (original per-socket limits dominate).
All healthy 20 small request tails completed; after drain allocated and
staged were zero, only 4 MiB reserve remained. Host process-only RSS/PSS
KiB measured 95,608/86,690 -> 173,376/164,331 at 48; 96,192/87,273 ->
192,140/183,102 at 64; 194,996/186,081 -> 220,756/211,711 at 96.
The latter sweep followed 64 in the same process; allocator retained
memory. These are not desktop total memory or acceleration/SLA numbers.

`--staged` proved real original recorded abort releases a held 4,194,487
byte frame, that actual reservation blocks a reentrant authenticated
stream otherwise fitting, and actual recorded FIFO commit transfers its
charge without change (45,096,931 bytes). `--pending` at 8 MiB proved
actual two 4 MiB original waiting requests declined waiting-only, small
window+recorded calls fit, exact 247-byte promotion-to-recorded transfer
and original durable terminal CallLog once, prior peer exact and drain
returns to only 3 MiB reserve. Raw test `--raw` proves actual accepted
12 MiB SDK result/event delivery refused by the aggregate, original
smaller exact unknown terminal and independent original window event
delivered, other queued work drained, no call/event-domain poison.
Measured decoder capacity after raw test 16,973,824 bytes despite zero
outbound allocation: this budget is not a Host RSS bound.

Future stages: separately qualify decoder and Python waiting storage,
retired metadata retention and lifetime churn. Evaluate matched
original Electron/Python vs egui with the same original Host vs egui
plus selected native Runtime on the same feature-equivalent synthetic
workload (startup/populated workspace, actual visible response, CPU/PSS,
IPC throughput and latency). Do not treat this pressure sweep as a
frontend/runtime speed benchmark. Mac/Windows, production enablement,
Market/provider compatibility and Chart core remain unchanged/unverified.
