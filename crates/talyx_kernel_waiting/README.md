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
