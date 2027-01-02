# Native migration performance checkpoint (Stage 85)

Measured January 2, 2027 (Linux cloud). **There is no demonstrated
whole-desktop acceleration.** The purpose of this checkpoint is to distinguish
measured performance from the amount of code migrated. No production behavior
changed. Market/provider implementations, standalone Chart and main remain
unchanged.

## Scope and exact baseline

- Shell implementation: `98678de01c4caac36a66f3fa6aa432747f16280e`
  (Stage84; original Python Host default and the explicitly selected native
  Runtime fixture). Shared Chart pin
  `693e876c82f1b8c85438c0e3f62ab059f747f140`; no duplicate Chart implementation.
- Main `4f0ef745dbf40682c6007dbd9a4f99c35f49404f` unchanged.
  The checked-out desktop, web, and installer/frontend.mjs source diff to
  that main is empty. The current original **default Python Host** is used
  on both sides (not a claim of a separate clean-main Host binary).
- Debian 13 x86-64 Linux 6.18.64, CPython 3.12.16, Rust 1.101.0, Node 24.24.
  Original Electron 35.7.5 exact official release zip SHA256
  `368d155a2189e1056d111d334b712779e77066fce1f5ab935b22c4ef544eaa29`.
  Original npm-lock frontend and installer-build procedure succeeded
  for the isolated Chart package, including exact original public
  Market/Developer types. Native optimized binary SHA256
  `26d4b4a92bac9f7b70ef15fab6e29d7e2239517a0506eb0d93706d495ec46e8f`
  (cold build 20m05s; build time is not launch time).
- Private authenticated Xvfb TCP display, 1280×800 screen, actual 1180×760
  window, software rendering, no external providers. The Python worker uses
  the hash-verified repository Windows wheel's pure Python files (excluding
  platform-native Windows libraries) for this Linux source fixture; this
  is not CPython 3.13 Mac/Windows packaged acceptance. Exact CPU model and
  cgroup quota unavailable in this environment. No OS page-cache flush.
- A: original actual Electron + default Python Host. Actual Electron
  launch failed before any window at
  `FATAL:process_singleton_posix.cc(294) Check failed: . socket() failed:
  Operation not permitted (1)`; DBus also denied. The actual original
  Host was ready, the official Electron checksum/build and original
  installer Chart frontend build succeeded. No browser substitution,
  sandbox bypass, or A latency/PSS result.
- B: actual native egui + same default Python Host, real original Chart
  worker and existing deterministic synthetic test Market worker. One
  saved Chart panel, deterministic bars; auxiliary Market capability
  status is unavailable ("Market: failed") for this reduced fixture.
  It is not a full terminal, Market adapter, or provider benchmark.
- C desktop: not measured. Current selected native Runtime fixture
  authorizes only known disposable SDK fixture modules, not official
  Chart/Market business workers. No widened allowlist or fabricated C.
  A separate real matched SDK IPC test below exercises native Runtime
  where the operation is genuinely supported.
- All measured operations use fresh synthetic profiles, no user profile,
  credentials, source retrieval, business write or account. Test
  initial state is created through the original authenticated Host
  and original Chart worker; actual test bar pushes only target the
  private synthetic test Market. During each measurement the saved
  workspace bytes and raw current/saved Chart DB rows were unchanged.
  Original observer release and original Host cleanup verified.

## Matched actual authenticated SDK IPC (16/16 completed)

Actual original authenticated window -> original consumer SDK -> original
echo SDK, 300 requests × 10,000 rows, concurrent original 20 ms tick
subscription. Fresh Host per run, five warming pages, then timed workload.
Four repeats/mode, rotated/reversed ordering, no compilation, GUI or
other benchmark concurrently. Default = no native fixture at all;
launcher = real native launcher only; Runtime = selected native owned
socket/registry/four ledgers/direct/promotion/recorded/module read path;
budget = same Runtime plus selected 48 MiB outbound reservation with
1 MiB owner headroom. No new capability or change in payload/authority.
All 300 results validated original row count; worker reported page/tick
latency, parent separately measured elapsed time and process-tree sample.
The original Host benchmark harness runs in the measured Host process;
sampler is outside, PSS sum includes actual workers/guardians, RSS sum
separately (RSS double-counts shared pages). CPU seconds measured between
first/last compatible samples within work, not exact full lifecycle CPU.

Median of four per-run values, ranges where shown:

