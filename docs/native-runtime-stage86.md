# Stage86: measured Runtime CPU attribution and optional read-status batching

**Not a general desktop acceleration claim.** Stage85 could not measure the
original Electron desktop in this cloud environment. Stage86 focuses on
the actual original authenticated SDK path with the same isolated
synthetic workload. No Market/provider, Chart, main, desktop or user
profile changes. The original Python default and every prior explicitly
selected Runtime configuration remain unchanged; the new option is off.

## Exact baseline, method and evidence

- Parent `a41851784a93fb1e187f33126acd3278210f835f` (Stage85).
  Baseline Rust Runtime artifact SHA256
  `a4d7d04b9532c1ad0026e16208c1d34e1fff8ab8789cbb5972d46bb468be0587`
  rebuilt byte-identically after cloud reset, Rust 1.101.0. Candidate
  optimized library SHA256
  `acf94967a3400e32dc0ec97448e97f6baf39b30480f2de7b98486e17f5759b03`.
  Same original SDK echo/consumer modules copied into fresh private
  NativeWorkerFixture, 10,000 decimal-string column rows per page,
  original authenticated window -> consumer SDK -> echo SDK, existing
  original 20ms tick subscription. No third-party provider calls.
- `--profile` uses cProfile with thread CPU-time timer in actual
  Host and both original owned SDK main threads. Read-only profiling
  start/stop actions added only to copied fixture declarations; same
  300 page loop. Profiled throughput is not a speed comparison. Extra
  `--ffi-profile` adds per-function ctypes wrapper CPU timers and counts
  for the already bound sealed native library, without reading arguments,
  bodies, caller data or credentials. This adds overhead; attribution
  only, not an uninstrumented performance metric. Cumulative times overlap;
  use self times, do not sum cumulative time.
- An initial cloud reset lost raw early pilot; restored exact toolchain,
  source checkpoint and verified baseline binary. A separate command
  status mismatch then reported exit1 after 8 successful CPU-only
  records even though original files later advanced to full PASS.
  Restarted work overlapped part of that execution; the first eight
  original CPU-only records (2/mode before overlap) are used below.
  All overlapped profiler-off premeasurements are discarded, not used
  to infer gains. Original continuation and partial failure records
  retained. Clean final old/new comparison on the exact same candidate
  binary, in one mode at a time, no compiler or other benchmark.
- Profiler-off: four independent 300-page paired blocks, then three
  counterbalanced paired sustained blocks with each mode doing the
  same original page loop for approximately 30 seconds. Both old/new
  old fixture and candidate fixture configuration have the same queue
  settings: original per-socket 32 MiB/4096 frames and 65,536 cumulative
  registry lifetime; either no total budget or exactly 48 MiB total/
  1 MiB owner reserve. One configuration bit differs. Per-block raw
  JSON including actual order, launch/mode, completed pages, individual
  latency and CPU/PSS samples archived after each complete block.
- Sustained test adds only copied fixture tick telemetry. The existing
  original tick handler installs a wrapper on its **actual** SDK process
  instance, logging successful original `writer.write` returns for
  the exact known synthetic subscription, not a scheduled or invented
  tick count. The consumer's original iterator logs actual receive
  sequence and original source timestamp. Join by exact `n,sentAt`
  in work interval, wait 0.2s after work then original trace calls,
  report received by work end vs after this bounded drain + calls.
  First telemetry pilot failed because imported SDK class was not the
  actual `python -m` class; corrected actual instance observation and
  short three-mode pilot PASS. No data value is used outside this
  synthetic test.

## Actual CPU-path profile

Non-overlapping restored CPU-only self totals (median two runs/mode,
CPU thread seconds per 300-page workload, profiling instrumentation
overhead included):

| Configuration | Host | Echo SDK | Consumer SDK |
|---|---:|---:|---:|
| Original Python default |0.4465|0.8355|0.9840|
| Native launcher only |0.4105|0.7650|0.9501|
| Native Runtime |0.9784|0.8096|1.0082|
| Runtime + total budget |1.0580|0.8107|1.0280|

Consumer `orjson.loads` self ~0.546–0.566s, echo Pydantic
`validate_python` ~0.346–0.369s and `orjson.dumps` ~0.177–0.189s.
These are already native library work, not Python code that magically
disappears by rewriting a wrapper. SDK work dominates original.
The selected actual Host overhead is concentrated in native socket
read/ABI calls: `NativeSocket._native` self .225/.229s (includes C
call), `_counts` .052/.060s, `read_frame` .073/.073s, selected
`budget_state` .037s. Original authorise/resolve each <.004s, selected
dispatch self .017s. Do not weaken authorization/schema validation
based on the profile.

