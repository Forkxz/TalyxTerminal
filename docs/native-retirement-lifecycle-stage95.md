# Stage95 — exact local retirement callback and owned-socket observations

**Explicit isolated Linux fixture only, OFF. Not a terminal receipt,
not remote delivery or execution-success proof, not reclamation.**
All original Stage94 retirement/mirror receipt and latest-generation
fence, map/compact, all tombstones, used IDs and caps remain. No Market/
provider/Chart or production Python/default authority change, no real
user profile. No unrelated performance/churn benchmark in this stage.

## Audit: every original branch is not proof of delivery

The old Stage94 mirror receipt is generated before original mirror detach
and callback delivery. Original NativeRetirement.finish only clears
closing-slot scope in finally; it cannot certify a callback or network.
The actual original local effects are:

| Existing original branch | Trustworthy local observation | Not evidence of |
|---|---|---|
| WindowEndpoint.deliver queues bytes in original outgoing queue; pump separately awaits WebSocket send | Original exact local enqueue returned | Actual remote window reception/processing |
| ModuleEndpoint.deliver calls selected NativeSocket enqueue/pump or original writer.write when not closing; silent no-op when closing | Original exact local writer action returned, or explicit closing skip | All bytes sent/consumed or provider operation effect |
| InternalEndpoint.deliver finds and settles exact pending Future, or skips missing/done | Actual local Future result/exception assigned, or explicit skip | Awaiter consumption or remote operation success |
| PlatformEndpoint.deliver creates original task or requests cancellation, skips absent task | Local task scheduled / cancel request accepted or explicit skip | Actual async task completion/cancellation |
| Retired call provider loss error to origin or origin loss cancel to provider | Exact local branch + actual original on_end returned/raised/absent; original unknown/cancelled preserved | Remote delivery, effect outcome or durable CallLog |
| Unsent provisional / attempted recorded paths | Original not_started/unknown and exact local callback attempt if full-mask eligible, attempted uncertain | Previously unqueued becoming effect-free by assertion, or recorded save/durable completion |
| Original _ended marks once before invoking on_end, then recorded reconciliation in finally | Actual original synchronous on_end invocation return/exception, absent/missing tracked separately | Arbitrary callback's asynchronous side effects, durable reconciliation or remote success |
| _native_failure, _native_end_uncertain and stream/event failure helpers may suppress exceptions | Explicit local delivery/callback fault; once original terminal guard, no retry | Successful terminal just because outer helper returned |
| Original stream end may need prior ACK then terminal send; cancel/cleanup may skip if not sent, already cleared or exact provider not current | Actually invoked local branch(s) vs explicit skip, no repeated cleanup | Remote unsubscribe/end/cancellation receipt |
| Waiting provider stop uses original failure closure (local error then optional original on_end); waiting origin removal and event removal are silent | Exact original attempted not_started callback scope; count original silent detach/event terminal flags | An outbound callback for intentionally silent items |
| Poison delivery / partial or unverified native commit/free/confirm | Original partial/unknown statuses retained, **not eligible** for local-delivery receipt | Successful local aggregate or a terminal receipt |

No valid original retirement path in these fixtures produced an external
execution failed status as opposed to unknown/not_started/cancelled;
actual thrown callback is independently observed as uncertain. The code
preserves original failed execution enum if actually present, not
manufactured. None of the native evidence means provider effects succeeded.
Original callbacks still handled once with same ordering, error payload
and exception behavior.

## Exact selected mechanism

Separate explicit private retirement_lifecycle=True requires existing
retirement_receipt + unified & owned socket fixture. Configured before any
registry allocation, no public route. Native lifecycle table captures
the original five exact output counts from actual accepted native plan:
waiting-origin silent, stopped-provider waiting, calls, streams, events
silent. New begin requires exact old Stage94 plan ID with received mirror
claim, exact native expected counts, one time only. Original Python only
requests begin **after** actual full commit/free/mirror claim ACK and
independent identity view checks, original mirror detach and no poison.
Counts verified against actual original detached result. Partial, hidden,
mismatched or ambiguous earlier receipt never begins local delivery
observation; actual socket local ownership facts remain independent.

Python scopes each actual original callback with exact original subject
(underlying call/subscription object or opaque exact waiting-failure
token). Synchronous owner-thread-local probe binds exact endpoint and envelope **object**
identity for the actual original deliver invocation; concrete original
branch records only accepted-local or explicit skip, or original exception
observed, no body/private values passed to Rust. Missing/duplicated/
unobserved probe, async-return/throw/missing expected callback, and
attempted recorded ambiguity conservatively uncertain.
Actual original synchronous on_end return vs uncertain/missing expected
vs no on_end observed/required counted separately. Waiting failure token
avoids self-referential closure/item retention. Exact selected object
and invocation are observed, not a claim of arbitrary callback identity
snapshot or durable per-ticket effect. Nested original retirement uses independent scoped observations with
explicit save/restore; unrelated reentrant work not attributed. Crucially
no ContextVar is copied into a real later asyncio task scheduled by on_end;
actual fixture verifies the later task sees no retired-subject observer.
Observer calls original helper once, never retries on error. Normal
finish from actual original successful control flow (else), exception
from explicit exception path, **not** inferred from finally.