| Mode | pages/s (range) | Page p50 / p95 / p99 ms | Tick p99 ms | Peak tree PSS MiB | Sum RSS MiB | Sampled work CPU s |
|---|---:|---:|---:|---:|---:|---:|
| Original default | 155.64 (140.34–169.38) | 5.832 / 9.667 / 13.391 | 30.798 | 179.77 | 204.02 | 2.045 |
| Native launcher only | 149.27 (143.19–166.04) | 6.098 / 9.310 / 14.578 | 22.387 | 181.10 | 207.02 | 2.135 |
| Selected Runtime | 155.44 (132.09–163.27) | 6.007 / 8.425 / 13.540 | 20.981 | 179.36 | 205.28 | 2.055 |
| Selected Runtime + budget | 146.24 (134.76–164.49) | 6.307 / 8.606 / 12.367 | 17.951 | 179.09 | 205.00 | 2.240 |

Per-run throughput (pages/s), original / launcher / Runtime / budget:

| Run | Original | Launcher | Runtime | Budget |
|---|---:|---:|---:|---:|
|0|145.07|143.19|163.27|134.76|
|1|166.21|166.04|150.12|164.49|
|2|140.34|150.50|160.76|146.03|
|3|169.38|148.04|132.09|146.46|

Launch-to-ready (Host + synthetic SDKs + five warmup pages; not a
desktop startup) median 2.905 / 3.023 / 3.070 / 2.942 s respectively.
Observed selected Runtime throughput -0.13% vs default, bounded budget
-6.04%; ranges overlap substantially. Selected Runtime page p95 -12.85%,
tick p99 -31.88%, budget tick p99 -41.71% as descriptive medians only;
tick p99 has few samples per ~2s run and wide variation, not an SLA,
causal claim or statistically established gain. Budget's purpose is
bounded resources and healthy peer isolation, not acceleration.
Median peak PSS differs by <1 MiB for Runtime vs default; process set
sizes differ (3 vs 7). No whole desktop RAM/CPU conclusion from this
IPC-only route. Raw per-run latencies and process-tree samples were
retained separately (IPC JSON SHA256
`42e6e259ca4b99a3d39f9c53d0c48a2fbdbcb9b9076c58681207e1b9eb58cf0e`).

## Actual Linux native B UI

Three first/warm pairs, then repeated three first/warm pairs after
adding a strict disposable child profile guard (actual rejected
non-disposable empty target untouched). Same measured native binary,
deterministic 120 bars/closings, same previously ready original Host per
first/warm pair, original workspace scope, actual XTEST clicks to inspect
and open the shared native Chart canvas. First populated frame requires
real original observer/subscriber plus actual candlestick colors in
reviewed plot ROI, verified by full native window capture. The earlier
pilot explicitly saw a connecting placeholder after subscriber arrival
and was excluded from timing; it motivated the visible paint criterion.
All 12 populated captures are byte-identical PNG SHA256
`8e6866f59cf5adc183a90e31e3ccc5f7bb5bf30c19945e3dc289b2de7e17be1f`.
No repaint/frame expectation is inferred solely from a Host response.

Combined six pairs: Host launch+synthetic workspace seed median 5.178 s
(range 4.582–6.522 s), separately from frontend. Native actual X11 window
visible median 0.336s first / 0.154s warm. Frontend launch to populated
sample median 1.511s first (1.445–1.551) / 1.426s warm (1.398–1.509).
First/warm refer to fresh application process on existing ready Host,
not flushed system cold boot. The first three pairs' median 1.491/1.438s;
exact guard rerun 1.530/1.402s. No original Electron value.

With incoming bars stopped, 300 physical XTEST pointer movements.
Then 300 genuine private original Market test-worker pushed closed bars
(50 in each of six independent trials) with exact scoped original
Chart stream. After each input, first significant actual plot pixel
change (reviewed ROI, XGetImage; 25 pixels >8/channel) measured from
before dispatch. Captures are sampled upper bounds, not GPU-present
timestamps. Polling p50 ~15.5 ms; sampler itself contributes overhead.
No undetected response within 2s on either sequence.

| Actual native B operation | n | p50 ms | p95 ms | p99 ms | Missed 2s |
|---|---:|---:|---:|---:|---:|
| Pointer |300|25.589|52.652|77.311|0|
| New closed bar |300|58.246|79.543|99.155|0|

The first set (n=150 each) pointer p50/p95/p99 25.611/51.248/61.177 ms,
bar 60.211/78.490/105.493 ms; exact repeat pointer
25.526/56.192/110.623, bar 57.307/80.518/99.155. Variability visible.
Per trial 30-bar genuine burst: 30 actual sends/acknowledgments each,
five trials had one distinct sampled visible change, one had two; all
six visually show `200 closed bars` and final close 118.3
(120 + 50 + 30). Actual final captures byte-identical SHA256
`960f01e3709a42ac1e0ef241d55b1c3f8ad0a35b67e1d98ee1efedcaeb329eff`.
This verifies the displayed canonical count and last close, not every
intermediate paint or hidden generation; observed paint coalescing
is not evidence of lost canonical bars.

