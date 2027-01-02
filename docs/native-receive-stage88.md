# Stage 88: explicitly selected decoder capacity ownership

This checkpoint follows `b68416b659755efcf33453860974e1edc3677c3b`. It affects only the existing disposable Linux native Runtime fixture when configured with an explicit receive budget; no production default/CLI, user profile, Market/provider or independent Chart changes.

## Resource definition and transitions

The original protocol limits remain: header ≤1MiB, body ≤16MiB, native receive chunk ≤64KiB. The original decoder retains a Vec capacity even after a frame's bytes are consumed. The optional `ReceiveBudget(limit, per_owner, headroom)` applies to **logical allocated decoder Vec capacity**, not pending byte length, not RSS, and not the Stage84 outbound frame/staged budget. Configured once before any original registry key, for the existing owning Rust Runtime only. Original Python remains owner of authentication, membership verification, payload parsing/delivery, callback and failure semantics. No new wire capability.

For each exact owned socket generation, charge the greater of its actual decoder capacity and configured idle headroom. Aggregate charge is the checked sum, including retired-but-not-yet-dropped owners. Admission requires available headroom; it does not displace another socket. For a receive, calculate the maximum allowed capacity as the smaller of the per-owner limit and aggregate limit minus other exact owners' charges. On the actual kernel read, a bounded stack chunk is received; before extending the Vec, check required capacity after compaction and clamp the old geometric growth target. `try_reserve_exact` bounds the requested logical capacity; validate observed Vec capacity afterwards. No claim about allocator padding, transient old+new memory during allocation, or physical heap accounting.

If actual bytes require impossible growth, mark only the receiving socket failed, preserve the original once-only unknown terminal for already-dispatched calls, unregister its selector before actual socket drop, and never retry incomplete bytes. No extra admission/dispatch or eviction of other owners. Read-time corruption in the aggregate receipt fails closed before a complete frame is delivered. Retiring a key alone does not free already-owned capacity; the original exact socket free does. On a successful take, compare exact count before/after; reclaim capacity above headroom when **all** decoder bytes have been consumed (drop Vec, no copy), never discard coalesced remainder. Idle small allocations remain. Release original key only, no ABA. Python independently sums the per-generation opaque resource receipts and aggregate resource counters and checks each selected read/take against current and peer capacities. This extra verification is intentionally experimental and O(owned sockets); no new performance claim.

## Actual measurements

True original authenticated SDK workers `late` and `sample_ext` emit controlled halves of valid, bounded synthetic event frames from their original SDK sockets; separate real original `echo` and `consumer` serve healthy work. The private fixture modifies only its copies' test handlers, not module production source. At once two physically incomplete frames hold 3.5 + 4.5 MiB pending native bytes; neither event reaches the subscribed window until fully received. First case exact aggregate12 MiB, per-owner8 MiB, headroom1MiB; second case aggregate24 MiB, per-owner5 MiB, same headroom. Both also use the independent outbound48MiB budget. Measured bytes and Host-only PSS from final repeated run:

| Case / stage | Allocated decoder bytes | Charged bytes | Pending bytes | Host PSS KiB |
|---|---:|---:|---:|---:|
| 12MiB idle | 262,144 | 4,194,304 | 0 | 86,647 |
| 12MiB two prefixes | 10,616,832 | 12,582,912 | 8,388,608 | 94,745 |
| 12MiB affected peer retired, fresh peer present | 6,488,064 | 9,437,184 | 4,718,592 | 95,441 |
| 12MiB remaining exact frame completed | 262,144 | 4,194,304 | 0 | 101,057 |
| 24MiB idle | 262,144 | 4,194,304 | 0 | 94,837 |
| 24MiB two prefixes (5MiB per-owner limit) | 9,568,256 | 11,534,336 | 8,388,608 | 102,790 |
| 24MiB affected peer retired, fresh peer present | 5,439,488 | 8,388,608 | 4,718,592 | 108,649 |
| 24MiB remaining exact frame completed | 196,608 | 4,194,304 | 0 | 129,436 |

The first selected late generation actually hits the aggregate limit while the other retains exact pending/capacity. In the second case its per-owner cap is limiting despite aggregate headroom. Each receives exactly the original provider-restarted unknown terminal, no incomplete event or replay; new authentic generation cannot be affected by stale key receive/free. Remaining sample frame is recovered once, exact body bytes; its large Vec is released. Healthy real 20-call tails work at idle, pressure, after retirement and final drain (160 calls across the two cases); pressure p95 1.57/1.55ms, final 2.31/1.41ms on this one disposable cloud run, no latency guarantee. Actual initiating-window close cancels a copied fixture action during partial frame; that test handler intentionally defers cancellation until the earlier publication completes, and the independent original subscription receives the completed event once. Actual SIGKILL during a further incomplete frame yields unknown, no incomplete event, fresh generation, exact capacity refund and cleanup. Final Host teardown frees all sockets and selector registrations.

A third fixture intentionally corrupts a single scalar aggregate receipt **after the real old socket receives 65,536 bytes**. Before decoding/publication, the exact old generation closes with receive-budget-receipt, caller unknown, no event; healthy other actor and fresh authenticated worker remain. No test changes the original endpoint authorization.

The number measured is native retained capacity. Notice PSS can rise following decoder refund: Python extraction copies, decoded payloads, retained allocator arenas, temporary allocation peaks, outgoing/waiting buffers, subprocess memory and TCP buffering are not this budget. No whole-process RSS limit, production threshold, Mac/Windows or detached-operation guarantee. The two cases are experimental capacity points, not universal safe values.

## Reproduce
Build locked optimized native worker, catalog and kernel as documented in the previous stages, set exact original fixture binary env variables and SDK PYTHONPATH. Commands:
- `cargo test --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1`
- `python crates/talyx_kernel_waiting/tests/live_receive_budget.py`
- `python crates/talyx_kernel_waiting/tests/live_receive_budget.py --framing --selected`
- `python crates/talyx_kernel_waiting/tests/live_receive_budget.py --framing`
- `python crates/talyx_kernel_waiting/tests/live_budget.py 48`

Native32 unit tests including exact growth-before-reserve/refusal, retained retired owner/headroom reservation and no double free. Both original framing regression configurations test same SDK coalesced 49 post-hello bytes, genuine 24×1MiB slow replies, actual fragmented/coalesced opaque event order/cursor, 5 malformed/EOF cases, old outgoing overflow and original cancelled shutdown. The old outgoing overflow may log an existing in-flight unavailable exception from background SDK language lookup in either configuration; terminal/refund assertions and regression both pass. Old outbound48MiB aggregate regression retains original exact peak48,244,133 allocated /49,292,709 charged, 77 aggregate refusals and all healthy peers/drain; all 91 accepted operations delivered, 77 not_started, no unknown. Established default Host/SDK/router/lifecycle suite 40 passed, 7 prior documented environment/time/official-module exclusions; 10 additional metadata/archive/security tests passed. All raw logs separately archived.

## Next
Waiting-body/cursor bytes remain Python-owned. Use exact trusted lengths at original waiting admission and associate only scalar charges to actual ticket; make retention/refund transitions cover cancellation, expiration, retire, actual promotion and in-flight private staging with no double counting, no closure introspection in production, no payload in Rust. Account cursor/body separately and measure PSS; do not conflate with the decoder or promise all process memory is capped. Retired registry metadata qualification remains separate.
