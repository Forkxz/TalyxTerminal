# Stage93 — exact compact preserved generation metadata

**Status: optional disposable Linux fixture only; remains OFF.** No true
reclamation, no new startup or user-profile route, no cap widening, no
change to original authentication/permissions/body semantics, provider
compatibility, Market, Chart or production Python default. Stage92 proved
why old-generation witnesses and the duplicate completion guard are required.

## Mechanism and strict invariants

On explicit private unified+owned socket NativeWorkerFixture
`compact_retention=True`, the sealed Runtime selects the alternate native
representation once, strictly before any registry allocation. The original
map remains the default selected native path. New indexed cells use exact
monotonic generation keys 1..65,536 (cell0 unused), u32 value `slot+1`:
0 means absent, 1 is window slot0, nonzero module slots preserve exact
value. No deletion or key reuse. Fixed-length allocation before actual
admission, checked indexing/invalid range, exact count, no subsequent growth.
Original `retired_exact(key,0)` still means origin-only wildcard for any
retired key, and nonzero slot requires exact equality; original registry
high-water/4,096 live/1,024 stable slot/65,536 lifetime caps unchanged.
Both representations store every exact old witness, not just high-water.
No plan, stale stopped-slot commit, socket ownership or retirement authority
change.

The corresponding Python exact completed-key bitmap has 65,537 bits
including unused0 (8,193 bytes), one bit per known allocated endpoint key.
Same insertion point **before** original native retire plan, same membership
and idempotent add/count including ambiguous/poisoned keys. Invalid/non-int
keys refuse rather than alias, valid keys preserve exact set membership.
All separate call/stream/event used string-ID sets untouched. No callback
or terminal receipt change. Native plan can still observe old slot key as
Stage92; we never commit stale old preflight against fresh waiting work,
and original duplicate guard remains critical.

Private read-only diagnostic view uses a fixed exact 65,537-cell destination
and four scalars, checked length and mode/count, exact encoded slot. No
external endpoint or body. Actual fixture compares the entire view against
independent original registry-retire object witness map at lifecycle
boundaries, and the actual monotonic contiguous retired window keys and
completed membership at measured full-cap churn intervals. Existing
inventory oracle checks every actual batch. Out-of-range/sparse/foreign
key and slot, pending/ready/retired/current, exact lifetime and live cap
native map-vs-index differential proves original operation outputs and
membership; Python bitmap-vs-set all65,536 exact randomized valid keys,
duplicate, invalid/non-int refusal and full bitmap checked. Native config
only once and wrong exact output length refused.

## Representation allocation evidence (not total process memory)

Locked Rust test-build only scope with thread-local allocation tracker
around the isolated `Retired` representation. Same ascending window
key sequence 8..65,535 as actual churn; requested `Layout` allocation
bytes net of old deallocations, verifies net zero on drop. It is not linked
into the shipped cdylib, and does not measure allocator metadata, actual
Host map capacity or physical RSS. Actual compact Runtime backing capacity
is reported exactly; old BTreeMap capacity opaque (diagnostic sentinel,
not fabricated). Python actual shallow set/bookkeeping measurements
are from the real Host, do not include old retained int objects or other
allocator details.

| retired keys | isolated map requested bytes | isolated indexed requested bytes |
|--:|--:|--:|
|0|0|262,148|
|4,096|139,968|262,148|
|8,192|280,800|262,148|
|16,384|561,024|262,148|
|32,768|1,123,104|262,148|
|49,152|1,685,184|262,148|
|65,528|2,246,592|262,148|

Near-cap isolated native requested reduction 1,984,444 bytes (88.33%).
This trades an immediate approximately 256KiB allocation for fixed
capacity; at low churn map is smaller. Actual near-cap Python old set
shallow 2,097,368B; compact object48B plus bytearray shallow8,250B =
8,298B (logical payload8,193B), reduction 2,089,070B (99.60%) on these
shallow measures. No ignored witnesses, no reclaim of any key.

## Real counterbalanced fixed-live qualification

