# Stage 63: actual Rust SDK worker launcher/reaper (disposable Linux only)

This is the first execution-owning component of the native Host
migration, separate from the read-only catalog binary. The original
Host's default Python launch path remains identical. No production
CLI/flag/environment switch or remote launch endpoint is added.

## Boundary

`host.native_worker_fixture.NativeWorkerFixture` hashes an explicit
local native executable and allocates **its own new private temporary
root**. It only binds once to exact generated data/user/official
directories, the repository platform root, MemorySecrets, loopback
fixture Host and allowed test module names. It refuses an existing/
foreign profile and does not permit Market, Chart or any real provider
worker. Only the original authenticated Host's recorded one-time
module launch, current interpreter, and fixed `-B -X utf8 -m
talyx_sdk.process` command can enter this selected path. Launch replay
or unsupported module is unavailable, never Python fallback.

Original Python Host still owns the existing one-time SDK hello
authentication/token, routing and endpoint admission, job/session
creation and original lifecycle/watch/backoff/start-stop/reload/
transaction rollback. The native wrapper receives its original
worker environment by inheritance and never reads or serializes it,
nor forwards any value to catalog IPC. It cannot be used as a generic
command runner. It checks the executable is the exact inherited
sealed memfd itself, verifies its real parent and its own session/
group leadership, and launches and waits for the real SDK child.
Original stdout/stderr are inherited; Host remains responsible for
redaction/log buffering. Normal exit code or signal is propagated
unchanged to the original Host. The actual authenticated SDK PID
is distinct from the wrapper's owned Job group PID.

A private CLOEXEC pipe binds a forked guardian to the wrapper. The
guardian deliberately remains a member of precisely that group
(while alive the group number cannot be reused), closes all stdio,
and signals **only its own group**, not any numeric external target,
if the pipe closes unexpectedly or at actual wrapper exit. Child
pre-exec also sets Linux parent-death KILL and rechecks parent and
group. Wrapper verifies parent identity before and after installing
its own parent-death handler. Guardian death while wrapper is
waiting drives fail-closed own-group KILL. Native wrapper acts as
subreaper, waits/reaps the actual SDK and any already-exited adopted
children. After the SDK was created the guardian is **always armed**
until wrapper exit; no racy `/proc` child-membership snapshot can
authorize disarming it. Only pre-SDK-spawn failure can disarm/reap
the guardian directly. Original Job still owns ordinary Host stop.

This is intentionally a fixture-only execution preview. There is no
promise to kill an intentionally detached/escaped process, no
generic external PID/group kill facility, no guarantee for multiple
simultaneous independent deaths (including both guardian and wrapper
before the original Host can act), no production init/reaper or
launch-cancellation stress qualification, no sandbox of arbitrary
module code, and no Mac/Windows Job Object migration. On actual
wrapper/Host abrupt death the kernel reparents stopped orphan
children; the test harness, not production Host, is a subreaper and
explicitly reaps only its own exact fixture identities. It does not
claim production init reaping behavior.

## Actual Linux acceptance

The locked native optimized crate builds; its acceptance is the real
Python/SDK integration below, not Rust unit mocks. In the actual
original authenticated Host and SDK worker (and direct original
default comparison):
- wrong SHA, foreign root, unsealed direct execution, wrong parent,
  non-owned group, extra argv, consumed launch replay and unsupported
  module refused without launching an unauthorized worker;
- real authenticated SDK identity, exact wrapper/worker/guardian
  session/PGID, actual sealed guardian executable, one private
  guardian pipe and no inheritance into the SDK, explicit original
  output delivered through the authenticated module log;
- seven distinct fault cases, each with a **real same-group
  TERM-resistant descendant**, observed fresh parent/descendant
  stdout, old exact status and all prior identities gone/reaped
  (including harness-adopted zombies), actual fresh authenticated
  restart, independent consumer and unrelated sentinel unaffected:
  SDK normal exit 0, normal exit 7, SDK TERM -15, SDK KILL -9,
  wrapper TERM -15, wrapper KILL -9, guardian KILL -9;
