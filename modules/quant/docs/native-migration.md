# Quant native migration — independent module
Baseline: TalyxTerminal main `4f0ef745dbf40682c6007dbd9a4f99c35f49404f`.
Native crate: `crates/talyx_quant_native`, package `talyx-quant-native`.
Quant alone owns the native Quant views and domain/controller. Shell owns Dock,
Host/session/permission/persistence orchestration; Market and Chart remain
independent. No module protocol or original Python/TypeScript entrypoint is replaced
by this workbench migration. Existing `talyx_quant_engine` is already the Rust strategy
execution engine behind the original Python bridge (PyO3)—keep using the original
worker; do not create a second order matcher/backtest engine.

## Feature inventory and migration order

| Component in original Quant | Native migration status |
|---|---|
| QuantShell / Home, workspace-scoped directory, search, kind/folder filters, presets, creation and navigation | Native controller and egui view; original authoritative public actions and private home/adopt routes |
| Versioned project object operations (rename, move, copy, delete, formula, data/parameter settings) | Native using expectedVersion + expectedProjectDigest; unchanged worker/validation/store; unsupported complex editors use original compatibility |
| Signal / Allocation / Strategy setup, underlying data/material plan, formula/code validation | Native shared editing and formula validation; native single/sweep/walk-forward setup and original validations; dedicated data source selectors, code editor, publish and advanced analyses still require parity |
| Single run, histories, representative run, immutable result/report projections, run table, note/star/cancel | Native request/control/history, original scoped task polling/cancel, section/table reads, notes and stars, genuine successful cache-only Signal/Allocation/Strategy runs; core result charts are native; original strategy sweep grid, selected cell and lazy expansion, rolling walk-forward report/stitched plot native with actual original execution; remaining advanced visualizations, comparison and analyses require parity |
| Notebook persisted cells and saved execution | Native version/digest-based read/edit, explicit original saved-cell task, exact kernel status/session controls and authoritative output display. Genuine task admission tested; successful kernel execution is environment-blocked in the restricted Linux fixture. Live private socket, stdin, streaming display/completion, execution queue and extraction still require parity |
| Immutable snapshot Library | Native browse exact item/version metadata, completed-run publication via original scoped task and immutable point-in-time values with explicit date/as-of and bound cursor; import/rerun, code/report/refs, compare and archive remain original |
| Package settings | Native status; install/uninstall, original optional packages, environment ownership stay original |
| Original strategy execution `talyx_quant_engine` | Existing Rust/PyO3 native engine retained and validated through actual cached strategy; Python adapter/immutable material planning, reporting and store compatibility remain |
| Signal/math, allocation optimizer, notebook runtime, material storage, triggers, notifications | Actual backend rank/Spearman/Pearson reusable RankBasis and Signal panel economic prices/cash/FX, own-calendar schedule and forward-label/real settlement domains now native Rust/PyO3 NumPy arrays when built, used by Signal/evaluator and batch research. Original Python reference/fallback and other Python/NumPy/Pandas/CVXPY domains remain; preserve original numerical/data and Python strategy/notebook compatibility |
| Host/module ACL, cross-module Market instruments and Chart layers, Developer coordination | Not Quant-native ownership; original fixture/compatibility interface, no duplicated Shell, Chart or providers |

This is a functional native research workbench, **not yet a full Quant replacement**.
Migration priority: usable functional parity first, not additional standalone performance
optimizations. Build out the missing dedicated editors, result views and interactive
Notebook workflow, then migrate backend domains with equivalence tests against original
records and the existing engine. Retain the original React path and module entrypoint
until embedding/feature compatibility is proven.

## Shell integration contract

- One `QuantPanel` instance per original `quant.workspace` panel or result view.
  Establish `Scope { workspace_id, panel_id, generation }` from the authorized
  current Shell mount. This is a correlation identifier, not an auth token.
- `QuantPanel::new(scope, saved_state)`, then `mount()`. Existing saved object/run
  states issue the original private POST `/workspace/adopt` before fetching details.
  Canonical `openTarget` and opaque v6 saved state keys are supported; never persist
  fabricated IDs or frontend drafts.
