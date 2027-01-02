# Stage92 — endpoint generation retention qualification

**Decision: retain the exact tombstones and all original caps.** No
production code, authority, registry representation, or cap has changed.
This is a disposable Linux actual-fixture test and architecture qualification
on independently verified Stage91 `9296bfcd0aeda08ddef6228f4db00016781417f3`.
Bulk receive remains off by default; no new Market/provider/Chart changes.

## Source audit: lifetime is not just current live membership

| Storage | Exact owner / scope | Why retained or releasable |
|---|---|---|
| Rust `Registry.high` | Runtime lifetime, slots+endpoint allocations; 65,536 cumulative | Monotonic generation identity; never reset/reuse within Host. Live cap 4,096; stable slot cap 1,024. |
| Rust `Registry.slots/current/endpoints` | Known stable logical provider slots, current and pending/ready module or window generation | Current membership controls exact authorized admission; endpoint record removed on retirement. Slot identity stays across restart. |
| Rust `Registry.retired` key→slot | Exact retired Host generation, including window slot0 | Both native retirement prepare and commit require `retired_exact`; slot0 in that check intentionally means origin-only cleanup irrespective of actual old slot. Not safe to infer retirement or slot from numerical high mark. |
| Python `NativeRegistry.entries/live/current` | Weak endpoint-object identity, strong current membership | `entries` is weak-key with weak owner ref. Old object can remain externally referenced by genuine callbacks; `key(old)` remains exact even while `known(old)` false. Current live/current membership retired immediately. |
| Python `NativeRetirement.completed` | Exact numeric old key, lifetime set | Duplicate guard is inserted **before** the native plan is prepared/committed; it also contains ambiguous or excluded-domain retirements. It prevents an old stopped provider from draining the fresh generation's queue. Not a completed-success receipt. |
| Native waiting/call/stream/event ledgers | Existing live vectors and monotonic ticket high | Live facts removed by exact selector, ticket high not undone when rows removed. Waiting full-state clone includes charge facts; no ticket reuse. Retire plans snapshot both original and candidate full ledger state. |
| Python used call/stream/event correlation IDs | Each domain lifetime 65,536 | Exact admitted string IDs guard duplicate admission after terminal; current records/mirrors removed once. Router's instance UUID+serial generated ID is not the only admission: internal raw call accepts its original preallocated host_id. Numeric ledger ticket high is not proof of unique string ID. No eviction of this separate domain. |
| Native-owned sockets/private staged frames | Actual exact module generation, original selector lifecycle and budget owner | Retired module I/O forbidden even if actual native socket not dropped; resource charges remain until exact original free. Native socket free is exact key lookup, not evidence that all callbacks and retirement plans ended. |
| Runtime retirement/promotion/recorded plans | Exact owner, plan number plus full state/keys/revisions | Single owned plan, exact free/commit one attempt. Unused promotion prevents retirement prepare; lost retirement release can keep consumed plan allocated until Runtime teardown. No reset/retry from uncertain acknowledgement. |

The original `host/server.py` bridge calls registry.retire(window) before
desktop disconnect and ordinary `router.endpoint_closed(window)`. Thus
inactive is not the same as coordinated cleanup complete. Original
`host/supervisor.py` module disconnect invokes provider_gone before final
writer/fd cleanup; original `NativeSocket.close` removes reader/writer
selector registrations before native free. Original readiness failure can
retire an endpoint before it becomes ready.

## Actual lifecycle evidence

The new `crates/talyx_kernel_waiting/tests/live_retention.py` uses real
original Host and scope-authorized disposable SDK children, genuine authenticated
loopback windows, existing exact shared Runtime/ledgers. It performs no
new authentication/endpoint registration, touches only disposable fixtures,
and does not alter the runtime. Test-only hooks either observe actual
synchronous boundaries or explicitly inject bounded failure/delay.