- original reload/group stop/normal Host shutdown and independent
  worker preservation; original installed fixture startup failure
  retried with exact code 3 and rolled back from 1.1.0 to 1.0.0 with
  preserved fixture note/version; allowlist refusal has no Python
  fallback or live endpoint;
- genuine separate original Host process SIGKILL after both native
  groups and a TERM-resistant descendant were observed alive; all
  seven exact owned process identities absent/reaped and unrelated
  sentinel unaffected.

No real profile, provider, business module, external process or
Mac/Windows was tested.

```sh
cd crates/talyx_worker_supervisor
cargo build --locked --release
cd ../..
# Also use the existing locked native catalog binary for imported
# fixture package helper; no catalog IPC carries worker env/token.
export PYTHONPATH="$PWD/sdk:$PWD"
export TALYX_NO_AUTO_LAUNCH=1
export TALYX_HOST_CATALOG_TEST_BINARY="$PWD/crates/talyx_host_catalog/target/release/talyx-host-catalog"
export TALYX_WORKER_SUPERVISOR_BINARY="$PWD/crates/talyx_worker_supervisor/target/release/talyx-worker-supervisor"
python -B crates/talyx_worker_supervisor/tests/live_worker.py
```

Next larger lifecycle boundary: original restart/stop orchestration
and asynchronous worker generation state, preserving existing Host
authorization and admission. Do not broaden this isolated launcher
to actual user/provider modules before cancellation, reaper and
platform acceptance.

One prior route-fixture observation could race the original asynchronous
stop: `_ready` marks the process failed before the scheduled stop has
cleared its endpoint. The fixture now waits for **both** failed state
and endpoint absence within the same existing 15-second deadline;
its final assertion is unchanged. Stage62 parent and this stage's
`_ready`, `_watch`, `_gone`, `_disconnected` and `stop` method
sources were compared exactly and are unchanged. No production
admission or stop rule is modified.

## Stage 64: native launch receipt/commit and cancellation-safe ownership

The fixture-only executor now writes one fixed **72-byte** versioned,
big-endian receipt to a separate inherited nonblocking private pipe,
closes it, then waits/reaps the actual SDK child as before. The
receipt contains only an independent opaque 16-byte launch generation,
actual parent/wrapper/SDK/guardian PIDs and their kernel start identities.
It does not contain a token, credential, module metadata, environment,
route, caller or payload. The receipt writer must be a write-only
nonblocking pipe, and is marked CLOEXEC; the guardian closes it
explicitly and the SDK cannot inherit it. Exact length, EOF, magic,
version, reserved bytes, generation and non-reused process identity
are required. Rust checks parent/group/session before emission.
Python independently verifies exact actual original Job/wrapper
PID, original parent, same-session/group SDK/guardian parentage and
start times, exact sealed wrapper/guardian inode and original
interpreter inode; no signal is issued using untrusted receipt PIDs.

The original one-time authenticated SDK hello is consumed only by
the original Supervisor. Selected early hello waits on its *own*
generation's admission event: no endpoint or provider-ready is
published until the independently verified receipt commits,
the original Host owns the process and Job, and the actual hello PID
matches the receipt's SDK PID. The original SDK may execute its
ordinary local startup in the disposable fixture before admission;
the gate prevents **Host endpoint/dispatch**, not a sandbox of SDK
code. Default Python path is unchanged.

A shielded provisional task owns actual spawn and staged Job before
commit. Stop/reload/caller cancellation revokes the original token
and this generation synchronously, fails queued calls without
dispatch, and waits a single cleanup task (original Job/guardian
scope only) for actual OS spawn delivery and cleanup. Provisional
output is drained/discarded safely, not admitted as a module endpoint.
Cancellation is returned after cleanup, not after just requesting a
stop. Wrong/missing receipt or wrong authenticated hello PID fails
closed without retrying that invalid generation or falling back to
Python. Committed generations retain original watch/stop/backoff and
endpoint policy. This does not introduce a production profile/CLI,
generic command runner, detached-process/init guarantee or complete
native Supervisor. Global interpreter shutdown/concurrent multiple
independent hardware/process faults and non-Linux remain unqualified.