- On each egui frame call `panel.show(&mut Ui)`. Take its queued `Request` objects
  using `take_requests()`. `request.command.wire()` maps known typed operations to
  the exact original public `quant.*` action or private route. Shell enforces actual
  ACL/caller/module/workspace/generation, handles user confirmations and transport;
  exact original `platform.tasks.get` and `platform.tasks.cancel` are permitted
  only for an accepted task reference in the mounted Quant workspace. Original
  `quant.start_run`, `quant.run_cell` and `quant.publish_snapshot` return `{taskId}`; it is **not** a run or version identity. Only the
  completed original task record with matching taskId/action/module/workspace/
  objectId and authoritative runId permits opening a research report; a publication
  instead requires source run/kind and exact original immutable item/version receipt
  before navigating to that version. ACK to cancel is
  not terminal. Detached panels do not cancel accepted tasks. Report summaries
  use the public original `quant.read_run` action; full report sections use
  the existing frontend's private GET `/runs/{encodedRunId}?part=…` after
  authorized run summary validation, with typed section/cell/compare identity.
  No generic platform or route pass-through is exposed.
  The library cannot make network/file/system calls. Deliver authoritative
  `Reply { scope, id, outcome }`; stale/disposed/foreign correlations are rejected.
  For known `not_started` failures use Rejected; for lost/ambiguous attempted
  effects use Unknown. Never replay unknown mutations; explicit review/reload required.
- `take_state_changes()` gives original saved JSON and derived flag;
  `capture_state()` returns current route/geometry/opaque keys without embedding
  content drafts. `accept_target()`/ `prepare_leave()` refuse unsaved or uncertain
  actions. `dispose()` retires in-flight presentation events, not global workers.
  Native saved-cell task execution uses `quant.run_cell`, and retains exact task/cell/action/
  session/execution identity. Original public status and `quant.control_notebook_kernel`
  handle current-session stop/restart and exact execution interrupt. Stop/restart requires
  confirmation because variable state is discarded. Unsaved drafts or non-code cells
  cannot run. The original public action executes current saved server code, not an
  unpublished draft; the backend retains existing code admission and save checks.
  Original interactive notebook live socket remains the compatibility path because
  attached/unattached kernel lifecycle and duplex websocket are distinct from manifest
  research_facts stream; Shell owns a future scoped private socket bridge.
- `module_event(scope, name)` reacts to original Quant change notifications;
  dirty/in-flight/ambiguous changes are not overwritten by automatic reads.
- `Wire::Compatibility { state }` is a scoped **request** for Shell's original
  workbench fallback, not a fake UI or transport. Preserve exact saved state and
  original participant authority; no unsupported workflow is marked migrated.

The native library retains **opaque authoritative JSON** for rich report
projections while enforcing identity and typed commands at action boundaries.
It enables serde_json float round-trip decoding, so original report numbers
survive the Rust JSON transport exactly. Native Quant-owned egui plots cover
original line/scatter/vertical bar report traces (explicit null breaks and real
date spacing), Signal quantile/event study/daily and cumulative IC/IC decay/
turnover, and Allocation equity/drawdown (separate explicit scales) and turnover.
The same original rich source remains available through the raw report view
and compatibility participant. Unsupported stacked/heatmap/multi-axis/shaded
or other plot types are visibly unsupported instead of drawn incorrectly.
This crate is not a new Chart plugin. The scope is not security enforcement;
the original Host is.

## Build and exercise

```sh
cd crates/talyx_quant_native
cargo test --locked --lib --tests
cargo build --locked --example session
# optional disconnected standalone app (no credentials, no writes)
cargo run --locked --features desktop-preview --bin quant-preview
```

Run the genuine original module contract acceptance from repository root:
```sh
PYTHONPATH="$PWD:$PWD/sdk" \
  TALYX_QUANT_NATIVE_SESSION="$PWD/crates/talyx_quant_native/target/debug/examples/session" \
  python -m pytest -q -s tests/platform/test_quant_native_panel.py
```
The test helper uses real original Host and separate original Quant process plus
repository fixture Market with disposable temp data. It sends typed native commands
to the original action/private route handlers and returns their true JSON outcomes.
The Rust session uses the same `QuantPanel::show` and controller as the future Shell,
including actual egui frames. This does not test full original Electron or native GUI
transport/session authority; the Shell integration gate remains independent.


### Original engine and cached-run validation

On Linux, build the existing engine from its unchanged checked-in sources:
```sh
PYO3_PYTHON="$(command -v python)" cargo build --locked   --manifest-path crates/talyx_quant_engine/Cargo.toml --features extension-module
cp crates/talyx_quant_engine/target/debug/libtalyx_quant_engine.so   modules/quant/native/strategy_engine/_talyx_quant_engine.so
```
The binary is ignored by git. The original bridge enforces ABI and source
hash. The cached strategy test is skipped if the binary is not built, and
runs it for real when supplied. Quant's host interpreter descriptor retains
the venv interpreter path (rather than resolving a POSIX symlink to the
base executable, which loses installed packages).

