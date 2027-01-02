# Stage94 — native one-attempt retirement receipt and stopped-generation fence

**Status: explicit isolated Linux fixture only, OFF by default.** Not
terminal callback/socket proof, not durable crash receipt, not reclamation.
Preserves every exact old generation/tombstone, map/compact representation,
all original caps and separate used string-ID sets, all original Python
authorization/dispatch/body/ownership guards. No Market/provider/Chart
changes, real user data or deployment.

## Source and exact protocol

Stage92 measured an old native exact retired-slot preflight selecting **new
same-slot waiting work** (it was not committed; original Python completed
guard prevented stale stop). Stage93 retained all witnesses in exact
compact form. Stage94 adds separate optional actual native prevention
without weakening that guard.

Private unified, owned socket NativeWorkerFixture only:
`retirement_receipt=True` configures before first registry allocation; no
dynamic switch, no new auth/API or production flag. Native receipt table
indexed by previously allocated key (one fixed row per key), exact plan ID,
requested scope slot (0=origin-only), prepared and committed masks, phase.
Separate latest-generation vector indexed by stable slot stores exact most
recent **actually allocated original** module key, including pending/retired
new generation. Updated only after original native registry op2 succeeds,
not on arbitrary caller or route. For stopped provider scope nonzero slot,
prepare and commit require exact retired old key/slot, latest actual
generation still old, original current slot empty. A new generation that
subsequently retires cannot cause ABA by making current empty again. For
origin-only scope0 retain original retired-key wildcard behavior, no stopped
slot drain; legitimate delayed old-origin cleanup can still occur once.
Original per-ledger full before/after equality remains exact original plan
CAS, including ticket high-water and body charge facts, no duplicate core.

First **actual accepted** native prepare binds exact plan and receipt once.
Wrong foreign plan number refuses without altering owned legitimate plan.
An attempt with the exact owned plan number consumes its phase even if
wrong key/slot/mask, changed generation or existing full-state version
fails. Full/partial original commit semantics unchanged; exact actual
owned plan release requires matching active receipt and phase, then
drops original plan. Native full commit+free is only *unconfirmed* until
original Python has observed full exact commit and free ACKs, verified
all four original post-mirror checks, and passes exact one-time
`retirement_confirm`. Python independently reads back the native receipt
row to validate plan/key, scope, masks, retired slot and generation
(known current/old latest) rather than trusting scalar success. This is
before original mirror detach and callback delivery; phase7 means
the native mirror-evidence claim was received, **not** that caller saw
final acknowledgement or original callbacks/sockets are terminal.
No use of phase7 as a reclaim or resume permission. Confirmation can itself
have true ACK loss or corrupt view; original Python failure/poison and
unknown statuses preserved, no retry.

If original prepare result lost after actual accepted plan (hidden ID),
Python original failure additionally requests one exact fail-closed
`retirement_abandon` for the same active Prepared key+slot. It changes only
phase to attempted/blocked, never frees an owned plan, touches ledgers,
or blocks an unrelated endpoint. Even actual hidden plan ID cannot commit
after this; original Runtime teardown owns final release. Already attempted
or applied states cannot change by abandonment. If native prepare never
accepted a plan (e.g. unused promotion interlock), state0 remains and the
original Python completed/poison guard is still necessary on actual
failed coordination; neither state0 nor read-only diagnostic is permission
to create a native plan. The latest-generation stop fence applies even if
the old key has never attempted a retirement. No caller-authorized retry
from any ambiguous actual plan. No public route or raw plan pointer.

| phase | exact native meaning | no claim |
|--:|---|---|
|0|No actual accepted plan|Not permission or proof of old cleanup; original coordinator owns auth|
|1|Exact accepted prepared plan owned|No commit; real hidden ACK blocked by exact abandon|
|2|Attempted/refused or exact abandoned prepared plan owned|No second attempt; original plan retained until release/teardown|
|3|Full native commit applied, original plan still owned|No release ACK or callback proof|
|4|Native subset applied, original plan still owned|Not successful whole transaction|
|5|Full native commit and actual release, Host mirror claim absent|Commit or release ACK may have been lost; do not reissue|
|6|Incomplete/subset/refused/abandoned actual release|Retain exact witness; original domain poison/healthy subsets|
|7|Exact original mirror-evidence claim received, after full native commit+free|Observed original Host may have lost claim ACK/view; not final callback or socket receipt|

All states retain old exact identity and requested scope, bound plan ID and
masks. Fixed vector backing capacity reported 1,310,740B in actual isolated
fixture (16B×65,537 receipts + 4B×65,537 latest cells); extra memory
tradeoff, not whole process memory. No counter reset/widen, no deletion,
no reuse, nonprod default off.

## Actual acceptance (both map and compact selected receipt)

Measured exact source candidate `0d647dcef097bcd062bf933d75e265d0478bff80`
tree `abf9626de413dd934cb15980ee2ae519b996e2f2`, sealed binary source/digest
in archived manifest. Existing actual Host/SDK/window, no fake identity.

- Real pre-retired window key7 still has admitted original call/stream/event,
  phase0 before original coordinator; wrong-slot preflight refused, exact
  actual accepted plan phase1, wrong plan ID free/commit denied; original
  mirror-observed phase7 before genuine callback (one terminal cancelled),
  nested original duplicate close, direct old preflight and stale original
  caller denied; fresh authorized SDK works.