Actual Linux original Host and fixed real SDK fixture verification:
- zero, truncated, oversized raw private pipe and the real
  five-second no-response receipt deadline refused;
- genuine early authenticated SDK hello and queued window call
  observed while acceptance of actual native receipt was deliberately
  delayed by the test boundary; no ready endpoint/call until exact
  commit and ordinary original SDK ready;
- actual caller cancellation **after real OS spawn but before Job
  delivery**, pending original stop cancellation at same boundary,
  actual original stop and reload before commit, each revoking
  original token and waiting exact group cleanup; no stale generation
  admission/dispatch, caller cancellation returned only after cleanup;
- seven actual spawned generations with corrupted receipt at receiver
  boundary: truncated, trailing, prior valid generation replay, wrong
  nonce, foreign sentinel PID, wrong start identity and reserved-byte
  corruption, all fail closed, no endpoint/retry, exact owned identities
  gone and unrelated sentinel alive;
- actual wrapper or guardian SIGKILL before receipt acceptance; both
  failed, no endpoint/retry, exact group gone; actual copied fixture
  SDK worker's hello transmitted original authenticated token but a
  wrong claimed PID, refused against independently observed SDK child;
- actual independent echo/consumer remained unchanged. Prior full
  native worker fixture (normal/signal exit, wrapper/guardian faults,
  TERM-resistant descendants, exact stdout, normal original stop/reload,
  actual Host SIGKILL and crash upgrade rollback) repeated with the
  receipt gate. Harness still reaps its own adopted stopped orphan
  identities; no production init reaping claim.

```sh
# Same build and environment as Stage63.
python -B crates/talyx_worker_supervisor/tests/live_receipt.py
python -B crates/talyx_worker_supervisor/tests/live_worker.py
```

Next isolated larger boundary: stateful native restart/backoff actor
that owns generation/timers, not launch authorization, while original
Host validates current process, stop/reload, one-time launch receipt
and ordinary endpoint/rollback authority. Do not broaden worker access.

## Stage 65: stateful native restart/backoff actor (separate fixture opt-in)

A separate sealed local `talyx-restart-controller` is now optionally
owned for the lifetime of the same disposable Linux fixture Host.
No production CLI, real profile, worker/provider access or generic
command facility. It runs in its own original Job/session, verifies
the exact sealed executable and actual parent, has only a minimal
environment and parent-death KILL. The fixed **56-byte** private
protocol contains sequence, opaque slot and current receipt
generation, operation and original elapsed time fact; replies carry
only those identifiers, status, failure count and delay. No SDK/
worker PID, token, credential, route, module name, body or private
environment data. The controller's own actual parent PID is supplied
only at bootstrap for ownership validation.

Native actor owns the state machine and **actual monotonic due
timer**, including independent slot scheduling, original strict
`elapsed > 30.0s` stable reset, failure budget of three, and
200/400/800ms waits (counts 0/1/2). It uses original Host's measured
elapsed fact, not an approximate native startup timestamp, and
Python independently checks expected count/eligibility. For the
selected path the Host does not use its old Python restart sleep.
Control reader queue 32, at most 256 slots/4096 distinct launch
generations, Host pending bound 64, exact sequence, fixed frames,
3s request/transport deadline and bounded due/cleanup. Tombstones
prevent retired-slot or generation replay. Mismatched shape/
identity, incorrect or prematurely delivered due, actor death and
timeout fail closed; no respawn/fallback. RETIRED atomically cancels
waiting due on the reader side. Queued controls cannot starve other
elapsed native timers. A due event is **not launch authorization**:
the original Host revalidates wanted/current process, actual
committed receipt/current generation and original fresh one-time
SDK token before starting another worker. Original stop/reload,
Job ownership, endpoint/auth/dispatch, and rollback remain
authoritative; cancellation/invalid provisional receipt retires
that generation. Unselected fixture/default Python behavior stays
unchanged, and no business-module provider or real profile is used.