Whole app+existing Host+SDK process tree (not graphics server Xvfb and
not measurement parent), median startup-period peak PSS 390.5 MiB first /
383.8 MiB warm; median summed RSS 469.6 / 462.9 MiB. CPU seconds over the sampled startup interval
median 1.30 / 1.135 s; actual warm full interactive sequence median peak
PSS 399.2 MiB, RSS sum 478.3 MiB, sampled CPU 23.11s. These are observed
bounded Linux fixture costs, not comparable to original Electron or
native Mac/Windows. Process-tree CPU samples include ongoing worker,
Host and renderer CPU, not exact complete lifecycle CPU.

## Reproduction

Use a disposable Linux source checkout. No user data, credential, account,
Market provider, or writable workspace path. Original desktop launch
requires an environment that actually supports Electron's normal Unix
process-singleton socket; if refused, record it and do not bypass.
A is presently a launch/visible readiness pilot only; full matched
A desktop benchmark remains blocked, C desktop requires an independently
qualified original business-worker Runtime path. Original Electron
should use normal supported desktop launch in a proper packaging test,
not a browser substitution.

1. Build exact locked `crates/talyx_worker_supervisor`,
   `crates/talyx_kernel_waiting`, `crates/talyx_host_catalog`, and
   `crates/talyx_native_shell` release (serial, stop compilation before
   measurements). Native Shell pins shared Chart automatically.
2. Existing fixture Python dependencies in an isolated environment;
   `PYTHONPATH=<checkout>/sdk:<checkout>`. Export exact release paths
   `TALYX_WORKER_SUPERVISOR_BINARY`,
   `TALYX_KERNEL_WAITING_LIBRARY`, `TALYX_HOST_CATALOG_TEST_BINARY`,
   `TALYX_NO_AUTO_LAUNCH=1`, `PYTHONDONTWRITEBYTECODE=1`. Run
   `python -B scripts/acceptance/native_runtime_baseline.py --out ipc.json --repeats 4`.
   This records raw per-page/tick/lag arrays, sample times, PSS/RSS, CPU.
3. For desktop: build exact desktop npm lock (`npm ci; npm run build`),
   original web locked deps, and original installer frontend into a
   **separate export**. For this one-panel fixture export from exact
   commit `web modules/chart modules/market/public modules/developer/public
   sdk vocabulary contracts installer/frontend.mjs`; copy the installer
   script into the exported web directory and link only the separately
   installed exact npm node_modules, then `node frontend.mjs` there.
   This modifies only exported Chart manifest to installed entry.
   Use official Electron 35.7.5 release/its official checksum.
4. Start owner-private Xvfb TCP display with xauth in same job as
   driver, software Mesa, dimensions 1280×800×24. Set DISPLAY/XAUTHORITY
   and LIBGL_ALWAYS_SOFTWARE. On Linux source-only fixture the original
   pure PyneCore worker files from repository hash-verified 8talyx
   wheel may be used for this common fixture (no Windows .pyd/.dll/.so).
   No user desktop or data. Pick one minute anchor
   `int(time.time()//60)*60000`, shared by all trials. Driver takes
   `--package <private-export> --anchor <ms> --out <new-output>
   --electron <actual-Electron> --native <native-release> --mode A|B`.
   A records actual baseline launch/DOM readiness or failure.
   B pilot generates real inspected-button screenshot; inspect its plot
   and button physically, then add
   `--measure --repeats 3 --samples 50 --roi 40 366 1015 280
   --button-roi 202 303 130 25 --inspect-template <pilot>/B-0-inspect.png
   --min-candle-pixels 300` for the exact captured geometry/theme.
   Revalidate ROI for different geometry rather than assuming.
5. Inspect actual source/Host status, all images and raw measurements.
   Preserve failures and missing metrics, no selective omission. Don’t
   compare cold compiler-loaded pilots. Run same feature-equivalent
   actual A/B and B/C independently when supported, including real
   Mac/Windows acceptance before distribution.

## Next priority

Measure and profile real bottlenecks (Python↔Rust mirrors, per-message
allocation/serialization, original SDK object validation and UI
transport cadence) before promising speedup. Resource caps still need
decoder/Python waiting and retention qualification; do not widen
selected fixture scope to force a comparison. Preserve the original
protocol, authorization, lifecycle, saved data and optional modes;
Market/providers remain unchanged, shared Chart alone owns Chart core.
