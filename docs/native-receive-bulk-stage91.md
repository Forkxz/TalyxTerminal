# Experimental receive receipt coalescing — Stage91

**Status:** qualified *private fixture-only*, not enabled (including in existing selected budget paths). No general throughput improvement or production rollout is justified. Market/providers, Chart and the default Python Host unchanged. Linux/Xvfb desktop benchmarking is unrelated to this SDK-only test; no Mac/Windows claim.

## Measured attribution and bounded boundary

Stage90 had found receive verification increased Host CPU/page. The exact Stage90 parent 747127fe59c4059570215fb1757d87f014a748ee now profiled with the existing real authenticated 300-page fixture. Profiler-on (including FFI wrapper timing) is attribution only: 2-owner receive/both `receive_budget_state` cumulative 0.567/0.605s, 4-owner 0.816/0.858s. About 10,300 receipts per 300 pages. Per-owner calls and whole runtime resource queries were substantial. The before-binary SHA-256 is in the archived manifest.

The optional `bulk_receive=True` only binds the private sealed Rust Runtime **scalar** ABI when an existing receive budget is configured. Same before/after actual recv/take, exact pending/consume/growth/no-growth and peer equality checks, independent original `_counts` and Stage86 peek status. No change to auth, routing, framing, cap/reserve, native ownership, retirement ordering, wait/body accounting, or outbound admission. Native independently derives capacity/charge from current owned sockets (including retired but not freed), then returns exact aggregate resource count, pending and capacity plus sorted rows of current generation key, pending, decoder len and capacity. No payload, queue descriptors or arbitrary pointers beyond bounded output storage. Python sizes the buffer using its **own** socket membership (max 65,536), demands exact length/status/count and every expected key in order, checks pending<=len<=capacity<=per-owner limit, independently sums actual rows, charge and pending, checks receipt aggregate and same limit. Rust validates exact output size and config. No caching, fallback or second source of execution. No change to `NativeSocket._receive_verified`. Old snapshot path remains default even within prior selected fixture. Logical capacity is not total process RSS.

On same candidate native binary, profiler-on paired 300-page attribution:

| owners | mode | old snapshot CPU s | bulk CPU s | old total native FFI calls | bulk |
|--:|---|--:|--:|--:|--:|
|2|receive|0.637|0.394|78,737|36,942|
|2|receive+waiting|0.560|0.363|77,548|36,649|
|4|receive|0.772|0.429|102,466|39,630|
|4|receive+waiting|0.737|0.474|101,490|40,180|

These instrumented CPU values cannot establish profiler-off throughput. Baseline modes here include native Runtime/outbound budget/Stage86 batching, **not** original Python/default.

## Formal paired qualification (profiler off)

Exact measurement source mirrored `e6513636b15e6e8f84f360c3f7e434cb9db4cde7`, tree `6e1ebf1702b1f461336bbf1978a5ca57a862e091`; candidate native library SHA-256 `3ded067ee05fe606e01825d7ca04aeebe450174b7faba70e58ff5579b1dde07e`. 24/24 actual serial 30s cases, 3 fresh-Host blocks per owner count (actual echo+consumer active; distinct authenticated quiet late/sample_ext added for 4). Latin rotation of modes each block, 2/4 block order 2b0,4b0,4b1,2b1,2b2,4b2. Original 10k-row six decimal-string page and actual SDK 20ms nominal ticks, exact work-end and bounded-drain trace; all runs used fixed 48MiB+1MiB outbound and receive64MiB / owner17MiB+64KiB+8 / headroom1MiB, and optional waiting72MiB / origin64MiB / ticket18MiB. Waiting queue is empty during ready-provider workload: this measures *idle waiting option*, not pending-byte performance. PSS summed across actual process tree, sampling outside tree, CPU first/last complete sample with same process identities. No literal cold OS-cache claim, no other benchmark/compiler intended. Small sample p99 descriptive, not SLA.

Median of three runs per mode; values below in old→bulk order. CPU ms/page, latencies ms, tree peak summed PSS MiB.

|owners|mode|pages/s|Host CPU|tree CPU|page p95/p99|joined tick p95/p99|PSS|
|--:|---|---|---|---|---|---|---|
|2|receive|125.741→123.274|2.557→2.554|8.667→8.849|10.839/15.000→11.374/16.430|6.361/10.229→6.858/13.604|180.399→180.451|
|2|both|128.703→128.994|2.480→2.394|8.444→8.447|12.033/17.404→10.870/15.186|6.874/11.314→6.065/9.026|181.016→180.439|
|4|receive|122.250→122.979|2.734→2.568|8.915→8.878|11.923/16.294→12.237/15.864|6.839/12.290→6.950/10.627|235.459→234.778|
|4|both|127.508→129.311|2.666→2.396|8.523→8.397|11.637/15.437→11.027/15.469|6.459/9.282→6.407/8.897|235.805→235.902|

Median of **within-block** paired deltas (not ratio of respective overall medians):