Native aggregate finish bound exact same old plan, original expected
counts and typed observed counts, classifies local-accounting-complete
versus uncertain/partial/missing; local accepted, explicit skip and
uncertain separate, original unknown/not_started/failed and
cancelled scalar observation counts separate, no result/body/route data
crosses this ABI. Original callbacks still authoritative; no
per-ticket remote proof. Counts validated independently against native
original plan and Python's exact result. One-time finish, independent
native view validates phase, exact key/plan/count/outcome, no false
positive based on scalar return alone. True ACK loss, forged positive
or corrupt view mark monotonic separate observation fault; no replay
or extra dispatch, and no original callback status change. New local
observation fault does not poison previously healthy original ledgers.
If an observation fault mark itself cannot be delivered, Python retains
the fault count; no terminal/reclaim permission exists regardless.

Socket evidence independent: actual native adoption records exact original
generation, native free drops exact existing TcpStream owner then records
actual drop. Original NativeSocket.close removes selector registrations
and clears handle before runtime free. Selected Python validates exact
old conn object, cleared handle and selector flags, original actual free
ACK and independent native owner count; then original Python socket map
deletion. Only after that optionally claim actual exact local release
when native view confirms dropped owner and no native socket exists,
independent readback after actual claim. New claim fault doesn't reload/
retry physical free or delete another owner. A true original free failure
still fails closed according to original semantics (no attempted
automatic repair of an ambiguous map/owner). Socket phase0 means no
observed native adoption, not proof of no external socket. Local drop or
claim may occur before/after mirror receipt and callback observations.
No FD contents, user data or transfer authority. No global reclaim or
expanded cap.

| delivery phase | observation meaning |
|--:|---|
|0|No eligible/accepted observation begin (including prior ambiguous/partial)|
|1|Exact native local observation begin, finish absent or unverified|
|2|Native local accounting count complete, all scoped outcomes observed without uncertain, may include explicit skip; not remote success|
|3|Native local observation incomplete/uncertain (even if all counts observed)|
|fault bit1|Python evidence response/view failure, never consider affirmative regardless of phase|

| socket phase | observation meaning |
|--:|---|
|0|No native adoption observed|
|1|Exact adopted owner still native-owned|
|2|Actual native drop executed; no verified original Host claim observed|
|3|Exact original Host's local drop claim received|
|fault bit2|Local release evidence uncertainty, even phase3 cannot establish final Host observation|

Table actual backing capacity 2,883,628B, plus existing prior receipt/
retention allocations; no total memory or performance claim, explicit
tradeoff and remains off. No cap changes, deletion or true reclaim.
Ordinary original default paths retain original outcomes; local probe
functions are no-ops without the scoped selected observation, no claim
of zero unmeasured default CPU overhead.

## Actual final gates

Initial measured candidate 3a2767d2a64906b751d1cd776db171fc15506fe3,
tree a1a136ca59eb00a7a6024124f777bca95a793dd7, preceded the bounded
synchronous thread-local observer correction. The unchanged sealed native
binary and final exact Python source reran both fixture variants, including
the later asyncio task isolation check. Exact final source/binary manifest
and initial/final raw logs archived. 13 genuine original Host/SDK/window cases each
map and compact receipt (26 total), with real old/fresh processes.
Test-only deliberate fault/delay distinguished from normal path.

- Original window A nested close B in genuine on_end; real held calls
  cancelled unknown once, actual stream unsubscribe, silent old-origin
  waiting/event detach. A exact counts [1,0,1,1,1], local
  accepted/skipped/uncertain [2,0,0], original callback returned/uncertain/
  none [1,0,1]; B counts [0,0,1,0,0], local [1,0,0],
  callback [1,0,0]. Genuine nested duplicate guard + unrelated fresh
  authenticated SDK work once. Explicit fixture closing-writer skip
  records A [0,2,0], B [0,1,0] not fake acceptance, same cancelled/
  unknown states; healthy work after writer restored. First test
  correctly refused unrelated work while injected writer-closing active,
  only fixture subsequently sends after restore; initial failure retained.
- Original stopped pending SDK key9, genuine waiting failure callback
  not_started return, observed [0,1,0,1,0] exact original expected
  (waiting+platform stream cleanup), original callback [1,0,1],
  receipt phase2 local complete while exact old fd still phase1 owing
  intentional delay after selector unregistration. New pending same
  slot key10 and fresh actual ticket unaffected; exact old owner free
  only, old fd phase3 actual local claim, same plan and callback counts
  unchanged. No claim that old local receipts imply remote completion.
- Genuine original provider SIGKILL, actual window received original
  unknown error and stream end, on_end returned once. Local observed
  counts [0,0,1,3,0], local [4,0,0], original callback [1,0,3],
  unknown execution observations3; old socket actual drop claim3.
  Actual callback raises after one invocation -> phase3 local [3,0,1],
  callback [0,1,3], original caller unknown once. Forged local deliver
  return without actual concrete branch -> phase3 local [3,0,1] despite
  on_end returned [1,0,3], no false local acceptance or replay.
- Fake positive begin (actual native phase0), fake positive finish
  (phase1), true local finish then lost ACK (phase2), corrupt actual
  finish view (phase2): independent readback flags fault1, original
  actual error/on_end/stream once unchanged; fresh actual SDK work.
- True actual old native owner drop, fake positive socket claim leaves
  phase2/fault2; true actual claim then ACK loss phase3/fault2. Original
  physical old drop and fresh work preserved, no second free/callback
  or claim on fault. Original prior Stage94 mirror confirm ACK loss
  (actual phase7 received but Host unverified) never enables local
  callback evidence (delivery0, zero observed), actual socket claim
  independent, original already-admitted caller unknown once and prior
  participating domain quarantine preserved.

Native unit gates also check exact mirror/plan/count identity, wrong
counts, one-time begin/finish, unknown callback summary, local evidence
phase2 while actual native module socket still owned, actual exact
socket free/claim and foreign key/refusal/fault. No actual full terminal
proof from these local facts, no true reclaim.
