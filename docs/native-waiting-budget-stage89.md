# Stage 89: selected original waiting-ticket body and cursor budget

Parent `c4a3d22aef1865589b32d8fdf0aee9e3523598aa`. Explicit Linux disposable fixture only; not new production authority. Market/providers, independent Chart and main untouched.

## Exact bounded resource and ownership

The old queue count limit remains 1000. A selected `waiting_budget=(aggregate, per_origin, per_ticket)` is fixed before original registry authentication, inside the existing owning Rust Waiting state. The original Python Router computes actual original raw body length at `call/subscribe` only when the route is still waiting. Cursor charge is the length of the actual cursor's canonical orjson encoding, distinguished absent vs explicitly present null, not raw websocket header whitespace or a Python heap estimate. For existing module READ cursor Scope the actual additional retained encoded copy length is charged separately. Empty bodies are zero. No private body or cursor value crosses this new scalar ABI; no closure/object interrogation to infer a charge. Other envelope fields, Python callbacks, allocator overhead and active streams are not charged here. The original narrow per-frame limits continue unchanged; unsupported larger body/cursor lengths fail closed in the selected waiting mode.

These three fields are part of the actual Waiting Fact. Admission is one Rust insertion, checks original monotonic ticket, current origin, known provider slot, count cap, then total/per-origin/per-ticket charge. Old uncharged native add cannot bypass configured budget. Native places the original scalar row and charge together, or refuses known unsent (limit error; no dispatch or CallLog). No second independent ledger or counter drift. Removal by exact original selectors (cancel/unsub/expiry/provider/origin retirement) drops its own charge with the original row. Existing coordinated retirement and promotion clone and CAS complete native Waiting state including charge. Python validates exact ordered actual ticket/opaque origin/three amounts and aggregate sums at its existing pre/post snapshot barriers, not as an alternate authority. Inflight/outbound/recorded/stream domains retain original semantics.

At prepare, waiting raw body/cursor and a private encoded native outbound frame may coexist as **two distinct retained representations in different resource domains**. Stage84 separately charges that frame, never counted twice as one waiting ticket; native commit removes exactly the waiting fact, then private/FIFO ownership transfers under existing Stage84 barrier. Reentrant/failed prepare cannot dispatch the removed item; ambiguous accepted sends stay unknown. The new accounting does not promise a single physical-memory budget across these domains or temporary Python callback-stack copies.

An important hidden lifetime was the original asyncio timeout closure: detached callback and body could remain strongly held for the duration of its old 30-second timer. Selected mode uses weak exact item reference; the old timer becomes inert after removal and no payload is kept by the timer. Default/unconfigured behavior remains semantically unchanged. Actual weak references verified release of item when cancel/unsub, origin retirement, expiry or promotion finished. No wholesale object GC/RSS promise. Poisoned domain's native scalar rows may remain fenced until Runtime teardown (no new admissions); detached original payload-owning Python callbacks are failed closed and no fallback dispatch. Existing native row now stores three additional u64 fields, including zero for unselected native paths; not a claim of lower metadata or faster operations.

## Actual fixture evidence

Three real original SDK processes and four authenticated windows; late provider genuinely starting. Explicit selected limits 12MiB aggregate /6MiB per-origin /5MiB per-ticket, alongside Stage84 outbound48MiB and Stage88 receive64MiB (full protocol-legal owner cap). Original worker/API authorization remains intact. No provider or user data. Large body, canonical cursor and actual existing module READ scope cursor copy originate from original SDK/window messages.

| Phase | Raw body bytes | Cursor logical encoded bytes | Actual scope copy bytes | Total |
|---|---:|---:|---:|---:|
| pressure, four waiting tickets | 9,437,264 | 1,048,626 | 524,313 | 11,010,203 |
| small healthy ticket accepted | 9,437,284 | 1,048,626 | 524,313 | 11,010,223 |
| cancel original body | 5,242,960 | 1,048,626 | 524,313 | 6,815,899 |
| unsubscribe body/cursor | 2,097,212 | 524,313 | 524,313 | 3,145,838 |
| initiating window close | 2,097,192 | 524,313 | 524,313 | 3,145,818 |
| complete surviving promotion | 0 | 0 | 0 | 0 |