|owners|mode|throughput|Host CPU/page|tree CPU/page|page p99|tick p99|
|--:|---|---:|---:|---:|---:|---:|
|2|receive|-1.96%|-3.63%|+2.09%|+19.25%|+15.56%|
|2|both|+0.23%|-4.06%|+0.04%|-10.52%|-19.69%|
|4|receive|+0.60%|-6.05%|-0.41%|-7.60%|-13.53%|
|4|both|+1.41%|-10.12%|-1.48%|+0.21%|-4.15%|

Host CPU/page fell in all 12 pairs, but throughput increased only 6/12, and the two-owner receive-only tail worsened. Throughput pair deltas at 2 owners receive -1.96,-0.58,-2.28%; both +7.82,+0.23,-0.17%; at 4 receive -2.55,+0.60,+3.51%; both -3.51,+1.41,+8.78%. PSS roughly unchanged at each actual owner count (extra idle genuine workers explain count difference). This is evidence of a narrower Host bookkeeping CPU reduction, not a reliable end-to-end speedup. **Do not enable or make this path default.** No production threshold/scalability claim from two counts.

Actual 92,985 real pages; 34,067 exact emitted ticks, 34,060 by work end, 34,067 after bounded drain, missing/duplicates/reorder all zero. Raw per-run records and complete process samples in independently archived six blocks and summary. No Market/users or production data.

## Actual correctness gates

Rust locked release: 33 tests; existing receive unit now explicitly checks wrong output size, raw key inventory including retired-but-not-freed, and exact freed membership. Genuine selected Host/worker aggregate and per-owner pressure, cancel, SIGKILL, fresh generation and healthy peer. Seven fault cases inject actual post-read scalar receipt corruption (aggregate/count/foreign/duplicate/reordered/length/stale internally consistent pending) after the original Rust recv consumed actual bytes. The exact old generation closes before decode/dispatch, accepted caller unknown once, no event, fresh original worker and same peer healthy. Genuine max legal SDK header1MiB and body16MiB, near-limit cursor plus waiting body/cursor/copy18,872,324B, correct refund. No concurrent all-owners-max guarantee.

First candidate profile fixture launch failed before Host creation because the test-only helper did not forward the new option; test wiring fixed, raw failed attempt retained, not included in outcomes. The exact runtime source and binary were unchanged.

Regression commands (all private disposable original fixtures):
```
cargo test --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
cargo build --manifest-path crates/talyx_kernel_waiting/Cargo.toml --locked --release -j1
python crates/talyx_kernel_waiting/tests/live_receive_budget.py --bulk
python crates/talyx_kernel_waiting/tests/live_receive_budget.py --bulk --framing
python scripts/acceptance/native_resource_benchmark.py --bulk
# Source checkout and sealed libraries must match manifest. Export the fixture
# TALYX_* binary paths and PYTHONPATH=./sdk:.; see Stage90 and prior test docs.
python scripts/acceptance/native_runtime_baseline.py --owners 2 --profile --ffi-profile --modes resource-receive resource-receive-bulk resource-both resource-both-bulk --repeats 1 --out profile.json
# For N=2,4 and B=0,1,2, run serially in the aforementioned order.
python scripts/acceptance/native_runtime_baseline.py --owners N --sustained 30 --modes resource-receive resource-receive-bulk resource-both resource-both-bulk --start-run B --repeats 1 --out oN-bB.json
python scripts/acceptance/native_receive_bulk_summary.py . --out summary.json
```

Future: leave this opt-in off; qualify safer retirement metadata lifetime/reclamation and explicit uptime/cap tradeoff with real authenticated churn, while retaining stale retired keys required by outstanding plans and exact old socket/callback retirement. Widening the counter or deleting old records blindly is not safe. Do not duplicate Chart/Market code or hide any tail regression.

To rerun the Stage89 prior waiting resource gates with the exact same selected
bulk path (test-only wrapper, no change to production or old fixture defaults):
```sh
export PYTHONPATH="$PWD/sdk:$PWD:$PWD/crates/talyx_kernel_waiting/tests"
for mode in normal count loss fault recorded; do
  MODE="$mode" python - <<'PY'
import os,sys,runpy
from unittest.mock import patch
from host.native_worker_fixture import NativeWorkerFixture
original=NativeWorkerFixture.__init__
def configure(self,*args,**kwargs):
    if kwargs.get("receive_budget") is not None:kwargs["bulk_receive"]=True
    original(self,*args,**kwargs)
sys.argv=['live_waiting_budget.py']+([] if os.environ['MODE']=='normal' else ['--'+os.environ['MODE']])
with patch.object(NativeWorkerFixture,'__init__',configure):
    runpy.run_path('crates/talyx_kernel_waiting/tests/live_waiting_budget.py',run_name='__main__')
PY
done
python crates/talyx_kernel_waiting/tests/live_receive_budget.py --selected --framing
python crates/talyx_kernel_waiting/tests/live_receive_budget.py --framing
```

Observed prior default 40 passed (same 7 existing exclusions), separate 10
default metadata/security passed. Selected waiting pressure/count/expiry,
loss/fault, and recorded promotion all passed (including original durable
CallLog, 12 accepted writes and actual SIGKILL partial prefix 523,773 bytes,
8,915,158 pending, unknown once/no replay). Exact raw and failure status
archives accompany the report. Linux-only, no user files or provider claims.