- **Pre-retired window gap:** real window key7 with one admitted call,
  stream and event; original server desktop-close callback sees native
  retired+1 but completed not yet populated, mirror still holds all three.
  Wrong-slot diagnostic preflight denied; old exact origin-only plan selects
  [0,0,1,1,1] and is immediately freed *without commit*. Original actual
  plan4 then has real cloned ledger rows, wrong plan free/parallel prepare
  refused. Original terminal once cancelled; plan released; stale original
  window admission denied and fresh genuine window/healthy SDK unaffected.
  Removing inactive keys before original coordinator would break this.
- **Pending module, delayed socket owner:** old real pending SDK key9,
  waiting ticket4; original stop, correct unavailable before any provider
  marker. Test deliberately withholds exact native fd free only *after*
  original reader/writer unregister and handle cleared, and original process
  really exits. Old decoder/receive headroom remains charged. Genuine fresh
  pending SDK key10, same stable slot, fresh waiting ticket6. Old recv
  refused; exact old retired slot preflight **still selects the fresh
  waiting ticket** [0,1,0,0,0]. This is a diagnostic preflight only, never
  committed. The original completed guard then refuses duplicate stopped
  provider cleanup with old endpoint; neither fresh ticket nor fresh fd
  gone. Wrong owner free refused, exact old free once releases old socket.
  Original fresh module becomes ready and real work settles once. Important
  safety conclusion: native retired key→slot membership alone does not
  authorize a new stale stopped-slot retirement. Do not remove existing
  duplicate guard or reinterpret it as success receipt.
- **Actual ambiguous terminal plan release:** genuine SDK SIGKILL, original
  retirement commit, injected exact plan-free exception; old key6 in
  completed despite four participating domains quarantined, fresh SDK
  key8. Consumed native plan22 remains owned; further prepare and stale
  commit/foreign free rejected. Existing accepted call returns unknown
  once, no replay. Original Runtime teardown owns final destruction, not
  an imagined successful plan-free receipt. Therefore completed set alone
  cannot justify reclaim.

- **Actual unused promotion interlock:** a genuine completed old window
  witness, then an actual fresh pending call/stream to a genuine SDK.
  At real unused native promotion prepare there is a 171B staged frame
  and 4 cloned ledger rows / 448 logical clone bytes. Existing retirement
  preflight of old completed key refuses while that plan is active. Wrong
  promotion plan free refuses; actual authenticated caller cancellation
  before commit yields cancelled/not_started, no SDK effect. Native plan
  release removes its private frame/clones, stale plan free refuses, old
  exact retirement witness again available only for unused diagnostic
  preflight; fresh cursor stream delivered exactly once. First test used a
  global cumulative promotion counter; changed only assertion to scoped
  actual counter delta for the tested call/stream. Initial failure retained.

The first diagnostic harness attempt had trapped its own probe as if it
were the actual coordinator's prepare; retained as a fixture failure,
corrected only the probe filter. No runtime change or relaxed assertion.

## Fixed-live lifetime pressure (actual, no seeding)

Reused the Stage83 real authenticated churn oracle unchanged. Actual 64
parallel authenticated loopback windows per batch, wait until fixed five
live endpoints/two stable slots/two actual SDK sockets, compare exact native
and Python inventory every batch. A real admitted SDK call stays held for
the whole test; each measured interval also runs 64 genuine finite
call/stream/event cycles on one fixed live window. Independent scalar
mirrors validate every measured registry/ledger/socket observation. This
is not a synthetic registry allocation or extrapolated lifetime test.

17 measured snapshots, 65,528 actual retired bridge generations,
2,176 completed real calls plus 1,088 finite streams and 1,088 event
subscriptions/publications. Last allocation exactly key65,536; next real
bridge rejected close1013 while held accepted SDK call still completes
**once**. Exact final-at-cap native inventory (65,536 high,2 slots,6 live,
65,528 retired). Host tears down all owned sockets, selector registrations,
five borrows and Runtime owner; real fresh independent Host recovers
inventory (7,2,4,1) and original authenticated SDK call succeeds. Observed
122.06s for this accelerated synthetic churn + operations, not a real-world
churn-rate benchmark.