Narrow experiment: one explicit `batched_read_status=True` only on
already selected owned-socket disposable NativeWorkerFixture.
`talyx_runtime_socket_peek_counts` combines the existing exact generation
lookup, existing socket peek and existing counts into one typed
five-scalar receipt. It does not recv/take/pump, change body or framing,
cache a result, change FIFO/queue caps, or remove original independent
Python bounds and post-take consumption validation. On incomplete read
lengths must be zero; publish receipt only when both existing native
queries succeed. Original separate and unselected owned paths still
use the existing functions. New ABI checked only when explicitly
selected, invalid or missing ABI fails closed. No new external route,
new operation, Market/Chart/provider code, or production mode.

Paired instrumented actual function counts (one 300-page block,
normal variation in actual ticks/fragmentation; no timing claim):

| Crossings | Old Runtime | Combined | Old + budget | Combined + budget |
|---|---:|---:|---:|---:|
| All wrapped native calls |23,921|18,746|31,521|26,033|
| Separate peek |5,104|0|5,121|0|
| Combined peek/counts |0|5,088|0|5,097|
| Separate counts (incl independent after-take) |7,839|2,719|7,892|2,727|
| recv |4,375|4,366|4,375|4,372|
| take |729|722|746|725|
| pump |1,277|1,275|1,279|1,277|

Total measured crossings reduced 21.63% / 17.41% respectively.
Actual combined receipt still performs both native checks. Do not
infer end-to-end speed from crossing counts, or compare instrumented
FFI CPU time to uninstrumented Host CPU.

## Profiler-off paired results (no default change)

Old/new pages/s and percentage within the same block. Host CPU/page
is sampled original Host process user+sys seconds delta divided by
completed pages, expressed ms/page. Whole-tree CPU/page includes
actual owned workers/guardian; sample interval bounded to complete
stable process identity set, not all lifecycle CPU.

### 300-page workload, four independent blocks (16/16)

| Block | No budget old -> combined | Paired change | Budget old -> combined | Paired change |
|---|---:|---:|---:|---:|
|0|143.24 -> 136.60|-4.64%|132.15 -> 127.87|-3.24%|
|1|128.31 -> 135.74|+5.79%|160.04 -> 176.78|+10.46%|
|2|118.49 -> 158.88|+34.09%|125.20 -> 146.62|+17.11%|
|3|149.37 -> 146.31|-2.05%|140.53 -> 118.13|-15.94%|

Median paired throughput +1.87% / +3.61%, both only 2/4 wins. Median
paired Host CPU/page -4.76% / -5.76%; whole-tree CPU/page -1.01% /
-5.60%. Large variation. Separate unpaired medians 135.776 -> 141.453
and 136.343 -> 137.245 pages/s; median sampled Host CPU/page
2.000 -> 1.833 ms and 2.050 -> 2.067 ms. Don't present these as a
definitive speed improvement.

### Sustained real ~30s workload, three blocks (12/12)

| Block | No budget old -> combined | Paired change | Budget old -> combined | Paired change |
|---|---:|---:|---:|---:|
|0|108.649 -> 120.603|+11.00%|118.643 -> 137.390|+15.80%|
|1 (reverse order)|156.355 -> 137.319|-12.17%|138.469 -> 155.428|+12.25%|
|2 (counterbalanced)|139.507 -> 153.355|+9.93%|133.885 -> 141.329|+5.56%|

| Mode | Median pages/s | Host CPU ms/page | Tree CPU ms/page | Page p99 ms | Exact matched tick p99 ms | Peak PSS MiB |
|---|---:|---:|---:|---:|---:|---:|
| Runtime |139.507|1.856|7.765|14.365|8.466|178.005|
| Combined |137.319|1.858|7.916|16.520|8.871|177.915|
| Runtime + budget |133.885|2.031|8.089|15.780|9.128|177.783|
| Combined + budget |141.329|1.889|7.687|13.970|9.464|178.461|