Exact measurement candidate `0883f3665701d21516da5853621ab9332ffd8367`,
tree `510ab4d471f2e7203783e9cbb490c329e606fdbf`, sealed binary exact digest
in archived manifest. Same binary, serial map/compact then compact/map,
fresh actual Host each case. Reuse Stage83/92 original authenticated
bridge pressure oracle: genuine 64 connections per batch, fixed five live
endpoints/two stable slots/two native actual SDK sockets, 17 measurement
snapshots, same 65,528 authentic retired generations and 2,176 completed
calls +1,088 finite streams and 1,088 event publications/subscriptions *per
run*. Same 262,148B diagnostic output buffer retained in both tests
outside Runtime; memory sampled before each full exact diagnostic read;
no extra per-key shadow map during churn. Diagnostic verification overhead
included in descriptive elapsed (not application speed benchmark).
Each run has independently verified all members at each 17 interval,
same original native/Python inventory every batch. Actual last key65,536,
next real WS rejected1013, held admitted original work completes once,
all original selector/socket/Runtime borrows dropped, new genuine Host
with identical representation recovers capacity and real SDK works.
The fresh Host uses same owned fixture selection in both runs (wrapper
extends the previously non-owned final test phase, no fake registrations).

| pair/mode | Host PSS initial→near-cap KiB | PSS growth KiB | Host RSS initial→near-cap KiB | elapsed s |
|---|---:|---:|---:|---:|
|0 map|86,232→102,526|16,294|93,912→110,208|112.88|
|0 compact|86,570→96,705|10,135|94,272→104,412|111.69|
|1 compact|86,576→96,518|9,942|94,272→104,220|112.55|
|1 map|86,238→102,740|16,502|93,916→110,420|115.66|

Initial compact PSS +338KiB in both pairs, near-cap savings 5,821 and
6,222 KiB (5.68% and 6.06% of actual old near-cap Host PSS). Growth
reduced 6,159 and 6,560 KiB. Near-cap RSS savings 5,796 and 6,200 KiB.
Actual descriptive retired/s +1.07%,+2.76%, two pairs only, **not**
a generalized throughput or desktop acceleration claim. Same host workload
and exact counters, observed process PSS/RSS include original Host
allocators/SDK data/websocket/callback lifetime and diagnostic buffer;
not solely native table memory, not total memory cap, not extrapolation
to realistic long uptimes, Mac/Windows or other counts. Raw per-interval
PSS/RSS and elapsed, exact storage scalars, diagnostic membership and
separate requested allocator sample in summary. Original cap still limits
uptime and distinct used-string-ID caps remain.

## Actual lifecycle acceptance

Existing Stage92 four actual genuine test cases run unchanged under both
modes, plus independent full exact native slot-encoding and completed
membership comparison in each reported boundary: pre-retired window has
live original call/stream/event, pending old SDK cleanup with actual
selector unregister then intentional delayed native free and fresh same
slot original SDK, ambiguous actual retired-plan free loss (completed is
not safe reclaim proof), and real staged unused promotion interlock/cancel
with exact once terminal, fresh stream and no replay. Original Stage92
diagnostic stale slot preflight selects fresh waiting before duplicate
guard; NEVER committed. Wrong owner free and stale plan/key/
foreign/out-of-range exact refusal preserved. This only changes scalar
representation, no new execution authority.

## Reproduction

Exact fixture paths and library SHA-256 in archived manifest; export the
prior private fixture TALYX_* binary paths with PYTHONPATH=./sdk:.:
./crates/talyx_kernel_waiting/tests. No global/production flags.
```sh
cargo test --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1 -- --nocapture
cargo build --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
python crates/talyx_kernel_waiting/tests/live_compact_retention.py --bitmap
python crates/talyx_kernel_waiting/tests/live_compact_retention.py
python crates/talyx_kernel_waiting/tests/live_compact_retention.py --compact
# Serial AB/BA four full-cap runs, save logs as p0-map.log,
# p0-compact.log, p1-compact.log, p1-map.log and corresponding status.
python crates/talyx_kernel_waiting/tests/live_compact_retention.py --churn [--compact]
python scripts/acceptance/native_retention_summary.py . --out summary.json
```

No adoption/reclamation by implication. Future bounded genuine safe
reclamation requires native authenticated exact successful terminal
commit+free and original verified callback ownership receipt, no
outstanding/poisoned/ambiguous domain, no stale original plan/slot
selection, no current/live socket ownership, monotonic key non-reuse
and old retired duplicate rejection. Keep separate from any cap/used-ID
change.

Final prior regression: original actual coordinated reentrant stale/peer
close and stopped-slot callback, partial-mask preflight corruption, true
postcommit ambiguity, unused promotion cancellation and actual FIFO version
ABA all passed in both original map and compact selected modes. Locked
Rust release 36 tests/build/fmt, original default Python 40 passed (same
7 existing exclusions) plus 10 metadata/security. No unrelated Chart core
tests or user profile touched.