- Real pending old SDK key9/slot8/ticket4 stop. Test intentionally delays
  exact old socket native free only after original selector unregister and
  actual process gone. Full original mirror claim phase7 while old native
  fd/decoder budget **still owned**; this is direct proof phase7 is not
  socket-terminal. Genuine fresh same slot key10/ticket6 waiting; native
  old stopped-slot and origin-only preflight now rejected (not committed),
  original duplicate guard also preserved. Exact old free only, wrong owner
  fails, fresh actual work completes once.
- Real original pending SDK key8 intentionally delayed original coordinator
  with no old owned pending request; genuine registry retirement and old
  process/socket close, phase0. Fresh same-slot SDK key10 pending with
  actual queued work; old stopped preflight refused by latest guard despite
  phase0, legitimate original delayed origin-only cleanup once confirms
  scope0 and fresh pending ticket unaffected. Native Rust unit additionally
  allocates and retires a new generation before old prepared commit, making
  current empty again, and proves exact old stale stop refused.
- Real unused promotion staged frame prevents old unattempted window
  retirement preflight, phase0. Original cancellation of actual pending
  call before commit, no provider marker, valid next stream once; after
  exact promotion free original delayed old-origin coordinator confirms once.
- Actual partial preflight corrupt original call output: native commit mask13,
  phase6, one accepted call unknown, healthy original streams/events/waiting
  preserved and valid fresh stream succeeds. No whole receipt.
- True actual event-ledger ABA: actual second authenticated origin subscribes
  then unsubscribes during native prepare, live rows exactly unchanged,
  native high-water3→5; original exact full-state commit rejects (-1),
  phase6/committed0, implicated domains quarantine, accepted caller unknown
  once. No replay of old retirement.
- Actual hidden accepted prepare returns fake0: original exact abandonment
  phase2, owned plan not released, even exact known plan ID cannot commit,
  stale/foreign refused, original teardown, unknown once.
- Actual full native commit then lost ACK: phase5 after actual release,
  no Host claim, accepted caller unknown once.
- Actual full commit, original free not invoked (fault): phase3 with original
  plan still owned, teardown only; original unknown once.
- Actual native free executed then malformed ACK: phase5 full released,
  no Host claim; no repeat/false success.
- Actual native confirm executed then lost ACK: phase7 claim received at
  native, Python receipt fault quarantines, original caller unknown once.
- Forged positive confirm without native action: independent row sees
  phase5, original receipt fault quarantines. No false claim/second send.
- Actual confirmation then corrupt independent readback plan ID: native
  phase7 claim received but original Python detects identity mismatch,
  quarantine/unknown once. No replay or reclaim.

These are real old/fresh SDK/Host operations, actual native phase observations
and matching original auth/mirror/callback outcomes; intentionally
delayed coordinator/free and malformed ACK injections are clearly fixture
faults, not a claim of normal delays or normal unsafe behavior. First
harness failure misclassified its diagnostic wrong-slot probe as actual
coordinator acceptance, corrected only test filter and retained failure.
All 13 final cases pass in each representation; original old fixture
path remains without new flag.

## Full authentic capacity qualification

With compact retention+receipt selected, original Stage83/92/93 fixed-live
authenticated churn oracle unchanged: 65,528 actual retired windows in
batches of64, fixed five live endpoint generations / two stable slots /
two actual owned SDK sockets, one actual admitted held SDK call, 17 measured
intervals. At every interval independently read **every** actual retired
window receipt, confirm exact key, phase7, plan ID unique positive, actual
scope/retired slot0 with no latest module generation, masks15/15, plus exact
Python completed and original native inventory. Final interval all65,528
receipts and 65,528 distinct plan IDs. Original cumulative last key65,536,
next real bridge close1013, held accepted original SDK call completes once,
full original sockets/selector/Runtime destruction, new original Host
same selected mode recovers capacity and genuine SDK call succeeds.
Executed 2,176 genuine completed calls,1,088 finite streams and1,088
event subscriptions/publications; elapsed120.28s **descriptive only**.
Full receipt scan/diagnostic set adds memory and work; not a comparable
Host latency/PSS benchmark. Native exact receipt storage capacity noted
above, no whole-process cap or performance claim.

## Reproduction / next boundary

Exact prior sealed fixture binary paths and source hashes in archive
manifest, original Host/SDK synthetic authorized setup and Python
PYTHONPATH=./sdk:.:./crates/talyx_kernel_waiting/tests. Run original actual
receipt lifecycle with each representation, then selected compact full-cap:
```sh
cargo test --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
cargo build --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
python crates/talyx_kernel_waiting/tests/live_retirement_receipt.py
python crates/talyx_kernel_waiting/tests/live_retirement_receipt.py --compact
python crates/talyx_kernel_waiting/tests/live_retirement_receipt.py --compact --churn
```

Next coherent work: distinguish actual original callback completion/
failure/ambiguous delivery and exact old native socket ownership release
from already verified native/mirror receipt, including delayed original
callback/owner, nested close, async provider cancellation, lost ACK and
original final shutdown. This needs independently verified observations,
**not** ordinary `finally` or Python completed membership as proof.
Existing callback helpers can catch errors; a final scope clear alone
cannot prove successful delivery or external effect. Keep all tombstones
and caps, no true reclaim without separate complete terminal protocol,
no production/default change.

Final regressions: locked Rust 40 tests/build/fmt; actual Stage93 flag-off
original map and compact lifecycle both PASS; original actual selected
receipt in both representations reentrant stale/peer close + stopped-slot
callback, partial-mask corruption, true postcommit ACK loss, unused
promotion cancellation and genuine FIFO version ABA PASS. Original
unrelated default Host/SDK pytest 40 passed (same 7 existing exclusions),
additional original metadata/security 10 passed. Raw success/failure
statuses and original source/binary manifest archived.