| actual retired | live | completed Python keys | weak entries | Host PSS KiB | Host RSS KiB | completed set shallow bytes |
|--:|--:|--:|--:|--:|--:|--:|
|0|5|0|5|85,991|93,688|216|
|16,384|5|16,384|5|97,192|104,120|524,504|
|32,768|5|32,768|5|100,312|108,016|2,097,368|
|49,152|5|49,152|5|101,596|109,300|2,097,368|
|65,528|5|65,528|5|102,948|110,652|2,097,368|

Native/Python exact retired/completed counts matched, weak entries remained
five, two native sockets/decoder 131,072B, stable original active rows
(one held call, three original streams, no waiting/event). Calls used IDs
131→2,179, Python set shallow bytes 8,408→131,288 and string shallow
bytes 10,034→169,410. Events/streams used sets increased with each genuine
completed operation. Host PSS +16,957 KiB and RSS +16,964 KiB, includes
allocator, websockets/SDK workload, sets, weak references, temporary clone
allocations and process memory behavior; **not** isolated Rust map memory
and not a memory guarantee. No reclamation inferred from observed shallow
capacity. Raw per-interval exact measurements and status archived.

The unchanged 65,536 cumulative allocation cap represents roughly 45.5
days at 1 endpoint allocation/minute, 4.55 days at 10/minute; each
used-call/stream/event set has its own 65,536 limit and may reach its
limit much sooner at high throughput. These are preview bounds, not
production uptime SLAs. No automatic Host restart or cap widening.

## Before genuine reclamation / next safe work

A safe reclaim design needs a native exact generation/slot, full-mask
healthy terminal plan commit **and free** receipt, verified Python mirror
and original callback completion, no poisoned/ambiguous domain, exact
old owner closed/selector-unregistered and no residual plan/private
frame or pending callback, plus a monotonic non-reusable key and
duplicate-old stopped-provider exclusion independent of current slot.
Actual old-slot preflight selecting fresh work above proves why merely
deleting completed records or treating inactive as fully settled is unsafe.
Never turn old retired witnesses into authority for new slot work.
No existing cap/guard should be loosened. Unresolved or ambiguous owners
remain fenced until original Host teardown.

A worthwhile bounded next iteration is **exact compact representation
without reclamation** for the same retired key→slot and Python completed
facts (e.g. native monotonic bounded indexed u32 slot+1 cells with zero
absent, Python exact bitset for completed keys). Retain all original
semantics, key scope, wildcard origin-only slot0 behavior, lifetime cap,
and separate used string IDs. A 65,537×4-byte dense table would be 262,148
logical bytes, and 65,537-bit exact bitmap would be 8,193 logical bytes;
these are representation calculations, not measured allocator/process
savings. Require exact differential old/new, all actual lifecycle probes,
full authenticated cap/run and matched measured PSS before considering
activation. Separate explicit terminal receipt design if actual erasure
later desired; do not mix with cap changes.

## Reproduction

With the exact locked small native crates and disposable Host Python
fixture environment from Stage91 (TALYX_* sealed binary paths and
PYTHONPATH=./sdk:.:./crates/talyx_kernel_waiting/tests):
```sh
python crates/talyx_kernel_waiting/tests/live_retention.py
python crates/talyx_kernel_waiting/tests/live_retention.py --churn
cargo test --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
cargo build --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
```
The churn wrapper only dispatches the unchanged Stage83 original real
oracle; pressure path was completed before adding the new promotion-only
test. Binary and imported churn fixture hashes recorded in both manifests.

Final all four actual new cases pass in exact fixture. Original actual
coordinated reentrant/stop, partial-mask corruption, true postcommit
ambiguous ACK, owned plan free failure, unused promotion cancel and
real FIFO version ABA all pass. Locked Rust release 33 pass + build/fmt;
default Python 40 pass/7 existing exclusions plus 10 additional original
metadata/security tests. No runtime changes, no need to repeat unrelated
Chart/Market or desktop tests.