A 3MiB second request at same origin, 6MiB single ticket, then 2MiB request exceeding aggregate each refused with exact not_started/none; normal 20-byte healthy request still allowed when room, separate actual SDK read also succeeded, no global fairness guarantee after full. Four weak references proved detached waiting items no longer held by timeout. Old retired origin cannot admit fresh ticket. Provider became ready; two exact successful native prepare/commit observations: 2,097,172 waiting body while frame2,097,357 staged; removal leaves1,048,646 waiting bytes, actual FIFO owns frame. Next module READ cursor plus copy waiting1,048,646 while encoded frame524,512 staged; commit waiting0. Actual SDK only surviving read #5 and original module cursor #6, exact body/cursor, no cancelled or refused marker. Host-only PSS observed 87,377KiB idle →130,366KiB pressure →140,091KiB after additional small admission/cancel (allocator/copies) →117,658KiB after promotion. No process memory cap or production performance claim.

Other real cases:
- 1000 exact original authentic window waiting tickets; logical byte total22,100, the next rejected by **old count** limit; close removed all and weak item gone, 1.455s for whole count/disconnect observation.
- Real original expiry measured29.988s after queue observation, exact charge refunded and weak item gone; stopped old provider charge returned, new original provider received only fresh ticket #82.
- Genuine consumer worker SIGKILL while waiting cursor: body21B + cursor524,300B + exact scope copy524,300B =1,048,621B to zero. Its already-started outer original caller unknown, old native origin cannot reenter; fresh authenticated consumer exact cursor #89 only, no #88 publication. No automatic replay.
- A forged scalar sum receipt after real native admission: no dispatch, old and current unsent callbacks fail once, native waiting fenced; direct authorized original request still works.
- Original recorded pending SDK write normal, pre-cancel, cancel, before/after original record throw, provider-close, preflight cancel, true promote-lost ACK, true send-lost ACK; separate genuine twelve waiting recorded writes accepted and actual worker SIGKILL during partial socket prefix523,773B (pending8,915,158B), unknown once and exact original durable terminal records, no replay. No false claim that original pending or private frame alone already caused a write.

## Verification / reproducibility

Build locked native Kernel optimized and exact prior fixture worker/catalog as documented in earlier stages. `scripts/acceptance/native_runtime_baseline.py` remains unchanged.

- `cargo test --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1`: 33 tests including exact budget count/origin/ticket rejection, old admission bypass refusal, cancel and exact original promotion, stale key and expiry. Initial new unit's wrong window test registration kind was corrected to original kind2, preserved failed log; no production change.
- `python crates/talyx_kernel_waiting/tests/live_waiting_budget.py` and separate `--count`, `--fault`, `--loss`, `--recorded`: actual above proofs.
- Old unconfigured owned promotion FIFO/reentry, stop and three wrong/hidden preflight/true committed-lost ACK cases; all original authoritative classifications preserved. Fault cases may intentionally log original SDK background unavailable error.
- Old Stage88 receive budget actual aggregate/per-owner/forged receipt regressions (waiting budget off) pass.
- Established default Host/router/window/SDK/lifecycle 40 passed (7 prior documented exclusions), metadata/archive/security10 passed, locked optimized build and format check pass. Raw proof, source SHA, binary SHA and test status archived separately.

## Separate follow-up

Stage88 capacity receipt scan is O(owned sockets), and Stage89 snapshot verification scales with actual pending ticket count. The previous Stage86 speed comparison did not include either selected budget. Reuse the same serial 30s original SDK benchmark, fixed batching/outbound and workload, compare decoder+waiting OFF / receive only / both enabled, actual 2 vs4 authorized SDK owners (higher only if original allowed genuine identities), all paired raw blocks and exact emitted/received/missing/drained tick counts, process tree CPU/page/PSS and healthy tail. Verify protocol-legal maximum under chosen owner budget; 5/8MiB stress settings intentionally reject some protocol-legal frames and are not rollout settings, 1MiB reserve admits at most global budget/1MiB idle owners. No scalable or production gain claim from two points. Retired metadata retention remains separate.
