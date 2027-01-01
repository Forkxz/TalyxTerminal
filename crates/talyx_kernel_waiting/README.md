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