Paired no-budget throughput median +9.93%, but one regression -12.17%
and the **unpaired medians actually fall** 139.51 -> 137.32. Paired
Host CPU/page -12.24% (individual -12.24/+15.18/-12.67%); whole tree
-9.21% median (mixed). No universal no-budget performance improvement.
Budget wins all three: paired throughput +15.80/+12.25/+5.56%,
median +12.25%; unpaired medians 133.885 -> 141.329 (+5.56%).
Budget Host CPU/page individual -18.24/-15.80/-7.00%, paired median
-15.80%; whole-tree CPU/page -11.44% paired median, all three improved.
Page p99 paired budget median -13.97% but exact tick p99 +1.08%;
tick tail is not uniformly improved. These are descriptive exploratory
observations (n=3, one environment), not statistical certainty or SLA.
Only the explicitly optional fixture mode is retained for subsequent
qualification; not enabled by default, no generalized production gain.

Actual sustained tick counts (emitted = successful original SDK
writer.write, received = matched actual consumer iterator after bounded
drain; duplicates/reordering zero in every run):

| Block | Old | Combined | Old budget | Combined budget |
|---|---:|---:|---:|---:|
|0|1404/1404|1413/1413|1408/1408|1423/1423|
|1|1428/1428|1416/1416|1425/1425|1429/1429|
|2|1425/1425|1426/1426|1419/1419|1428/1428|

49,251 actual completed pages; 17,044 emitted/received after drain,
17,039 by work end; remaining five arrived by bounded drain and trace
calls. No missing tick after drain, no duplicate or reordering.
Original sequence/timestamp retained; no new tick subscription,
no claim that the SDK produced an exactly scheduled 1500 ticks per
30s. Echo and consumer actual processes, not fake native data.

## Functional proof and reproduction

30 locked optimized Rust Kernel tests, including actual TCP fragmented
prefix/outbound queued wire counts, combined receipt equivalent to
existing peek/counts and independent post-take consumption, malformed
and foreign/retired generation refusal. Genuine selected original SDK
same fd inode /49 kernel-buffered post-hello bytes, exact opaque
fragment/coalesced events and cursor, 24 ×1MiB slow peer drain,
oversize/head/body/malformed JSON/truncated/EOF restart, per-socket
overflow, actual cancellation/close, three forged combined scalar
receipts fail closed (length, consume count, queued range), exact
old endpoint uncertainty once and fresh generation/healthy peer.
Original direct/waiting authorized READ and denial. Stage84 aggregate
48/64MiB actual pressure, recorded before-CallLog/legacy raw refusal,
staged reservation+abort+transfer, pending and raw result/event
terminal/other-peer correctness all PASS with combined option.
No production activation or changes to permission, queue/drop/write
authority policy.

Reproducible using same original Stage85 source benchmark toolchain;
build only locked `talyx_kernel_waiting`, `talyx_worker_supervisor`,
`talyx_host_catalog` release. Export their existing fixture binary
paths and original SDK checkout on PYTHONPATH. Stop all compilers and
other benchmark jobs. Original baseline 300-page default modes:
`python -B scripts/acceptance/native_runtime_baseline.py --out baseline.json --repeats 4`.
Separate attribution: add `--profile`, optionally
`--ffi-profile` (profiler overhead; don't compare throughput).
One clean paired block:
`python -B scripts/acceptance/native_runtime_baseline.py --out paired.json --start-run 0 --repeats 1 --modes runtime runtime-batched runtime-budget runtime-budget-batched`.
For long mode add `--sustained 30` with profiler off. Pair 0 modes
as above, pair 1 `--start-run 1 --modes runtime-budget-batched runtime runtime-batched runtime-budget`
(actual reverse), pair 2 `--start-run 2 --modes runtime-budget runtime-budget-batched runtime-batched runtime`.
Wait for actual process exit and terminal PASS before next block,
save exact settings/artifact digest/raw logs after each. Do not launch
duplicate on ambiguous tool status; verify actual file/session
progress first. Sample CPU/page only within matching complete process
identities and actual measurement interval. End-to-end performance
requires same workload and same budget flags.

## Next priority

SDK validation/JSON conversion was the largest end-to-end CPU in this
fixture, and existing Pydantic-core/orjson are already native. Do not
skip strict validation, safe integer/nonfinite checks, original
declared-type and original JSON representation. A next substantial
step is to profile exact SDK output validation and bytes conversion,
and evaluate a separately selected Rust SDK typed/immutable-column
transfer boundary using existing original `Codec` / `wire` contract
as oracle, preserving existing Python/TS interoperability and existing
Market/provider wire paths unchanged. This is separate from the
remaining decoder/Python waiting and metadata lifetime resource
qualification. Mac/Windows and genuine Electron-vs-egui whole-app
comparison unavailable. No claim that changing language alone
guarantees acceleration.