The genuine integration test uses disposable copies of original local Market
replay fixture and six synthetic US listings, never a real quote/provider or
order. Signal (six instruments), HRP Allocation (three instruments) and MA
crossover Strategy (one instrument) all use exact original worker admission,
immutable inputs, actual isolated execution, terminal task identity and full
report projection. A separate missing cached-input case expects genuine
terminal failure; no fabricated completion. Native report feed is compared
against the original private report HTTP result, and original run-table
actions and real headless egui frames are exercised. This is not a GUI
platform packaging test or an investment recommendation.


### Notebook saved-cell boundary

The public saved-cell path is not the original frontend's private duplex
`/notebooks/{object_id}/kernel/socket`. Native panels use the original scoped
task action and a distinct `quant.run_cell` task subject; never open a research
run for a cell result. Native tests exercise exact accepted simulated completion,
stale/foreign cell/session refusal, no duplicate execution and saved outputs.
The actual original Host/Quant test exercises task admission in a disposable
fixture. In this restricted Linux environment the original Jupyter child fails
during ZeroMQ startup with `Operation not permitted (src/ip_resolver.cpp:542)`;
the actual task returns unavailable/not_started/effects=none and no outputs.
The test verifies the original task failure and unchanged saved outputs, then
skips the successful two-cell/retention/stop acceptance. No process isolation,
network permission or original kernel transport was modified to bypass this.
On an environment with supported original kernel transport, the same test
executes two harmless Python arithmetic cells, verifies exact persisted output
and session variable retention, then stops the exact kernel. Interactive live
stdout/stdin/rich display and completion are not yet native.


### Immutable Library from existing research

A selected completed run/cell in this authorized workspace can publish a named
snapshot using original `quant.publish_snapshot` source=from_run (typed command
and original requestId; no automatic mutation retry). The exact terminal task
must refer to the selected source run and correct kind; only its actual itemId/
versionId are used to navigate. The global immutable library remains the
original Quant store, not a second native database. Opening an exact version
and entering explicit start/end/as-of calls original `quant.read_library_values`;
native pagination binds the next cursor to the exact previous version/query
and refuses changed as-of or arbitrary cursor reuse. The original positionally
encoded TablePage rows are rendered as actual indexed columns. Original
version info and values are not rewritten. The disposable cached Signal
fixture publishes 1,380 synthetic score rows and reads March 2025 126 values
as-of 2025-03-31T23:59:59Z in 100+26 rows; both pages compare exactly with
the original worker response. Import/rerun and destructive historical reference
changes remain original compatibility, not falsely migrated.


### Original sweep and walk-forward

The native parent sweep uses the original uncompacted `part=sweep` before
any cell report exists; completed grid rows retain exact original index,
parameters, metrics, and state. A foreign/non-completed cell is refused.
Opening a selected cell queries its original exact cell summary, and
`quant.analyze_run(kind=expand_cell,cacheOnly=true)` builds the original lazy
report from immutable frozen inputs. Only the terminal task with matching
run/cell/kind/reportBuilt refreshes this cell. The same native results
projection/plots are used. The actual original Rust strategy engine fixture
executed two cases (fast 5 and 10), built cell 0, and native complete grid and
selected report JSON match original private route responses. Rolling
walk-forward (3 months train, 2 months test) executed five original windows
with 189 actual stitched equity points; exact original walk report and native
date-aware stitched plot/window table. Allocation sweep setup is enabled
through its original validation/run action; the full Allocation grid workflow
still needs genuine parity qualification. Advanced verification-on-ticks,
apply/restoration and multi-run comparisons remain original.


### Actual backend migration: cross-sectional rank domain

`crates/talyx_quant_rank` is an independent Rust backend domain exported by
PyO3/NumPy, not a replacement for the existing strategy engine. The original
`modules/quant/native/metrics.py` public functions and reusable RankBasis
remain the sole Python interface; native implementation dispatch covers
average ranks, finite-pair-by-original-NaN-mask correlation, Spearman rank
correlation, stable tie runs and repeated masked ranks. Preserve numeric
infinities as original rank inputs, missing NaN, average ties, constants,
minimum count and dimensions. Pearson contiguous reductions retain NumPy's
eight-lane pairwise summation order; broadcast/strided Pearson and unusual
minimum arguments keep the original exact NumPy behavior. Built-in signal,
portfolio and batch evaluation use the same interface, not a duplicate new
reporting backend.

