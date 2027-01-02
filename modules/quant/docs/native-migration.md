# Quant native migration — independent module
Baseline: TalyxTerminal main `4f0ef745dbf40682c6007dbd9a4f99c35f49404f`.
Native crate: `crates/talyx_quant_native`, package `talyx-quant-native`.
Quant alone owns the native Quant views and domain/controller. Shell owns Dock,
Host/session/permission/persistence orchestration; Market and Chart remain
independent. No module protocol or original Python/TypeScript entrypoint is replaced
by this first slice. Existing `talyx_quant_engine` is already the Rust strategy
execution engine behind the original Python bridge (PyO3)—keep using the original
worker; do not create a second order matcher/backtest engine.

## Feature inventory and migration order

| Component in original Quant | Native migration status |
|---|---|
| QuantShell / Home, workspace-scoped directory, search, kind/folder filters, presets, creation and navigation | Native controller and egui view; original authoritative public actions and private home/adopt routes |
| Versioned project object operations (rename, move, copy, delete, formula, data/parameter settings) | Native using expectedVersion + expectedProjectDigest; unchanged worker/validation/store; unsupported complex editors use original compatibility |
| Signal / Allocation / Strategy setup, underlying data/material plan, formula/code validation | Native shared editing and formula validation; dedicated data source selectors, code editor, run-mode setup, publish and full advanced reports still require parity |
| Single run, histories, representative run, immutable result/report projections, run table, note/star/cancel | Native request/control/history/report and table baseline; cached run command goes to original worker; full successful engine end-to-end, plot/layout, sweep/walk-forward/analysis setup still require parity |
| Notebook persisted cells (read/add/replace/delete) | Native version/digest-based operations; rich outputs, live kernel streams, execution queue, interrupts, session leave semantics and extraction stay original until migrated |
| Immutable snapshot Library | Native browse items/version metadata and pages; import/publish, values, code/report/refs, compare and archive stay original |
| Package settings | Native status; install/uninstall, original optional packages, environment ownership stay original |
| Original strategy execution `talyx_quant_engine` | Existing Rust/PyO3 native engine retained; Python adapter/immutable material planning, reporting and store compatibility remain |
| Signal/math, allocation optimizer, notebook runtime, material storage, triggers, notifications | Original Python/NumPy/Pandas/CVXPY/other dependencies; migrate domain pieces while preserving original numerical/data semantics and Python strategy/notebook code compatibility |
| Host/module ACL, cross-module Market instruments and Chart layers, Developer coordination | Not Quant-native ownership; original fixture/compatibility interface, no duplicated Shell, Chart or providers |

This is a functional native frontend slice, **not yet a full Quant replacement**.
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
  the library cannot make network/file/system calls. Deliver authoritative
  `Reply { scope, id, outcome }`; stale/disposed/foreign correlations are rejected.
  For known `not_started` failures use Rejected; for lost/ambiguous attempted
  effects use Unknown. Never replay unknown mutations; explicit review/reload required.
- `take_state_changes()` gives original saved JSON and derived flag;
  `capture_state()` returns current route/geometry/opaque keys without embedding
  content drafts. `accept_target()`/ `prepare_leave()` refuse unsaved or uncertain
  actions. `dispose()` retires in-flight presentation events, not global workers.
  Original interactive notebooks still use compatibility path because their
  attached/unattached kernel lifecycle belongs to original participant.
- `module_event(scope, name)` reacts to original Quant change notifications;
  dirty/in-flight/ambiguous changes are not overwritten by automatic reads.
- `Wire::Compatibility { state }` is a scoped **request** for Shell's original
  workbench fallback, not a fake UI or transport. Preserve exact saved state and
  original participant authority; no unsupported workflow is marked migrated.

The native library accepts **opaque authoritative JSON** for rich report projections
while enforcing object version/digest/identity and typed commands at action boundaries.
The scope is not security enforcement; the original Host is.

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