Locked optimized Rust: 3 actor state/threshold/order/retirement
tests, both native binaries built. Actual Linux original Host and
real authenticated native SDK worker:
- malformed/truncated/sequence/nonfinite private input refused;
  normal EOF, real sealed actor parent/session/PGID and minimal
  environment confirmed;
- actual rapid crash exhaustion after native due **400.46ms,
  800.38ms**, then no fourth launch; actual >30s stable worker
  (30.208s) resets failure count to zero and native due **200.31ms**;
  two concurrent independent original SDK slots observed overlapping
  native due **400.33, 401.43ms**, fresh authenticated receipts;
- actual original stop during native pending 400ms wait cancels
  due; actual native true due delayed across old original reload/
  retirement is never used to launch old generation; new slot only
  after original reload; explicit native foreign-exit/retired-slot/
  generation-replay refusal;
- prior genuine cancellation after OS spawn before Job delivery
  also passes with actor registered and retired; actual crashing
  installed SDK exhausts native budget then original upgrade rolls
  1.1.0 back to 1.0.0 with exact prior note/version;
- native actor SIGKILL and SIGSTOP/3s timeout leave already-running
  actual authenticated workers unaffected; subsequent real SDK
  crash fails closed, no Python retry. Actual normal original Host
  close reaps actor and SDK groups; true separate Host SIGKILL
  stops/reaps actor, both SDK groups and a TERM-resistant same-group
  descendant; unrelated sentinel never affected.

No fixed latency SLA under arbitrary system load, production
init/reaping/detached-process/hardware/multiple concurrent fault
qualification or Mac/Windows acceptance is claimed. Stage63–64
fixture limits remain.

```sh
cd crates/talyx_worker_supervisor
cargo build --locked --release --bins
cd ../..
# Same fixture environment as Stage64, additionally:
export TALYX_RESTART_CONTROLLER_BINARY="$PWD/crates/talyx_worker_supervisor/target/release/talyx-restart-controller"
python -B crates/talyx_worker_supervisor/tests/live_restart.py
```

## Stage 66: scoped committed worker stop

Only the existing disposable Linux native fixture has a second pair of
private nonblocking control/ack pipes. The wrapper closes their inheritance
before spawning the official SDK child, and the guardian closes both.
After the original receipt is sent, a single native control thread accepts
only a 24-byte versioned stop request for its exact generation followed
by EOF. Wrong, partial, duplicated or foreign frames do not signal a
process. It rechecks the original parent/wrapper/SDK/guardian kernel
identities and its own session/group before ACK and SIGKILL of its own
group only. There is no generic PID, command or external route.

Original Host stop first clears wanted, revokes the original launch token
and retires the original restart actor generation. The original committed
owner (including the just-removed owner during original reload) must
match the exact process/Job/receipt before dispatch. No pending-launch or
restart policy is transferred. A native ACK is acceptance, not completion:
Host requires exact ACK and actual wrapper SIGKILL exit before recording
native-ack-and-exit. Missing/invalid ACK or deadline goes through original
already-authorized Job safety cleanup and is not native success. Watcher,
endpoint removal, original ordinary reload/rollback and guardian remain
authoritative. Private descriptors are closed on normal exit/failed
launch as well as stop. No new CLI/default/real profile or production
write/Market/Chart authority. This is not graceful TERM, general process
management, detached-process cleanup, simultaneous-fault or portability
qualification.

Run `tests/live_stop.py` with the same isolated original Host/native
binary environment as `tests/live_worker.py`. The fixture asserts the
actual authenticated SDK's original stop/reload/close, native receipt and
physical exit, exact in-group TERM-resistant child's reap, unchanged peer
and unrelated sentinel, stale/foreign/truncated/duplicate command refusal,
actual received ACK truncation/discard fault injection, and actual wrapper
SIGSTOP causing bounded native timeout and original cleanup.