Build the independent extension for the active Python ABI:
```sh
PYO3_PYTHON="$(command -v python)" cargo build --locked   --manifest-path crates/talyx_quant_rank/Cargo.toml --features extension-module
cp crates/talyx_quant_rank/target/debug/libtalyx_quant_rank.so   modules/quant/native/_talyx_quant_rank.so
```
The platform packaging destination on Windows is
`modules/quant/native/_talyx_quant_rank.pyd` (matching its Python ABI);
on macOS use the built extension artifact with normal Python extension suffix.
Binaries are ignored by git. Shared packaging is a future Shell integration
gate. Unbuilt checkout uses original NumPy/Bottleneck/Pandas reference.
An installed, stale or ABI-incompatible binary fails explicitly rather than
silently selecting a different backend. Source hash covers the crate manifest, lock, build script and all Rust source files recursively, using the same LF-normalized path order in the Python loader. Both `native.metrics` and
`quant.native.metrics` load the same module-local extension.

Executed exact qualification:
- Native Rust pure tests and original Python metric/research suites; independent
  differential cases check 0-size arrays, mixed finite/NaN/inf, ties/signed
  zero, odd sizes and multiple pairwise blocks, masks/RankBasis metadata and
  original strided/broadcast compatibility.
- Original Worker runs the same six-symbol synthetic Signal with NumPy fallback
  and the compiled native backend. Complete numerical projection
  (all metrics, IC/returns/turnover sections) is byte-identical, 72,677 bytes,
  SHA-256 c05385bd451367359bd0cfce6d4f0b134d9280fdad8d52846ed7a1a4332356ba.
- Separate actual original code-Signal worker executes a harmless fixture that
  asserts Rust backend, ABI and source hash inside the isolated child before
  directly ranking synthetic prices. Exact original report is produced and
  shown by the native panel. No fake worker, permission bypass, live market
  access, performance benchmark or change to original Strategy engine.


### Actual backend migration: SignalPanel economic and label domain

The same independent research extension now has ABI **2**, with original rank
functions and three additional functions `economic_prices`, `trade_schedule`
and `forward_labels`. Rebuild the native extension when upgrading from ABI 1;
stale or ABI-mismatched installed binaries fail explicitly. Source checkout
without the compiled extension continues original Python reference execution.

The original SignalPanel interface remains the owner of data and policy:
Market's frozen raw OHLC, split and dividend mp/mv coordinates, FX, volume
capabilities, own-calendar activity and physical trading event timestamps,
membership and delisting observations are passed as authoritative arrays.
No new calendar, quote, corporate action, provider, trading rule or synthetic
market-data inference is introduced by the native backend. The native domain:

- computes base-currency economic prices, held price and accumulated cash
  distributions with exact original multiplication, forward-fill and NaN/inf
  treatment;
- schedules per-name entry/exit on the authoritative own-calendar timeline,
  using the cross-section's decision time and original close/open lag, with
  missing-bar sentinel unchanged;
- produces identical economic forward labels, decision timestamps and latest
  eligible actual realization/settlement timestamp, including original
  delisting settlement, non-volume-bearing instrument rules, next-open
  price/volume constraints, and invalid/no-mature-label NaNs.

The Python original methods remain independent reference implementations and
fallback for unsupported array/argument shapes. The actual original Signal
research and portfolio simulation call their original public methods and
therefore use Rust for this domain when the extension is installed. This does
not replace portfolio fill simulation, market input capture, ML or allocation
optimizer. Neither the Market module nor the existing Rust/PyO3 strategy
engine was changed.

Executed qualification: 34 new exact panel differentials (economic split/
cash/FX, NaN/infinity, empty dimensions, calendar activity and physical
timestamps, actual SignalPanel split/delist/zero-volume labels for three
return clocks and four holding/delay settings) plus 33 exact rank
differentials. The same actual six-name cache-only original Signal
mathematical projection remains byte-identical to NumPy-only and rank-only
baselines: 72,677 bytes, SHA-256
c05385bd451367359bd0cfce6d4f0b134d9280fdad8d52846ed7a1a4332356ba.
Actual original isolated code-Signal child asserts ABI 2/source hash and
executes native economic/rank functions on its synthetic data, produces
original full result and native report. This is functional correctness
qualification, not a performance benchmark.
