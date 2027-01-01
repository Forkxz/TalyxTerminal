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
